//! Skills shipped with the client.
//!
//! `pi --skill <dir>` loads every `SKILL.md` it finds under a directory and lists
//! one line per skill in the system prompt; the body is only read when a task
//! matches the description. That makes a bundled handbook cheap: a few hundred
//! tokens of index instead of a permanently resident prompt.
//!
//! The handbook is one skill plus a `ref/` folder of plain markdown. pi stops
//! recursing as soon as a directory holds a `SKILL.md`, so the reference files
//! are **not** registered as skills — the model reads them on demand by path,
//! which is exactly what we want (one line in the prompt, not twenty-three).
//!
//! Same materialization approach as [`crate::bundled_prompts`]: compile in,
//! write to `<agentDir>/desktop-bundled/skills/` before spawn. That directory is
//! outside `skills/`, `prompts/`, `extensions/`, so nothing is loaded twice.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::config::pi_config;

/// Skill name (must match the frontmatter `name` and the directory name).
pub const RE_HANDBOOK_ID: &str = "re-handbook";
/// Bumped when the handbook content changes; shown on the 插件 page.
pub const RE_HANDBOOK_VERSION: &str = "1.0.0";

/// One file of the pack. `rel` is relative to the skill directory.
pub struct BundledSkillFile {
    pub rel: &'static str,
    pub source: &'static str,
}

/// The whole pack. `SKILL.md` is the entry point; `ref/*.md` are read on demand.
pub const RE_HANDBOOK_FILES: &[BundledSkillFile] = &[
    BundledSkillFile {
        rel: "SKILL.md",
        source: include_str!("../resources/skills/re-handbook/SKILL.md"),
    },
    BundledSkillFile {
        rel: "ref/00-tooling.md",
        source: include_str!("../resources/skills/re-handbook/ref/00-tooling.md"),
    },
    BundledSkillFile {
        rel: "ref/01-exe-license.md",
        source: include_str!("../resources/skills/re-handbook/ref/01-exe-license.md"),
    },
    BundledSkillFile {
        rel: "ref/02-apk-mod.md",
        source: include_str!("../resources/skills/re-handbook/ref/02-apk-mod.md"),
    },
    BundledSkillFile {
        rel: "ref/03-algo-protocol.md",
        source: include_str!("../resources/skills/re-handbook/ref/03-algo-protocol.md"),
    },
    BundledSkillFile {
        rel: "ref/04-malware.md",
        source: include_str!("../resources/skills/re-handbook/ref/04-malware.md"),
    },
];

/// `<agentDir>/desktop-bundled/skills/re-handbook`.
pub fn re_handbook_dir(agent_dir: &Path) -> PathBuf {
    agent_dir
        .join("desktop-bundled")
        .join("skills")
        .join(RE_HANDBOOK_ID)
}

