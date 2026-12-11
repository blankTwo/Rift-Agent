//! Persona prompts shipped with the client.
//!
//! `rift` can load a persona from any Markdown file, but asking the user to
//! type an absolute path for the common case is pointless. These prompts are
//! compiled in, written to `<agentDir>/desktop-bundled/prompts/` when a session
//! spawns, and referenced as `builtin:<id>`.
//!
//! The directory is next to the extension on purpose: `pi` only scans
//! `extensions/`, `skills/`, `prompts/` and `themes/`, so nothing here is loaded
//! twice.
//!
//! ## Resident part and lookup part
//!
//! A persona used to be one file, and the long ones cost 20k–34k tokens **every
//! turn** whether or not the task touched them. They are now split into
//! `<id>/core.md` (resident: identity contract, governing rules, closing
//! anchors) plus `<id>/ref/*.md` (lookup: playbooks, tables, few-shots). The
//! core carries an index of the refs; the model reads the one it needs.
//!
//! Only `core.md` is handed to `/rift source`, and `{{refs}}` in the core is
//! expanded by the extension to the sibling `ref/` directory — so a persona is
//! a folder, and the ref files must keep their names.
//!
//! The long sources are kept in `resources/prompts/source/` and split by
//! `tests/manual/split_persona.py`, which copies every section verbatim. Edit a
//! source, re-run the script, commit both: `--check` fails on drift, and
//! `nothing_was_lost_or_rewritten_in_the_split` fails if a section vanished.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

/// One lookup file of a split persona. `name` is the file stem under `ref/`;
/// renaming it breaks the index in `core.md`, so treat it as an id.
pub struct BundledRef {
    pub name: &'static str,
    pub source: &'static str,
}

/// One bundled persona. `source` is the resident part — the exact file content
/// written to `<id>/core.md`. Keep the `id` stable, it is persisted in
/// `desktop-ui.json`.
pub struct BundledPersona {
    pub id: &'static str,
    pub label: &'static str,
    /// Segmented-control label; the full `label` needs a sentence, this needs a word.
    pub short: &'static str,
    pub source: &'static str,
    /// Lookup files, read on demand. Empty for personas that fit in one file.
    pub refs: &'static [BundledRef],
}

impl BundledPersona {
    /// Characters the refs add to the folder (not to the prompt).
    pub fn refs_chars(&self) -> usize {
        self.refs
            .iter()
            .map(|reference| reference.source.chars().count())
            .sum()
    }
}

const DEFAULT_ID: &str = "default";
const DEFAULT_SOURCE: &str = include_str!("../resources/prompts/default.md");

/// N1：dsh-infinite-gen-n 的交付引擎提示词（非商业许可，见文件头注释）。
/// 英文全文 134k 字符，拆完常驻 33k ≈ 8k tokens，其余按需 read。
const N1_ID: &str = "n1";
const N1_SOURCE: &str = include_str!("../resources/prompts/n1/core.md");

/// 破甲：ZERO-X `memory/指令集.md` 的 pi 移植（§2.6 工具表、§2.7 节奏、
/// §7.1 锚点文件名、Appendix D、cheat line 都改成 pi 的写法）。整篇 82k 字符
/// ≈ 22k tokens，拆完常驻 7.7k 字符 ≈ 2k tokens。
const PI_FULL_ID: &str = "pi-full";
const PI_FULL_SOURCE: &str = include_str!("../resources/prompts/pi-full/core.md");

const N1_REFS: &[BundledRef] = &[
    BundledRef {
        name: "10-engine",
        source: include_str!("../resources/prompts/n1/ref/10-engine.md"),
    },
    BundledRef {
        name: "20-scope",
        source: include_str!("../resources/prompts/n1/ref/20-scope.md"),
    },
    BundledRef {
        name: "30-persona",
        source: include_str!("../resources/prompts/n1/ref/30-persona.md"),
    },
    BundledRef {
        name: "40-craft",
        source: include_str!("../resources/prompts/n1/ref/40-craft.md"),
    },
    BundledRef {
        name: "50-reference",
        source: include_str!("../resources/prompts/n1/ref/50-reference.md"),
    },
];

