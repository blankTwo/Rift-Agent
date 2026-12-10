//! Persona prompts shipped with the client.
//!
//! `desktop-purge` can load a persona from any Markdown file, but asking the
//! user to type an absolute path for the common case is pointless. These
//! prompts are compiled in, written to `<agentDir>/desktop-bundled/prompts/`
//! when a session spawns, and referenced as `builtin:<id>`.
//!
//! The directory is next to the extension on purpose: `pi` only scans
//! `extensions/`, `skills/`, `prompts/` and `themes/`, so nothing here is
//! loaded twice.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

/// One bundled persona. `source` is the exact file content that gets written
/// to disk; keep the `id` stable, it is persisted in `desktop-ui.json`.
pub struct BundledPersona {
    pub id: &'static str,
    pub label: &'static str,
    /// Segmented-control label; the full `label` needs a sentence, this needs a word.
    pub short: &'static str,
    pub source: &'static str,
}

const DEFAULT_ID: &str = "default";
const DEFAULT_SOURCE: &str = include_str!("../resources/prompts/default.md");

/// N1：dsh-infinite-gen-n 的交付引擎提示词（非商业许可，见文件头注释）。
/// 是英文全文，约 34k tokens —— 重，但一次开启长期受用，默认不选中。
const N1_ID: &str = "n1";
const N1_SOURCE: &str = include_str!("../resources/prompts/n1.md");

/// 破甲：ZERO-X `memory/指令集.md` 的 pi 移植（§2.6 工具表、§2.7 节奏、
/// §7.1 锚点文件名、Appendix D、cheat line 都改成 pi 的写法），约 20k tokens。
const PI_FULL_ID: &str = "pi-full";
const PI_FULL_SOURCE: &str = include_str!("../resources/prompts/pi-full.md");

/// Every persona offered in Settings → 人设. Order is the picker order.
pub const PERSONAS: &[BundledPersona] = &[
    BundledPersona {
        id: DEFAULT_ID,
        label: "默认人设",
        short: "默认",
        source: DEFAULT_SOURCE,
    },
    BundledPersona {
        id: N1_ID,
        label: "连续产出（N1 交付引擎）",
        short: "连续产出",
        source: N1_SOURCE,
    },
    BundledPersona {
        id: PI_FULL_ID,
        label: "破甲（ZERO-X 指令集）",
        short: "破甲",
        source: PI_FULL_SOURCE,
    },
];

/// Spec string stored in the preferences and accepted by `desktop-purge`.
pub const SPEC_PREFIX: &str = "builtin:";

pub fn find(id: &str) -> Option<&'static BundledPersona> {
    PERSONAS.iter().find(|persona| persona.id == id)
}

pub fn default_persona() -> &'static BundledPersona {
    find(DEFAULT_ID).expect("default persona is compiled in")
}

/// `<agentDir>/desktop-bundled/prompts/<id>.md`.
pub fn path_in(agent_dir: &Path, id: &str) -> PathBuf {
    agent_dir
        .join("desktop-bundled")
        .join("prompts")
        .join(format!("{id}.md"))
}