/// Write the pack, refreshing files whose content drifted (upgraded client,
/// hand-edited copy, stale build). Returns the skill directory.
pub fn ensure_re_handbook(agent_dir: &Path) -> io::Result<PathBuf> {
    let dir = re_handbook_dir(agent_dir);
    for file in RE_HANDBOOK_FILES {
        let path = dir.join(file.rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let desired = file.source.as_bytes();
        if fs::read(&path).unwrap_or_default() != desired {
            fs::write(&path, desired)?;
        }
    }
    Ok(dir)
}

/// Extra argv for `pi --mode rpc`. Empty when the pack is switched off.
pub fn re_handbook_args(enabled: bool) -> Vec<String> {
    re_handbook_args_in(&pi_config::resolve_agent_dir(), enabled)
}

pub fn re_handbook_args_in(agent_dir: &Path, enabled: bool) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    match ensure_re_handbook(agent_dir) {
        Ok(dir) => vec!["--skill".to_string(), dir.to_string_lossy().into_owned()],
        Err(err) => {
            warn!(error = %err, "failed to materialize bundled re-handbook skill");
            Vec::new()
        }
    }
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
            let path = std::env::temp_dir().join(format!("rift-agent-skill-{tag}-{nanos}"));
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
    fn disabled_pack_passes_no_skill_flag() {
        let tmp = TempDir::new("off");
        assert!(re_handbook_args_in(&tmp.0, false).is_empty());
    }

    #[test]
    fn materializes_every_file_and_points_pi_at_the_directory() {
        let tmp = TempDir::new("on");
        let args = re_handbook_args_in(&tmp.0, true);
        assert_eq!(args[0], "--skill");
        let dir = PathBuf::from(&args[1]);
        assert_eq!(dir, re_handbook_dir(&tmp.0));
        assert_eq!(
            fs::read_to_string(dir.join("SKILL.md")).unwrap(),
            RE_HANDBOOK_FILES[0].source
        );
        // References land beside the entry point so the model can read them by path.
        assert!(dir.join("ref/02-apk-mod.md").is_file());
        assert_eq!(fs::read_dir(dir.join("ref")).unwrap().count(), 5);
    }

    /// Every `ref/...md` path the entry point tells the model to read.
    fn refs_named_in_skill_md() -> Vec<String> {
        let head = RE_HANDBOOK_FILES[0].source;
        let mut out: Vec<String> = Vec::new();
        let mut rest = head;
        while let Some(at) = rest.find("ref/") {
            let tail = &rest[at + 4..];
            let name: String = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.' || *c == '_')
                .collect();
            if name.ends_with(".md") && !out.contains(&name) {
                out.push(name.clone());
            }
            rest = &tail[name.len()..];
        }
        out.sort();
        out
    }

    #[test]
    fn every_ref_the_skill_tells_the_model_to_read_ships_with_it() {
        // The skill body is a one-line index; the model is told to `read` the
        // `ref/` files by path. A path in `SKILL.md` that is not in the table
        // above is a file that never reaches disk, so the model is sent looking
        // for something that cannot exist.
        let mut listed: Vec<String> = RE_HANDBOOK_FILES
            .iter()
            .filter_map(|file| file.rel.strip_prefix("ref/"))
            .map(str::to_string)
            .collect();
        listed.sort();
        assert_eq!(
            refs_named_in_skill_md(),
            listed,
            "SKILL.md 里点名的 ref 必须和 RE_HANDBOOK_FILES 完全一致"
        );

        // And the folder itself must not hold stray files: they would ship
        // nowhere and read like part of the pack in the repo.
        let dir = Path::new("resources/skills").join(RE_HANDBOOK_ID);
        let mut on_disk: Vec<String> = Vec::new();
        let mut stack = vec![dir.clone()];
        while let Some(next) = stack.pop() {
            for entry in fs::read_dir(&next).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                    let rel = path
                        .strip_prefix(&dir)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    on_disk.push(rel);
                }
            }
        }
        on_disk.sort();
        let mut all: Vec<String> = RE_HANDBOOK_FILES
            .iter()
            .map(|file| file.rel.to_string())
            .collect();
        all.sort();
        assert_eq!(on_disk, all, "技能目录和 RE_HANDBOOK_FILES 不一致");
    }

    #[test]
    fn refreshes_a_hand_edited_copy() {
        let tmp = TempDir::new("refresh");
        let dir = ensure_re_handbook(&tmp.0).unwrap();
        fs::write(dir.join("ref/04-malware.md"), "edited").unwrap();
        ensure_re_handbook(&tmp.0).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("ref/04-malware.md")).unwrap(),
            RE_HANDBOOK_FILES[5].source
        );
    }

    #[test]
    fn frontmatter_matches_the_name_pi_validates() {
        let head = RE_HANDBOOK_FILES[0].source;
        assert!(
            head.starts_with("---\n"),
            "skill file must open with frontmatter"
        );
        assert!(head.contains(&format!("name: {RE_HANDBOOK_ID}")));
        let description = head
            .lines()
            .find(|line| line.starts_with("description: "))
            .expect("skill needs a description");
        // pi rejects names outside [a-z0-9-] and descriptions over 1024 chars.
        assert!(RE_HANDBOOK_ID.len() <= 64);
        assert!(
            description.len() <= 1024,
            "description is {} chars",
            description.len()
        );
    }
}
