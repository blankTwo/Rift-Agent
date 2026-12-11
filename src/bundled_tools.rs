//! Which reverse-engineering tools this machine actually has.
//!
//! `re-handbook` tells the model to run an environment check before it starts.
//! Asking a model to do that is both expensive (a self-check block costs tokens
//! on every session, and several failed `Get-Command`s cost a turn) and
//! unreliable — a model that cannot run the probe will happily write the output
//! it expects to see. So the client asks the filesystem instead: it scans `PATH`
//! itself, shows the answer on the 插件 page next to the handbook, and hands the
//! same answer to every session as a one-line system-prompt addendum.
//!
//! Two honesty rules, both encoded in the wording rather than in a comment:
//!  - the claim is "not found on PATH", never "not installed": a tool unpacked
//!    into `C:\tools\jadx` and not added to `PATH` is a real, working install;
//!  - a missing tool is reported with the command that installs it, and the
//!    model is told not to pretend it ran the tool.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::RwLock;

/// One tool the handbook may ask for.
#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    /// Stable id; capability rows and the addendum line refer to it.
    pub id: &'static str,
    /// Shown on the 插件 page.
    pub label: &'static str,
    /// What it is for, in the user's terms.
    pub purpose: &'static str,
    /// Executable names that count as "installed". Windows needs the `.bat`
    /// twins (`jadx.bat`, `apktool.bat`), and `py` is the launcher most Windows
    /// Python installs actually expose.
    pub bins: &'static [&'static str],
    /// One-line install command, copied verbatim from `ref/00-tooling.md`.
    pub install: &'static str,
}

/// Order is the order they appear on the page: generic first, then APK, then
/// desktop EXE, then network — the same order `ref/00-tooling.md` uses.
pub const TOOLS: &[Tool] = &[
    Tool {
        id: "java",
        label: "java",
        purpose: "jadx / apktool / Ghidra 的前置，缺了它们全跑不起来",
        bins: &["java"],
        install: "winget install --id EclipseAdoptium.Temurin.17.JDK -e",
    },
    Tool {
        id: "python",
        label: "python",
        purpose: "frida-tools、mitmproxy 的宿主",
        bins: &["python", "python3", "py"],
        install: "winget install --id Python.Python.3.12 -e",
    },
    Tool {
        id: "7z",
        label: "7z",
        purpose: "看 APK 内部结构、解 zip/xz 发布包",
        bins: &["7z", "7za", "7zz"],
        install: "winget install --id 7zip.7zip -e",
    },
    Tool {
        id: "jadx",
        label: "jadx",
        purpose: "APK 反编译（读 java 层、搜业务字符串）",
        bins: &["jadx", "jadx.bat"],
        install: "解压 zip 即用：https://github.com/skylot/jadx/releases",
    },
    Tool {
        id: "apktool",
        label: "apktool",
        purpose: "APK 拆包改 smali 再重打包",
        bins: &["apktool", "apktool.bat"],
        install: "apktool.jar + wrapper（ref/00-tooling.md §3）",
    },
    Tool {
        id: "adb",
        label: "adb",
        purpose: "连真机、取包、装改过的包",
        bins: &["adb"],
        install: "winget install --id Google.PlatformTools -e",
    },
    Tool {
        id: "frida",
        label: "frida",
        purpose: "动态 hook：先验证再改包；Android 端还要 frida-server",
        bins: &["frida"],
        install: "pip install frida-tools",
    },
    Tool {
        id: "die",
        label: "Detect It Easy",
        purpose: "识别壳、编译器、加壳类型",
        bins: &["die", "diec", "die.exe"],
        install: "winget install --id horsicq.DIE -e",
    },
    Tool {
        id: "x64dbg",
        label: "x64dbg",
        purpose: "EXE 动态调试、下断点看校验分支",
        bins: &["x64dbg", "x96dbg"],
        install: "winget install --id x64dbg.x64dbg -e",
    },
    Tool {
        id: "ida",
        label: "IDA",
        purpose: "EXE 反汇编与反编译",
        bins: &["ida64", "ida"],
        install: "IDA Free 官网注册下载（ref/00-tooling.md §6）",
    },
    Tool {
        id: "ghidra",
        label: "Ghidra",
        purpose: "EXE 反汇编与反编译（免费替代 IDA）",
        bins: &["ghidraRun", "ghidraRun.bat", "ghidra"],
        install: "Ghidra 官网 zip，解压即用，需 JDK 17+",
    },
    Tool {
        id: "r2",
        label: "radare2",
        purpose: "命令行反汇编，没有 IDA/Ghidra 时的退路",
        bins: &["r2", "radare2"],
        install: "winget install --id radare.radare2 -e",
    },
    Tool {
        id: "upx",
        label: "upx",
        purpose: "脱/加 UPX 壳",
        bins: &["upx"],
        install: "winget install --id UPX.UPX -e",
    },
    Tool {
        id: "mitmproxy",
        label: "mitmproxy",
        purpose: "抓包看加密参数、sign、token",
        bins: &["mitmproxy", "mitmdump"],
        install: "pip install mitmproxy",
    },
];

