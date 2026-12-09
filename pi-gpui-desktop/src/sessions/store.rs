use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const ENV_AGENT_DIR: &str = "PI_CODING_AGENT_DIR";
const DEFAULT_CONFIG_DIR: &str = ".pi";
const DEFAULT_AGENT_SUBDIR: &str = "agent";
const SESSIONS_SUBDIR: &str = "sessions";

/// Metadata for a single pi session parsed from its `.jsonl` file without spawning `pi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub path: PathBuf,
    pub id: String,
    pub cwd: String,
    pub name: Option<String>,
    pub parent_session_path: Option<String>,
    pub created: String,
    pub modified_ms: u64,
    pub message_count: usize,
    pub first_message: String,
}

impl SessionInfo {
    /// Returns the user-assigned session name if present, otherwise the first user message.
    pub fn display_title(&self) -> &str {
        if let Some(name) = self.name.as_deref() {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
        &self.first_message
    }
}

/// A group of sessions belonging to the same project `cwd`, sorted by most recent activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGroup {
    pub cwd: String,
    pub project_name: String,
    pub encoded_dir: String,
    pub sessions: Vec<SessionInfo>,
    pub last_modified_ms: u64,
}

/// Resolve the pi agent directory from `PI_CODING_AGENT_DIR` or `~/.pi/agent`.
///
/// Reads `PI_CODING_AGENT_DIR` on every call (never cached) to match `pi` CLI behavior.
pub fn resolve_agent_dir() -> PathBuf {
    if let Ok(raw) = std::env::var(ENV_AGENT_DIR) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return expand_tilde(trimmed);
        }
    }

    home_dir()
        .join(DEFAULT_CONFIG_DIR)
        .join(DEFAULT_AGENT_SUBDIR)
}

/// Returns a display-friendly path for the agent directory (e.g., `~/.pi/agent`).
pub fn agent_dir_display() -> String {
    let resolved = resolve_agent_dir();
    if let Some(home) = dirs::home_dir() {
        if let Ok(rel) = resolved.strip_prefix(&home) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if rel_str.is_empty() {
                return "~".to_string();
            }
            return format!("~/{rel_str}");
        }
    }
    resolved.to_string_lossy().into_owned()
}

/// Returns `<agentDir>/sessions`.
pub fn resolve_sessions_dir(agent_dir: &Path) -> PathBuf {
    agent_dir.join(SESSIONS_SUBDIR)
}

/// Encode a project `cwd` into the safe directory name used by `pi` under `<agentDir>/sessions/`.
///
/// Matches `pi`'s `getDefaultSessionDirPath`:
/// `--${resolvedCwd.replace(/^[/\\]/, "").replace(/[/\\:]/g, "-")}--`
pub fn encode_cwd(cwd: &Path) -> String {
    let raw = cwd.to_string_lossy();
    let stripped = raw.trim_start_matches(['/', '\\']);
    let encoded: String = stripped
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            other => other,
        })
        .collect();
    format!("--{encoded}--")
}

/// Returns `<agentDir>/sessions/<encoded-cwd>`.
pub fn session_dir_for_cwd(cwd: &Path) -> PathBuf {
    let agent_dir = resolve_agent_dir();
    resolve_sessions_dir(&agent_dir).join(encode_cwd(cwd))
}

/// Scan `<agentDir>/sessions/*/*.jsonl` asynchronously and return sessions grouped by project.
pub async fn list_all_sessions() -> Vec<ProjectGroup> {
    tokio::task::spawn_blocking(list_all_sessions_sync)
        .await
        .unwrap_or_default()
}