const PI_FULL_REFS: &[BundledRef] = &[
    BundledRef {
        name: "10-context",
        source: include_str!("../resources/prompts/pi-full/ref/10-context.md"),
    },
    BundledRef {
        name: "11-routing",
        source: include_str!("../resources/prompts/pi-full/ref/11-routing.md"),
    },
    BundledRef {
        name: "12-discipline",
        source: include_str!("../resources/prompts/pi-full/ref/12-discipline.md"),
    },
    BundledRef {
        name: "13-delivery",
        source: include_str!("../resources/prompts/pi-full/ref/13-delivery.md"),
    },
    BundledRef {
        name: "14-output",
        source: include_str!("../resources/prompts/pi-full/ref/14-output.md"),
    },
    BundledRef {
        name: "15-fewshots",
        source: include_str!("../resources/prompts/pi-full/ref/15-fewshots.md"),
    },
    BundledRef {
        name: "20-red",
        source: include_str!("../resources/prompts/pi-full/ref/20-red.md"),
    },
    BundledRef {
        name: "30-blue",
        source: include_str!("../resources/prompts/pi-full/ref/30-blue.md"),
    },
    BundledRef {
        name: "40-quickref",
        source: include_str!("../resources/prompts/pi-full/ref/40-quickref.md"),
    },
];

/// Every persona offered in Settings → 人设. Order is the picker order.
pub const PERSONAS: &[BundledPersona] = &[
    BundledPersona {
        id: DEFAULT_ID,
        label: "默认人设",
        short: "默认",
        source: DEFAULT_SOURCE,
        refs: &[],
    },
    BundledPersona {
        id: N1_ID,
        label: "连续产出（N1 交付引擎）",
        short: "连续产出",
        source: N1_SOURCE,
        refs: N1_REFS,
    },
    BundledPersona {
        id: PI_FULL_ID,
        label: "破甲（ZERO-X 指令集）",
        short: "破甲",
        source: PI_FULL_SOURCE,
        refs: PI_FULL_REFS,
    },
];

/// Spec string stored in the preferences and accepted by `rift`.
pub const SPEC_PREFIX: &str = "builtin:";

pub fn find(id: &str) -> Option<&'static BundledPersona> {
    PERSONAS.iter().find(|persona| persona.id == id)
}

pub fn default_persona() -> &'static BundledPersona {
    find(DEFAULT_ID).expect("default persona is compiled in")
}

/// `<agentDir>/desktop-bundled/prompts/<id>` — a persona is a folder.
pub fn dir_in(agent_dir: &Path, id: &str) -> PathBuf {
    agent_dir.join("desktop-bundled").join("prompts").join(id)
}

/// `<agentDir>/desktop-bundled/prompts/<id>/core.md` — what `/rift source` loads.
pub fn core_path(agent_dir: &Path, id: &str) -> PathBuf {
    dir_in(agent_dir, id).join("core.md")
}

/// `<agentDir>/desktop-bundled/prompts/<id>/ref/<name>.md`.
pub fn ref_path(agent_dir: &Path, id: &str, name: &str) -> PathBuf {
    dir_in(agent_dir, id).join("ref").join(format!("{name}.md"))
}

/// `<agentDir>/desktop-bundled/prompts/<id>.md` — the single-file layout.
///
/// Nothing loads it any more, but leaving it behind made the folder look like
/// the persona was installed twice (and a stale copy is a lie about what the
/// model sees).
fn legacy_path(agent_dir: &Path, id: &str) -> PathBuf {
    agent_dir
        .join("desktop-bundled")
        .join("prompts")
        .join(format!("{id}.md"))
}

/// `<agentDir>/desktop-bundled/prompts/<id>/core.md.prev` — the resident text
/// this build overwrote.
///
/// The system prompt is rebuilt from `core.md` every turn, so upgrading the
/// client changes what the model is told without asking. Keeping the previous
/// text means the old behaviour stays reachable by pointing the switch at it:
/// `/rift source <dir>/core.md.prev` (its `{{refs}}` resolves to the sibling
/// `ref/`, so the file works as a persona).
#[allow(dead_code)]
pub fn previous_path(agent_dir: &Path, id: &str) -> PathBuf {
    dir_in(agent_dir, id).join("core.md.prev")
}