/// One thing the user might want to do, and the tools it needs.
pub struct Capability {
    pub label: &'static str,
    /// Groups of alternatives; the capability is ready when every group has at
    /// least one tool present. `IDA 或 Ghidra 或 r2` is one group, not three
    /// requirements.
    pub needs: &'static [&'static [&'static str]],
}

pub const CAPABILITIES: &[Capability] = &[
    Capability {
        label: "APK 反编译（读代码、搜字符串）",
        needs: &[&["java"], &["jadx"]],
    },
    Capability {
        label: "APK 改包重签（smali + 重打包）",
        needs: &[&["java"], &["apktool"]],
    },
    Capability {
        label: "连真机 / 取包 / 装包",
        needs: &[&["adb"]],
    },
    Capability {
        label: "动态 hook（先验证再改）",
        needs: &[&["frida"]],
    },
    Capability {
        label: "壳与编译器识别",
        needs: &[&["die"]],
    },
    Capability {
        label: "EXE 动态调试",
        needs: &[&["x64dbg"]],
    },
    Capability {
        label: "EXE 反汇编",
        needs: &[&["ida", "ghidra", "r2"]],
    },
    Capability {
        label: "抓包（加密参数 / sign）",
        needs: &[&["mitmproxy"]],
    },
    Capability {
        label: "解包 / 看包结构",
        needs: &[&["7z"]],
    },
];

/// Result of looking for one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub tool: &'static Tool,
    /// First hit on `PATH`, if any.
    pub path: Option<PathBuf>,
}

impl Found {
    pub fn present(&self) -> bool {
        self.path.is_some()
    }
}

/// Executable suffixes to try on Windows, in `PATHEXT` order.
fn pathext() -> Vec<String> {
    if !cfg!(windows) {
        return vec![String::new()];
    }
    pathext_from(&std::env::var("PATHEXT").unwrap_or_default())
}

/// Parse a `PATHEXT` value.
///
/// A blank or all-separators value would otherwise leave nothing to try, and
/// then `jadx.bat` on PATH would look like a missing tool: fall back to the
/// value Windows itself defaults to.
fn pathext_from(raw: &str) -> Vec<String> {
    let mut exts: Vec<String> = raw
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty())
        .map(str::to_string)
        .collect();
    if exts.is_empty() {
        exts.extend([".COM", ".EXE", ".BAT", ".CMD"].map(str::to_string));
    }
    exts
}

