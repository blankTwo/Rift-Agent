use std::collections::HashMap;
use std::fs;
use std::path::Path;
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Git status category for a changed file in the working tree or index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChangeStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl FileChangeStatus {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "?",
            Self::Conflicted => "U",
        }
    }
}

/// A single changed file entry for the right-hand Changes inspector panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileChangeStatus,
    pub added: usize,
    pub removed: usize,
    pub diff: String,
}

/// Summary of git repository state and working-tree changes for a project `cwd`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitChanges {
    pub is_git_repo: bool,
    pub branch: Option<String>,
    pub files: Vec<ChangedFile>,
    pub total_added: usize,
    pub total_removed: usize,
    pub unified_diff: String,
}

/// Inspect git branch, changed files (`+added`/`-removed`), and unified diff for `cwd`.
pub async fn inspect_changes(cwd: &Path) -> GitChanges {
    if !cwd.is_dir() {
        return GitChanges::default();
    }

    let Some(branch) = current_branch(cwd).await else {
        return GitChanges::default();
    };

    let status_out = run_git(cwd, &["status", "--porcelain"]).await;
    let Some(status_text) = status_out else {
        return GitChanges {
            is_git_repo: true,
            branch: Some(branch),
            ..Default::default()
        };
    };

    let has_head = run_git_ok(cwd, &["rev-parse", "--verify", "HEAD"]).await;
    let numstat_args: &[&str] = if has_head {
        &["diff", "HEAD", "--numstat"]
    } else {
        &["diff", "--numstat"]
    };
    let diff_args: &[&str] = if has_head {
        &["diff", "HEAD"]
    } else {
        &["diff"]
    };

    let numstat_text = run_git(cwd, numstat_args).await.unwrap_or_default();
    let unified_diff = run_git(cwd, diff_args).await.unwrap_or_default();

    let numstats = parse_numstat(&numstat_text);
    let per_file_diffs = split_unified_diff(&unified_diff);
    let mut files = parse_porcelain_status(&status_text);

    let mut total_added = 0usize;
    let mut total_removed = 0usize;

    for file in &mut files {
        if let Some(&(add, rem)) = numstats.get(&file.path) {
            file.added = add;
            file.removed = rem;
        } else if file.status == FileChangeStatus::Untracked {
            file.added = count_untracked_lines(cwd, &file.path);
        }

        if let Some(diff_section) = per_file_diffs.get(&file.path) {
            file.diff = diff_section.clone();
        }

        total_added += file.added;
        total_removed += file.removed;
    }

    GitChanges {
        is_git_repo: true,
        branch: Some(branch),
        files,
        total_added,
        total_removed,
        unified_diff,
    }
}