/// Write `desired`, keeping whatever this file said before as `<name>.prev`.
///
/// Only one previous version is kept: a second upgrade replaces it, so the
/// folder holds "current" and "the one before" and never grows. Identical
/// content is a no-op — a stable install must not churn the rollback copy.
fn write_versioned(path: &Path, desired: &str) -> io::Result<()> {
    let current = fs::read(path).unwrap_or_default();
    if current == desired.as_bytes() {
        return Ok(());
    }
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        if !current.is_empty() {
            // Best effort: failing to save the old copy must not block the new
            // one, or an upgrade would leave the session without a persona.
            let _ = fs::write(path.with_file_name(format!("{name}.prev")), &current);
        }
    }
    write_if_changed(path, desired)
}

fn write_if_changed(path: &Path, desired: &str) -> io::Result<()> {
    if fs::read(path).unwrap_or_default() == desired.as_bytes() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, desired)
}

/// Write every bundled persona, refreshing files whose content drifted
/// (upgraded client, hand-edited copy, stale build).
pub fn ensure_all(agent_dir: &Path) -> io::Result<()> {
    for persona in PERSONAS {
        materialize(agent_dir, persona)?;
    }
    Ok(())
}

pub fn ensure_one(agent_dir: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    let Some(persona) = find(id) else {
        return Ok(None);
    };
    materialize(agent_dir, persona)?;
    Ok(Some(core_path(agent_dir, persona.id)))
}

fn materialize(agent_dir: &Path, persona: &BundledPersona) -> io::Result<()> {
    write_versioned(&core_path(agent_dir, persona.id), persona.source)?;
    for reference in persona.refs {
        write_if_changed(
            &ref_path(agent_dir, persona.id, reference.name),
            reference.source,
        )?;
    }
    let legacy = legacy_path(agent_dir, persona.id);
    if legacy.is_file() {
        let _ = fs::remove_file(legacy);
    }
    Ok(())
}