/// Look for `names` in the directories listed in `path_var`.
///
/// Pure directory scan: no process is spawned, so this cannot flash a console
/// window on Windows and cannot block on a hung binary.
pub fn find_in(path_var: &str, names: &[&str]) -> Option<PathBuf> {
    let exts = pathext();
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for name in names {
            // On Windows, an extensionless file (e.g. a POSIX `jadx` shell
            // script shipped beside `jadx.bat`) is not runnable by itself;
            // only match a bare `name` when it already carries an extension.
            if !cfg!(windows) || name.contains('.') {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if cfg!(windows) && !name.contains('.') {
                for ext in &exts {
                    let candidate = dir.join(format!("{name}{ext}"));
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

/// Probe every tool in [`TOOLS`] against `path_var`.
pub fn scan(path_var: &str) -> Vec<Found> {
    TOOLS
        .iter()
        .map(|tool| Found {
            tool,
            path: find_in(path_var, tool.bins),
        })
        .collect()
}

fn current_path() -> String {
    std::env::var("PATH").unwrap_or_default()
}

fn cache() -> &'static RwLock<Vec<Found>> {
    static CACHE: OnceLock<RwLock<Vec<Found>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(scan(&current_path())))
}

/// Probe result for this process, computed on first use.
pub fn snapshot() -> Vec<Found> {
    cache().read().map(|hit| hit.clone()).unwrap_or_default()
}

/// Re-scan `PATH` (the 重新探测 button) and return the new result.
pub fn refresh() -> Vec<Found> {
    let fresh = scan(&current_path());
    if let Ok(mut hit) = cache().write() {
        *hit = fresh.clone();
    }
    fresh
}

/// What a capability is waiting for: the canonical tool to install for every
/// group that has no alternative present.
pub fn missing_for(capability: &Capability, found: &[Found]) -> Vec<&'static str> {
    let has = |id: &str| {
        found
            .iter()
            .any(|item| item.tool.id == id && item.present())
    };
    capability
        .needs
        .iter()
        .filter(|group| !group.iter().any(|id| has(id)))
        .filter_map(|group| group.first().copied())
        .collect()
}

/// Install command for a tool id.
#[allow(dead_code)]
pub fn install_for(id: &str) -> Option<&'static str> {
    TOOLS.iter().find(|tool| tool.id == id).map(|t| t.install)
}

/// The addendum handed to `pi` via `--append-system-prompt` while the handbook
/// is on. Deliberately short — it rides in the system prompt of every turn.
///
/// Always returns a line. "PATH 上一个都没找到 X" is a claim the probe *can*
/// make, and silence is strictly worse: the anti-fabrication rule lives inside
/// this text, and a box with none of the handbook tools is exactly the case
/// that rule exists for.
pub fn addendum(found: &[Found]) -> Option<String> {
    let yes: Vec<&str> = found
        .iter()
        .filter(|item| item.present())
        .map(|item| item.tool.label)
        .collect();
    let no: Vec<&str> = found
        .iter()
        .filter(|item| !item.present())
        .map(|item| item.tool.label)
        .collect();
    const HONEST: &str = "没有的工具不要假装有、不要编造它的输出：直接说缺什么，装法在 re-handbook 技能的 ref/00-tooling.md，或者让用户在设置 → 插件页看「本机工具」。刚装好的工具以实际运行为准（这张清单是会话开始时的快照）。";
    let mut line = if yes.is_empty() {
        // 一无所获：清单本身已经是「没找到」，不必再列一遍，但防编造那句
        // 恰恰在这种机器上最重要——它是这台机器只剩的实话。
        format!(
            "本机工具（客户端扫 PATH 得到，你自己不用再探测）：PATH 上一个都没找到 {}。
{HONEST}",
            no.join("、")
        )
    } else {
        format!(
            "本机工具（客户端扫 PATH 得到，你自己不用再探测）：有 {}",
            yes.join("、")
        )
    };
    if !yes.is_empty() && !no.is_empty() {
        line.push_str(&format!(
            "；PATH 上没找到 {}。
{HONEST}",
            no.join("、")
        ));
    } else if !yes.is_empty() {
        line.push_str("；手册要的工具齐全。");
    }
    Some(line)
}

/// Compact one-line status for the page header: `9/14`.
pub fn present_count(found: &[Found]) -> (usize, usize) {
    (
        found.iter().filter(|item| item.present()).count(),
        found.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Split a real `PATH` so the tests exercise the same code path the app
    /// does; the only thing faked is which directories it looks in.
    fn scan_with_dirs(dirs: &[&Path], names: &[&str]) -> Option<PathBuf> {
        let joined = std::env::join_paths(dirs.iter().map(|d| d.to_path_buf())).unwrap();
        find_in(&joined.to_string_lossy(), names)
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pi-tools-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn touch(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), b"#!/bin/sh\n").unwrap();
    }

    #[test]
    fn finds_a_tool_by_its_windows_suffix() {
        let dir = TempDir::new("bins");
        // `jadx.bat` is the wrapper the zip release ships; the plain name is
        // the shell script, so on Windows the twin is what exists.
        touch(
            &dir.0,
            &format!("jadx{}", if cfg!(windows) { ".bat" } else { "" }),
        );
        let hit = scan_with_dirs(&[&dir.0], &["jadx"]).expect("found through the suffix");
        // `PATHEXT` is upper case (`.BAT`), so the returned path is too; Windows
        // resolves it case-insensitively, and so do we.
        let name = hit.file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(name, if cfg!(windows) { "jadx.bat" } else { "jadx" });
    }

    #[cfg(windows)]
    #[test]
    fn extensionless_unix_script_is_not_treated_as_runnable_on_windows() {
        let dir = TempDir::new("unix-script");
        // Many Java/CLI zip releases (jadx, apktool) ship an extensionless
        // POSIX script; without a `.bat`/`.exe` twin, Windows cannot run it.
        touch(&dir.0, "jadx");
        assert!(scan_with_dirs(&[&dir.0], &["jadx"]).is_none());
        touch(&dir.0, "jadx.bat");
        let hit = scan_with_dirs(&[&dir.0], &["jadx"]).expect("jadx.bat is runnable");
        assert_eq!(
            hit.file_name().unwrap().to_string_lossy().to_lowercase(),
            "jadx.bat"
        );
    }

    #[test]
    fn a_blank_pathext_still_offers_the_usual_extensions() {
        // `PATHEXT` set to something empty is a real Windows state (some
        // installers clobber it). Nothing to try would mean "no tool found".
        assert_eq!(
            pathext_from(""),
            vec![".COM", ".EXE", ".BAT", ".CMD"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
        assert_eq!(pathext_from(" ; "), pathext_from(""));
        assert_eq!(
            pathext_from(" .EXE ; .CMD "),
            vec![".EXE", ".CMD"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_name_that_already_carries_its_extension_is_matched_as_is() {
        let dir = TempDir::new("dotted");
        touch(&dir.0, "die.exe");
        let hit = scan_with_dirs(&[&dir.0], &["die.exe"]).expect("die.exe is on PATH");
        assert_eq!(hit.file_name().unwrap().to_string_lossy(), "die.exe");
    }

    #[test]
    fn a_tool_in_a_directory_is_found_and_a_missing_one_is_not() {
        let dir = TempDir::new("one");
        touch(
            &dir.0,
            &format!("apktool{}", if cfg!(windows) { ".bat" } else { "" }),
        );
        assert!(scan_with_dirs(&[&dir.0], &["apktool"]).is_some());
        assert!(scan_with_dirs(&[&dir.0], &["jadx"]).is_none());
        // Empty PATH entries (leading/trailing `;`) must not resolve to the CWD
        // or panic.
        assert!(find_in(";;", &["jadx"]).is_none());
    }

    #[test]
    fn later_directories_still_match() {
        let first = TempDir::new("first");
        let second = TempDir::new("second");
        touch(
            &second.0,
            &format!("frida{}", if cfg!(windows) { ".exe" } else { "" }),
        );
        assert!(scan_with_dirs(&[&first.0, &second.0], &["frida"]).is_some());
    }

    #[test]
    fn capability_reports_only_the_groups_with_nothing_present() {
        let cap = Capability {
            label: "EXE 反汇编",
            needs: &[&["ida", "ghidra", "r2"]],
        };
        let ready = vec![Found {
            tool: &TOOLS[9],
            path: Some(PathBuf::from("C:/tools/ida64.exe")),
        }];
        assert!(missing_for(&cap, &ready).is_empty());

        let missing = vec![Found {
            tool: &TOOLS[9],
            path: None,
        }];
        // The canonical name in the group is what the user is told to install.
        assert_eq!(missing_for(&cap, &missing), vec!["ida"]);
    }

    #[test]
    fn addendum_states_what_was_found_and_what_was_not() {
        let found: Vec<Found> = TOOLS
            .iter()
            .map(|tool| Found {
                tool,
                path: if tool.id == "java" || tool.id == "7z" {
                    Some(PathBuf::from("C:/bin/j"))
                } else {
                    None
                },
            })
            .collect();
        let line = addendum(&found).expect("some tools were found");
        assert!(line.contains("有 java、7z"), "{line}");
        assert!(line.contains("PATH 上没找到"), "{line}");
        assert!(line.contains("jadx"), "{line}");
        // The probe only knows about PATH, and the wording says so.
        assert!(!line.contains("没安装"), "{line}");
        // Nothing found at all: still say it, and still say "don't fake it".
        let none: Vec<Found> = TOOLS
            .iter()
            .map(|tool| Found { tool, path: None })
            .collect();
        let blank = addendum(&none).expect("silence is the wrong answer");
        assert!(blank.contains("PATH 上一个都没找到"), "{blank}");
        assert!(blank.contains("不要编造它的输出"), "{blank}");
        assert!(!blank.contains("PATH 上没找到"), "the list is not repeated");
    }

    #[test]
    fn every_tool_has_an_install_command_and_a_capability_reference_resolves() {
        for tool in TOOLS {
            assert!(
                !tool.install.trim().is_empty(),
                "{} has no install",
                tool.id
            );
            assert!(!tool.bins.is_empty(), "{} has no bins", tool.id);
        }
        for cap in CAPABILITIES {
            for group in cap.needs {
                for id in *group {
                    assert!(install_for(id).is_some(), "unknown tool id {id}");
                }
            }
        }
    }
}