/// Scan `<agentDir>/sessions/*/*.jsonl` synchronously and return sessions grouped by project.
///
/// Both groups and sessions within each group are sorted by `modified_ms` descending.
pub fn list_all_sessions_sync() -> Vec<ProjectGroup> {
    let sessions_root = resolve_sessions_dir(&resolve_agent_dir());
    let Ok(entries) = fs::read_dir(&sessions_root) else {
        return Vec::new();
    };

    let mut by_project: BTreeMap<String, ProjectGroup> = BTreeMap::new();

    for entry in entries.flatten() {
        let dir_path = entry.path();
        if !dir_path.is_dir() {
            continue;
        }
        let encoded_dir = entry.file_name().to_string_lossy().into_owned();
        let parsed = scan_session_dir(&dir_path);
        for info in parsed {
            let group_key = if info.cwd.is_empty() {
                encoded_dir.clone()
            } else {
                info.cwd.clone()
            };

            let group = by_project.entry(group_key.clone()).or_insert_with(|| {
                let project_name = derive_project_name(&info.cwd, &encoded_dir);
                ProjectGroup {
                    cwd: info.cwd.clone(),
                    project_name,
                    encoded_dir: encoded_dir.clone(),
                    sessions: Vec::new(),
                    last_modified_ms: 0,
                }
            });

            if info.modified_ms > group.last_modified_ms {
                group.last_modified_ms = info.modified_ms;
            }
            group.sessions.push(info);
        }
    }

    let mut groups: Vec<ProjectGroup> = by_project.into_values().collect();
    for group in &mut groups {
        group.sessions.sort_by(|a, b| {
            b.modified_ms
                .cmp(&a.modified_ms)
                .then_with(|| b.created.cmp(&a.created))
        });
    }
    groups.sort_by(|a, b| {
        b.last_modified_ms
            .cmp(&a.last_modified_ms)
            .then_with(|| a.project_name.cmp(&b.project_name))
    });

    groups
}

/// List sessions for a specific `cwd` asynchronously, sorted by most recently updated.
pub async fn list_sessions_for_cwd(cwd: PathBuf) -> Vec<SessionInfo> {
    tokio::task::spawn_blocking(move || list_sessions_for_cwd_sync(&cwd))
        .await
        .unwrap_or_default()
}

/// List sessions for a specific `cwd` synchronously, sorted by most recently updated.
pub fn list_sessions_for_cwd_sync(cwd: &Path) -> Vec<SessionInfo> {
    let dir = session_dir_for_cwd(cwd);
    let mut sessions = scan_session_dir(&dir);
    sessions.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| b.created.cmp(&a.created))
    });
    sessions
}

fn scan_session_dir(dir: &Path) -> Vec<SessionInfo> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        if let Some(info) = parse_session_file(&path) {
            sessions.push(info);
        }
    }
    sessions
}