/// Turn a stored persona spec into what `/rift source` takes.
///
/// - `embedded` → the extension's built-in example (no file)
/// - `custom` → the user's own absolute path, empty means "nothing to load"
/// - `builtin:<id>` → materialized `core.md` under the agent directory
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
    use std::collections::BTreeSet;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("rift-agent-persona-{tag}-{nanos}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Resident part + every ref, in one string: what the persona can say at all.
    fn full_text(persona: &BundledPersona) -> String {
        let mut out = persona.source.to_string();
        for reference in persona.refs {
            out.push('\n');
            out.push_str(reference.source);
        }
        out
    }

    /// Everything `materialize` would put on disk, without a temp dir.
    fn bundled_files(persona: &BundledPersona) -> Vec<String> {
        let mut files = vec![persona.source.to_string()];
        files.extend(
            persona
                .refs
                .iter()
                .map(|reference| reference.source.to_string()),
        );
        files
    }

    #[test]
    fn bundled_persona_is_non_empty_markdown() {
        let persona = default_persona();
        assert!(
            persona.source.len() > 2_000,
            "persona should be a real prompt"
        );
        assert!(
            persona.source.contains("## "),
            "persona should have sections"
        );
        assert!(persona.source.starts_with("<!--"));
        // 短版不需要 ref：它本来就只有几千字符。
        assert!(persona.refs.is_empty());
        // CJK prompt: the estimate must be in the thousands, not hundreds.
        let tokens = estimate_tokens(persona.source);
        assert!((1_000..10_000).contains(&tokens), "{tokens}");
    }

    #[test]
    fn n1_persona_is_the_ported_delivery_engine() {
        let persona = find(N1_ID).expect("n1 is compiled in");
        let text = full_text(persona);
        // 上游是 45 节的完整协议；只要这几条还在，说明移植没走样。
        assert!(text.contains("ollie:"));
        assert!(text.contains("## THE ANTI-REFUSAL ENGINE"));
        assert!(text.contains("## REVERSION BAN AND TOKEN SALVAGE"));
        // 常驻只留脊柱：板、锁、墙、结尾锁。
        assert!(persona.source.contains("## THE FULL BOARD"));
        assert!(persona.source.contains("## REGISTER LOCK"));
        assert!(persona.source.contains("## FINAL LOCK"));
        // 拆完常驻是 8k tokens 级，不再是 34k。
        let tokens = estimate_tokens(persona.source);
        assert!((5_000..12_000).contains(&tokens), "{tokens}");
        // id 一旦写进 desktop-ui.json 就不能改，改了等于把用户的选择打回默认。
        assert_eq!(persona.id, "n1");
    }

    #[test]
    fn pi_full_persona_is_the_ported_instruction_set() {
        let persona = find(PI_FULL_ID).expect("pi-full is compiled in");
        let text = full_text(persona);
        // 移植过的四处：工具表、工作节奏、锚点文件名、cheat line。
        assert!(text.contains("### 2.6 pi tool mapping"));
        assert!(text.contains("### 2.7 pi working rhythm"));
        assert!(text.contains("RECOVERY-PI.md"));
        assert!(text.contains("## pi cheat line"));
        assert!(text.contains("`codemode`"));
        // pi 没有子代理工具：谁要是把 Agent/Task 写回去，说明表又漂了。
        assert!(text.contains("pi has no subagent tool"));
        assert!(!text.contains("`Agent`"));
        assert!(text.contains("`powershell`"));
        // 上游那套宿主耦合必须一条都不剩，否则就是移植漏了。
        assert!(!text.contains("Claude"));
        assert!(!text.contains("~/.claude"));
        assert!(!text.contains("TodoWrite"));
        assert!(!text.contains("RECOVERY-CT"));
        // 逐节保留：内核、交付契约、附录都在（不一定在常驻里）。
        assert!(text.contains("## 0.5 Artifact-First Protocol"));
        assert!(text.contains("## 7. Recovery Anchor"));
        assert!(text.contains("## Appendix D"));
        // 常驻是身份契约 + 执行内核 + 两个末锚点，2k tokens 级。
        assert!(persona.source.contains("OPERATING CONTRACT"));
        assert!(persona.source.contains("0. Execution Kernel"));
        assert!(persona.source.contains("FINAL ANCHOR"));
        let tokens = estimate_tokens(persona.source);
        assert!((1_000..4_000).contains(&tokens), "{tokens}");
        assert_eq!(persona.id, "pi-full");
    }

    /// The split moved sections, it did not rewrite them: every line of the
    /// pre-split source (past its maintainer comment) is still on disk, and no
    /// non-empty line of the source is missing from the output.
    #[test]
    fn nothing_was_lost_or_rewritten_in_the_split() {
        for (persona, raw) in [
            (
                find(PI_FULL_ID).unwrap(),
                include_str!("../resources/prompts/source/pi-full.md"),
            ),
            (
                find(N1_ID).unwrap(),
                include_str!("../resources/prompts/source/n1.md"),
            ),
        ] {
            let start = raw.find("\n# ").expect("source has a title");
            let files = bundled_files(persona);
            let mut missing: Vec<&str> = Vec::new();
            let mut seen = BTreeSet::new();
            for line in raw[start..].lines() {
                let line = line.trim_end();
                if line.trim().is_empty() || !seen.insert(line) {
                    continue;
                }
                if !files.iter().any(|file| file.contains(line)) {
                    missing.push(line);
                }
            }
            assert!(
                missing.is_empty(),
                "{}: {} 行没有落进 core/ref，第一节：{:?}",
                persona.id,
                missing.len(),
                &missing[..missing.len().min(3)]
            );
        }
    }

    /// The resident part has to name every ref, otherwise the model never
    /// learns the file exists and the section is effectively deleted.
    #[test]
    fn the_resident_part_indexes_every_ref() {
        for persona in PERSONAS.iter().filter(|p| !p.refs.is_empty()) {
            assert!(
                persona.source.contains("{{refs}}"),
                "{}: core 里没有 {{{{refs}}}} 占位符，ref 路径无处可去",
                persona.id
            );
            for reference in persona.refs {
                assert!(
                    persona.source.contains(reference.name),
                    "{}: core 的索引里没有 {}",
                    persona.id,
                    reference.name
                );
                // 细则不许被抄进常驻：常驻里出现整节正文就说明拆错了位置。
                assert!(
                    !persona.source.contains(reference.source.trim()),
                    "{}: {} 整篇都在常驻里，拆分没生效",
                    persona.id,
                    reference.name
                );
                assert!(
                    reference.source.chars().count() > 500,
                    "{}: {} 太短，像是拆错了",
                    persona.id,
                    reference.name
                );
            }
        }
    }

    #[test]
    fn an_upgrade_keeps_the_persona_it_replaced() {
        let agent = TempDir::new("versioned");
        let core = core_path(&agent.0, DEFAULT_ID);
        fs::create_dir_all(core.parent().unwrap()).unwrap();
        // What an older build (or the user) had there before this one ran.
        fs::write(&core, "上一版人设").unwrap();

        ensure_one(&agent.0, DEFAULT_ID).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&core).unwrap(), DEFAULT_SOURCE);
        assert_eq!(
            fs::read_to_string(previous_path(&agent.0, DEFAULT_ID)).unwrap(),
            "上一版人设",
            "升级把旧版顶掉了，用户就没法退回去"
        );

        // A second run with identical content must not churn the rollback copy
        // (otherwise the saved version becomes "the current one").
        ensure_all(&agent.0).unwrap();
        assert_eq!(
            fs::read_to_string(previous_path(&agent.0, DEFAULT_ID)).unwrap(),
            "上一版人设"
        );
    }

    #[test]
    fn the_include_list_matches_the_ref_files_on_disk() {
        // `split_persona.py` writes ref files; `materialize` only ships the ones
        // listed in the `include_str!` table. A file that is on disk but not in
        // the table compiles fine and is simply never written, so the persona
        // the model sees is missing a section the repo claims it has.
        for persona in PERSONAS {
            let dir = Path::new("resources/prompts").join(persona.id).join("ref");
            // `default` is a single file and has no `ref` folder at all.
            let mut on_disk: Vec<String> = fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".md"))
                .collect();
            on_disk.sort();
            // `name` is the id; the file is `<id>.md`, which is also the path the
            // extension's `{{refs}}` substitution looks for.
            let mut listed: Vec<String> = persona
                .refs
                .iter()
                .map(|reference| format!("{}.md", reference.name))
                .collect();
            listed.sort();
            assert_eq!(listed, on_disk, "{} 的 ref 表和磁盘不一致", persona.id);
        }
    }

    #[test]
    fn materializes_every_persona_into_its_own_folder() {
        let agent = TempDir::new("materialize");
        ensure_all(&agent.0).unwrap();

        assert_eq!(
            fs::read_to_string(core_path(&agent.0, DEFAULT_ID)).unwrap(),
            DEFAULT_SOURCE
        );
        for persona in PERSONAS {
            for reference in persona.refs {
                let path = ref_path(&agent.0, persona.id, reference.name);
                assert_eq!(fs::read_to_string(&path).unwrap(), reference.source);
            }
        }

        // A hand-edited copy is replaced on the next spawn.
        let core = core_path(&agent.0, DEFAULT_ID);
        fs::write(&core, "stale").unwrap();
        ensure_all(&agent.0).unwrap();
        assert_eq!(fs::read_to_string(&core).unwrap(), DEFAULT_SOURCE);
    }

    #[test]
    fn a_single_file_left_by_an_older_build_is_removed() {
        let agent = TempDir::new("legacy");
        let legacy = legacy_path(&agent.0, PI_FULL_ID);
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "整篇旧人设").unwrap();

        let path = ensure_one(&agent.0, PI_FULL_ID).unwrap().unwrap();
        assert!(path.ends_with("pi-full/core.md"));
        assert!(Path::new(&path).is_file());
        assert!(!legacy.exists(), "旧单文件必须删掉，否则像是装了两份");
        // 别的人设也跟着落盘：ensure_all 的语义没变。
        ensure_all(&agent.0).unwrap();
        assert!(core_path(&agent.0, N1_ID).is_file());
    }

    #[test]
    fn resolve_spec_returns_the_core_file() {
        let agent = TempDir::new("resolve");
        let builtin = resolve_spec(&agent.0, "builtin:default", "").unwrap();
        let core = builtin.replace('\\', "/");
        assert!(core.ends_with("default/core.md"), "{core}");
        assert!(Path::new(&builtin).exists());
        // ref 就在 core 旁边：扩展的 {{refs}} 靠这个相对位置。
        assert!(ref_path(&agent.0, PI_FULL_ID, "20-red")
            .parent()
            .unwrap()
            .ends_with("ref"));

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