async fn current_branch(cwd: &Path) -> Option<String> {
    if let Some(branch) = run_git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]).await {
        let trimmed = branch.trim();
        if trimmed == "HEAD" {
            if let Some(sha) = run_git(cwd, &["rev-parse", "--short", "HEAD"]).await {
                let s = sha.trim();
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    // Handle unborn branch in a freshly initialized git repo with no commits.
    if let Some(sym) = run_git(cwd, &["symbolic-ref", "--short", "HEAD"]).await {
        let trimmed = sym.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    None
}

async fn run_git(cwd: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = git_command(cwd, args);
    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn run_git_ok(cwd: &Path, args: &[&str]) -> bool {
    let mut cmd = git_command(cwd, args);
    cmd.output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn git_command(cwd: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(cwd)
        // Without this git quotes every non-ASCII or spaced path as a C string
        // (`"ä½ ..."`), so the name shown in Changes is unreadable and
        // never matches the path key in `--numstat` or the `diff --git` header.
        .arg("-c")
        .arg("core.quotePath=false")
        .args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn parse_porcelain_status(output: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    for line in output.lines() {
        if line.len() < 4 {
            continue;
        }
        let Some(xy) = line.get(0..2) else { continue };
        let Some(raw_path) = line.get(3..).map(str::trim) else {
            continue;
        };
        if raw_path.is_empty() {
            continue;
        }

        let status = match xy {
            "??" => FileChangeStatus::Untracked,
            s if s.contains('U') || s == "AA" || s == "DD" => FileChangeStatus::Conflicted,
            s if s.starts_with('R') || s.ends_with('R') => FileChangeStatus::Renamed,
            s if s.starts_with('A') || s.ends_with('A') => FileChangeStatus::Added,
            s if s.starts_with('D') || s.ends_with('D') => FileChangeStatus::Deleted,
            _ => FileChangeStatus::Modified,
        };

        let (old_path, path) = if status == FileChangeStatus::Renamed {
            if let Some((old, new)) = raw_path.split_once(" -> ") {
                (Some(unquote_git_path(old)), unquote_git_path(new))
            } else {
                (None, unquote_git_path(raw_path))
            }
        } else {
            (None, unquote_git_path(raw_path))
        };

        files.push(ChangedFile {
            path,
            old_path,
            status,
            added: 0,
            removed: 0,
            diff: String::new(),
        });
    }
    files
}

fn parse_numstat(output: &str) -> HashMap<String, (usize, usize)> {
    let mut map = HashMap::new();
    for line in output.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(add_str) = parts.next() else {
            continue;
        };
        let Some(rem_str) = parts.next() else {
            continue;
        };
        let Some(raw_path) = parts.next() else {
            continue;
        };

        let added = add_str.parse::<usize>().unwrap_or(0);
        let removed = rem_str.parse::<usize>().unwrap_or(0);
        let path = normalize_numstat_path(raw_path);
        map.insert(path, (added, removed));
    }
    map
}

fn normalize_numstat_path(raw: &str) -> String {
    // Handle git rename numstat format: `dir/{old => new}/file` or `old => new`
    if let (Some(open), Some(close)) = (raw.find('{'), raw.find('}')) {
        if open < close {
            let inner = &raw[open + 1..close];
            if let Some((_, new_part)) = inner.split_once(" => ") {
                let prefix = &raw[..open];
                let suffix = &raw[close + 1..];
                return unquote_git_path(&format!("{prefix}{new_part}{suffix}"));
            }
        }
    }
    if let Some((_, new_part)) = raw.split_once(" => ") {
        return unquote_git_path(new_part);
    }
    unquote_git_path(raw)
}

fn split_unified_diff(diff: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut current_path: Option<String> = None;
    let mut current_buf = String::new();

    for line in diff.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(path) = current_path.take() {
                map.insert(path, std::mem::take(&mut current_buf));
            }
            current_path = parse_diff_git_header(line);
        }
        if current_path.is_some() {
            current_buf.push_str(line);
        }
    }

    if let Some(path) = current_path {
        map.insert(path, current_buf);
    }

    map
}

fn parse_diff_git_header(line: &str) -> Option<String> {
    // Format: `diff --git a/<path> b/<path>`
    let rest = line.strip_prefix("diff --git ")?.trim_end();
    if let Some(idx) = rest.rfind(" b/") {
        return Some(unquote_git_path(&rest[idx + 3..]));
    }
    None
}

fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1]
            .replace("\\\\", "\\")
            .replace("\\\"", "\"")
    } else {
        trimmed.to_string()
    }
}

fn count_untracked_lines(cwd: &Path, rel_path: &str) -> usize {
    const MAX_UNTRACKED_BYTES: u64 = 1024 * 1024;
    let full_path = cwd.join(rel_path);
    let Ok(meta) = fs::metadata(&full_path) else {
        return 0;
    };
    if !meta.is_file() || meta.len() > MAX_UNTRACKED_BYTES {
        return 0;
    }
    let Ok(bytes) = fs::read(&full_path) else {
        return 0;
    };
    // Skip binary files containing NUL bytes.
    if bytes.contains(&0) {
        return 0;
    }
    bytes.iter().filter(|&&b| b == b'\n').count().max(1)
}