/// Parse a single `.jsonl` session file for header, name, first user message, and activity time.
pub fn parse_session_file(path: &Path) -> Option<SessionInfo> {
    let file = File::open(path).ok()?;
    let mtime_ms = file
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let reader = BufReader::new(file);

    let mut header: Option<RawSessionHeader> = None;
    let mut name: Option<String> = None;
    let mut message_count: usize = 0;
    let mut first_user_message: Option<String> = None;
    let mut last_activity_ms: Option<u64> = None;

    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let Ok(entry) = serde_json::from_str::<RawEntry>(trimmed) else {
            continue;
        };

        if header.is_none() {
            if entry.entry_type != "session" {
                return None;
            }
            let parsed_header: RawSessionHeader = serde_json::from_str(trimmed).ok()?;
            header = Some(parsed_header);
            continue;
        }

        match entry.entry_type.as_str() {
            "session_info" => {
                let trimmed_name = entry.name.as_deref().map(str::trim).unwrap_or("");
                name = if trimmed_name.is_empty() {
                    None
                } else {
                    Some(trimmed_name.to_string())
                };
            }
            "message" => {
                message_count += 1;
                let Some(msg) = entry.message else {
                    continue;
                };
                if msg.role != "user" && msg.role != "assistant" {
                    continue;
                }

                if let Some(ts_ms) = msg
                    .timestamp
                    .or_else(|| entry.timestamp.as_deref().and_then(parse_iso8601_to_epoch_ms))
                {
                    last_activity_ms = Some(last_activity_ms.map_or(ts_ms, |prev| prev.max(ts_ms)));
                }

                if first_user_message.is_none() && msg.role == "user" {
                    if let Some(content) = msg.content {
                        let text = extract_text_content(content);
                        let cleaned = text.trim();
                        if !cleaned.is_empty() {
                            first_user_message = Some(cleaned.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let header = header?;
    let header_ms = parse_iso8601_to_epoch_ms(&header.timestamp);
    let modified_ms = last_activity_ms
        .filter(|&t| t > 0)
        .or(header_ms)
        .unwrap_or(mtime_ms);

    Some(SessionInfo {
        path: path.to_path_buf(),
        id: header.id,
        cwd: header.cwd,
        name,
        parent_session_path: header.parent_session,
        created: header.timestamp,
        modified_ms,
        message_count,
        first_message: first_user_message.unwrap_or_else(|| "(no messages)".to_string()),
    })
}

fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return home_dir();
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    PathBuf::from(path)
}

fn derive_project_name(cwd: &str, encoded_dir: &str) -> String {
    if !cwd.is_empty() {
        if let Some(name) = Path::new(cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
        {
            return name.to_string();
        }
        return cwd.to_string();
    }
    encoded_dir
        .trim_matches('-')
        .rsplit('-')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(encoded_dir)
        .to_string()
}

fn extract_text_content(content: RawContent) -> String {
    match content {
        RawContent::Text(s) => s,
        RawContent::Blocks(blocks) => blocks
            .into_iter()
            .filter_map(|b| {
                if b.block_type == "text" {
                    b.text
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Minimal dependency-free ISO-8601 / RFC3339 timestamp parser returning Unix epoch milliseconds.
fn parse_iso8601_to_epoch_ms(s: &str) -> Option<u64> {
    // Expected prefix: YYYY-MM-DDTHH:MM:SS(.sss)?(Z|+HH:MM|-HH:MM)
    let bytes = s.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if bytes[10] != b'T' && bytes[10] != b't' && bytes[10] != b' ' {
        return None;
    }
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let min: u32 = s.get(14..16)?.parse().ok()?;
    let sec: u32 = s.get(17..19)?.parse().ok()?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || min > 59
        || sec > 60
    {
        return None;
    }

    let mut idx = 19;
    let mut millis: u64 = 0;
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        let frac_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        let frac = &s[frac_start..idx];
        if !frac.is_empty() {
            let mut val: u64 = 0;
            for (i, b) in frac.bytes().take(3).enumerate() {
                let d = (b - b'0') as u64;
                val += d * match i {
                    0 => 100,
                    1 => 10,
                    _ => 1,
                };
            }
            millis = val;
        }
    }

    let mut tz_offset_secs: i64 = 0;
    if idx < bytes.len() {
        match bytes[idx] {
            b'Z' | b'z' => {}
            b'+' | b'-' => {
                let sign = if bytes[idx] == b'-' { -1 } else { 1 };
                let rest = s.get(idx + 1..)?;
                let (oh, om) = if rest.len() >= 5 && rest.as_bytes()[2] == b':' {
                    (
                        rest.get(0..2)?.parse::<i64>().ok()?,
                        rest.get(3..5)?.parse::<i64>().ok()?,
                    )
                } else if rest.len() >= 4 {
                    (
                        rest.get(0..2)?.parse::<i64>().ok()?,
                        rest.get(2..4)?.parse::<i64>().ok()?,
                    )
                } else {
                    return None;
                };
                tz_offset_secs = sign * (oh * 3600 + om * 60);
            }
            _ => {}
        }
    }

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + (hour as i64) * 3_600 + (min as i64) * 60 + (sec as i64)
        - tz_offset_secs;
    if secs < 0 {
        return None;
    }
    Some((secs as u64) * 1000 + millis)
}

/// Howard Hinnant's `days_from_civil` (days since 1970-01-01).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let d = d as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Debug, Deserialize)]
struct RawSessionHeader {
    id: String,
    #[serde(default)]
    timestamp: String,
    #[serde(default)]
    cwd: String,
    #[serde(rename = "parentSession", default)]
    parent_session: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawEntry {
    #[serde(rename = "type")]
    entry_type: String,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    message: Option<RawMessage>,
}

#[derive(Debug, Deserialize)]
struct RawMessage {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Option<RawContent>,
    #[serde(default)]
    timestamp: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawContent {
    Text(String),
    Blocks(Vec<RawContentBlock>),
}

#[derive(Debug, Deserialize)]
struct RawContentBlock {
    #[serde(rename = "type", default)]
    block_type: String,
    #[serde(default)]
    text: Option<String>,
}