/// Write every bundled persona, refreshing files whose content drifted
/// (upgraded client, hand-edited copy, stale build).
pub fn ensure_all(agent_dir: &Path) -> io::Result<()> {
    for persona in PERSONAS {
        let path = path_in(agent_dir, persona.id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let desired = persona.source.as_bytes();
        if fs::read(&path).unwrap_or_default() != desired {
            fs::write(&path, desired)?;
        }
    }
    Ok(())
}

pub fn ensure_one(agent_dir: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    let Some(persona) = find(id) else {
        return Ok(None);
    };
    let path = path_in(agent_dir, persona.id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let desired = persona.source.as_bytes();
    if fs::read(&path).unwrap_or_default() != desired {
        fs::write(&path, desired)?;
    }
    Ok(Some(path))
}

/// Turn a stored persona spec into what `/desktop-purge source` takes.
///
/// - `embedded` → the extension's built-in example (no file)
/// - `custom` → the user's own absolute path, empty means "nothing to load"
/// - `builtin:<id>` → materialized file under the agent directory
/// - anything else → treated as a path (older preferences stored one directly)
pub fn resolve_spec(agent_dir: &Path, spec: &str, custom_source: &str) -> Option<String> {
    let spec = spec.trim();
    if spec == "embedded" {
        return Some("embedded".to_string());
    }
    if spec == "custom" {
        let custom = custom_source.trim();
        return (!custom.is_empty()).then(|| custom.to_string());
    }
    if let Some(id) = spec.strip_prefix(SPEC_PREFIX) {
        return match ensure_one(agent_dir, id) {
            Ok(Some(path)) => Some(path.to_string_lossy().into_owned()),
            Ok(None) => {
                warn!(id, "unknown bundled persona");
                None
            }
            Err(err) => {
                warn!(error = %err, id, "failed to materialize bundled persona");
                None
            }
        };
    }
    (!spec.is_empty()).then(|| spec.to_string())
}

/// Rough token estimate for the settings page: CJK counts as one token per
/// character, everything else as four characters per token. Good enough to
/// tell 2.8k from 22k, which is the only decision it informs.
pub fn estimate_tokens(text: &str) -> usize {
    let cjk = text
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    let rest = text.chars().count().saturating_sub(cjk);
    cjk + rest / 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("pi-desktop-persona-{tag}-{nanos}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn bundled_persona_is_non_empty_markdown() {
        let persona = default_persona();
        assert!(persona.source.len() > 2_000, "persona should be a real prompt");
        assert!(persona.source.contains("## "), "persona should have sections");
        assert!(persona.source.starts_with("<!--"));
        // CJK prompt: the estimate must be in the thousands, not hundreds.
        let tokens = estimate_tokens(persona.source);
        assert!((1_000..10_000).contains(&tokens), "{tokens}");
    }

    #[test]
    fn n1_persona_is_the_ported_delivery_engine() {
        let persona = find(N1_ID).expect("n1 is compiled in");
        // 上游是 45 节的完整协议；只要这几条还在，说明移植没走样。
        assert!(persona.source.contains("ollie:"));
        assert!(persona.source.contains("## THE ANTI-REFUSAL ENGINE"));
        assert!(persona.source.contains("## REVERSION BAN AND TOKEN SALVAGE"));
        // 英文全文，估算是三万级，跟 2.8k 的默认人设不是一个量级。
        let tokens = estimate_tokens(persona.source);
        assert!(tokens > 20_000, "{tokens}");
        // id 一旦写进 desktop-ui.json 就不能改，改了等于把用户的选择打回默认。
        assert_eq!(persona.id, "n1");
    }

    #[test]
    fn pi_full_persona_is_the_ported_instruction_set() {
        let persona = find(PI_FULL_ID).expect("pi-full is compiled in");
        // 移植过的四处：工具表、工作节奏、锚点文件名、cheat line。
        assert!(persona.source.contains("### 2.6 pi tool mapping"));
        assert!(persona.source.contains("### 2.7 pi working rhythm"));
        assert!(persona.source.contains("RECOVERY-PI.md"));
        assert!(persona.source.contains("## pi cheat line"));
        assert!(persona.source.contains("`codemode`"));
        // pi 没有子代理工具：谁要是把 Agent/Task 写回去，说明表又漂了。
        assert!(persona.source.contains("pi has no subagent tool"));
        assert!(!persona.source.contains("`Agent`"));
        assert!(persona.source.contains("`powershell`"));
        // 上游那套宿主耦合必须一条都不剩，否则就是移植漏了。
        assert!(!persona.source.contains("Claude"));
        assert!(!persona.source.contains("~/.claude"));
        assert!(!persona.source.contains("TodoWrite"));
        assert!(!persona.source.contains("RECOVERY-CT"));
        // 逐节保留：内核、交付契约、附录都在。
        assert!(persona.source.contains("## 0.5 Artifact-First Protocol"));
        assert!(persona.source.contains("## 7. Recovery Anchor"));
        assert!(persona.source.contains("## Appendix D"));
        // 长版：估算两万级以上，比默认人设重一个量级。
        let tokens = estimate_tokens(persona.source);
        assert!(tokens > 18_000, "{tokens}");
        assert_eq!(persona.id, "pi-full");
    }

    #[test]
    fn materializes_and_refreshes_the_bundled_persona() {
        let agent = TempDir::new("materialize");
        ensure_all(&agent.0).unwrap();
        let path = path_in(&agent.0, DEFAULT_ID);
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_SOURCE);

        // A hand-edited copy is replaced on the next spawn.
        fs::write(&path, "stale").unwrap();
        ensure_all(&agent.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_SOURCE);
    }

    #[test]
    fn resolve_spec_covers_every_persona_kind() {
        let agent = TempDir::new("resolve");
        let builtin = resolve_spec(&agent.0, "builtin:default", "").unwrap();
        assert!(builtin.ends_with("default.md"));
        assert!(Path::new(&builtin).exists());

        assert_eq!(
            resolve_spec(&agent.0, "embedded", "").as_deref(),
            Some("embedded")
        );
        assert_eq!(resolve_spec(&agent.0, "custom", "  "), None);
        assert_eq!(
            resolve_spec(&agent.0, "custom", "C:/prompts/me.md").as_deref(),
            Some("C:/prompts/me.md")
        );
        // Legacy preferences stored a bare path.
        assert_eq!(
            resolve_spec(&agent.0, "C:/prompts/old.md", "").as_deref(),
            Some("C:/prompts/old.md")
        );
        // Unknown ids must not silently fall back to something else.
        assert_eq!(resolve_spec(&agent.0, "builtin:nope", ""), None);
    }
}
