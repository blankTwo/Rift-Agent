use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use thiserror::Error;
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tracing::{debug, warn};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error(
        "could not locate pi runtime (checked PI_CLI_ENTRY, PI_BIN, bundled resources, and PATH)"
    )]
    RuntimeNotFound,
    #[error("failed to spawn pi process: {0}")]
    Spawn(#[from] std::io::Error),
}

/// Resolved `pi` runtime executable/entrypoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PiRuntime {
    /// Run a Node.js binary with a `cli.js` entrypoint (`<node> <cli_js> --mode rpc`).
    NodeScript { node_bin: PathBuf, cli_js: PathBuf },
    /// Run a `pi` binary or wrapper directly (`<bin> --mode rpc`).
    Binary { bin: PathBuf },
}

impl PiRuntime {
    /// Locate the `pi` runtime in priority order:
    /// 1. `PI_CLI_ENTRY` / `PI_BIN` environment variables
    /// 2. Bundled `resources/node` + `resources/pi/cli.js` next to the executable
    /// 3. System `pi` on `PATH`
    pub fn discover() -> Result<Self, ProcessError> {
        // 1a. Explicit PI_CLI_ENTRY -> run via node
        if let Some(cli_entry) = non_empty_env("PI_CLI_ENTRY") {
            let cli_js = PathBuf::from(cli_entry);
            let node_bin = non_empty_env("PI_NODE_BIN")
                .map(PathBuf::from)
                .or_else(find_bundled_node)
                .or_else(|| find_on_path(node_binary_names()))
                .unwrap_or_else(|| PathBuf::from("node"));
            debug!(?node_bin, ?cli_js, "resolved pi runtime via PI_CLI_ENTRY");
            return Ok(Self::NodeScript { node_bin, cli_js });
        }

        // 1b. Explicit PI_BIN -> run directly
        if let Some(bin) = non_empty_env("PI_BIN") {
            let bin = PathBuf::from(bin);
            debug!(?bin, "resolved pi runtime via PI_BIN");
            return Ok(Self::Binary { bin });
        }

        // 2. Bundled resources/node + resources/pi/cli.js next to executable
        if let (Some(node_bin), Some(cli_js)) = (find_bundled_node(), find_bundled_cli_js()) {
            debug!(
                ?node_bin,
                ?cli_js,
                "resolved pi runtime via bundled resources"
            );
            return Ok(Self::NodeScript { node_bin, cli_js });
        }

        // 3. System `pi` on PATH
        if let Some(bin) = find_on_path(pi_binary_names()) {
            debug!(?bin, "resolved pi runtime on PATH");
            return Ok(Self::Binary { bin });
        }

        Err(ProcessError::RuntimeNotFound)
    }

    /// A `tokio` command that runs this runtime with the given args (no `--mode rpc` applied).
    pub fn command(&self) -> Command {
        match self {
            Self::NodeScript { node_bin, cli_js } => {
                let mut cmd = Command::new(node_bin);
                cmd.arg(cli_js);
                cmd
            }
            Self::Binary { bin } => {
                // On Windows, .cmd/.bat shims must be invoked via cmd.exe /C or directly if .exe
                #[cfg(windows)]
                {
                    let is_batch = bin
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
                        .unwrap_or(false);
                    if is_batch {
                        let mut cmd = Command::new("cmd.exe");
                        cmd.arg("/C").arg(bin);
                        cmd
                    } else {
                        Command::new(bin)
                    }
                }
                #[cfg(not(windows))]
                {
                    Command::new(bin)
                }
            }
        }
    }
}

/// Options for spawning a `pi --mode rpc` child process.
#[derive(Debug, Clone, Default)]
pub struct SpawnOptions {
    /// Working directory for the `pi` session.
    pub cwd: Option<PathBuf>,
    /// Optional session file path to resume (`--session <path>`).
    pub session_path: Option<PathBuf>,
    /// Extra CLI arguments appended after `--mode rpc`.
    pub extra_args: Vec<String>,
    /// Environment variables applied to the child (overriding the parent's).
    pub extra_env: Vec<(String, String)>,
    /// Optional explicit runtime override (otherwise [`PiRuntime::discover`] is used).
    pub runtime: Option<PiRuntime>,
}

/// Managed `pi --mode rpc` child process with process-tree cleanup on drop.
pub struct PiProcess {
    child: Option<Child>,
    pid: Option<u32>,
    #[allow(dead_code)]
    pub runtime: PiRuntime,
}

/// Split stdio handles extracted from a spawned [`PiProcess`].
pub struct PiStdio {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: Option<ChildStderr>,
}

impl PiProcess {
    /// Spawn `pi --mode rpc` with piped stdio and process-group isolation.
    pub fn spawn(options: SpawnOptions) -> Result<(Self, PiStdio), ProcessError> {
        let runtime = match options.runtime {
            Some(rt) => rt,
            None => PiRuntime::discover()?,
        };

        let mut cmd = runtime.command();

        cmd.arg("--mode").arg("rpc");
        if let Some(session_path) = &options.session_path {
            cmd.arg("--session").arg(session_path);
        }
        if !options.extra_args.is_empty() {
            cmd.args(&options.extra_args);
        }
        if let Some(cwd) = &options.cwd {
            cmd.current_dir(cwd);
        }

        for (key, value) in &options.extra_env {
            cmd.env(key, value);
        }

        // A user-installed pi-purge keeps its own `/purge` next to our `/rift`
        // (different names, so pi renames neither). It boots inert and stays
        // inert unless the user calls it, so pin the env knobs it reads: a
        // `PI_PURGE*` left in the parent shell must not reach it.
        cmd.env("PI_PURGE", "off");
        cmd.env("PI_PURGE_SOURCE", "");

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }

        #[cfg(unix)]
        {
            // Place child in its own process group so we can kill the entire tree.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setpgid(0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }

        let mut child = cmd.spawn()?;
        let pid = child.id();

        let stdin = child.stdin.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "missing child stdin")
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "missing child stdout")
        })?;
        let stderr = child.stderr.take();

        debug!(?pid, ?runtime, "spawned pi --mode rpc");

        let proc = Self {
            child: Some(child),
            pid,
            runtime,
        };
        let stdio = PiStdio {
            stdin,
            stdout,
            stderr,
        };
        Ok((proc, stdio))
    }

    #[allow(dead_code)]
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Wait for the process to exit, or return immediately if it has already been reaped.
    #[allow(dead_code)]
    pub async fn wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self.child.as_mut() {
            Some(child) => {
                let status = child.wait().await?;
                self.child = None;
                self.pid = None;
                Ok(Some(status))
            }
            None => Ok(None),
        }
    }

    /// Gracefully wait briefly for exit, then force-kill the entire process tree.
    pub async fn shutdown(&mut self, grace: Duration) {
        if let Some(child) = self.child.as_mut() {
            match tokio::time::timeout(grace, child.wait()).await {
                Ok(Ok(_)) => {
                    self.child = None;
                    self.pid = None;
                    return;
                }
                Ok(Err(e)) => {
                    warn!(error = %e, "error waiting for pi process shutdown");
                }
                Err(_) => {
                    debug!(pid = ?self.pid, "pi process did not exit in grace period, killing tree");
                }
            }
        }
        self.kill_tree();
    }

    /// Immediately terminate the child process and any descendants.
    pub fn kill_tree(&mut self) {
        if let Some(pid) = self.pid.take() {
            kill_process_tree(pid);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
    }
}

impl Drop for PiProcess {
    fn drop(&mut self) {
        self.kill_tree();
    }
}

fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    #[cfg(unix)]
    {
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn resource_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            roots.push(exe_dir.join("resources"));
            if let Some(parent) = exe_dir.parent() {
                roots.push(parent.join("Resources"));
                roots.push(parent.join("resources"));
            }
        }
    }
    roots
}

fn find_bundled_node() -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &["node.exe", "node/node.exe"]
    } else {
        &["node", "node/bin/node", "node/node"]
    };
    for root in resource_roots() {
        for rel in candidates {
            let p = root.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Entry points a packaged `pi` can have under `resources/pi/`.
///
/// `dist/bundle/cli.js` is what the npm package declares as its `bin`, so that
/// is the layout a release build ships; the others cover a hand-assembled
/// `resources/pi` and the unbundled entry.
const BUNDLED_CLI_CANDIDATES: &[&str] = &["pi/cli.js", "pi/dist/bundle/cli.js", "pi/dist/cli.js"];

fn find_bundled_cli_js() -> Option<PathBuf> {
    resource_roots()
        .iter()
        .find_map(|root| first_existing(root, BUNDLED_CLI_CANDIDATES))
}

fn first_existing(root: &Path, rels: &[&str]) -> Option<PathBuf> {
    rels.iter()
        .map(|rel| root.join(rel))
        .find(|path| path.is_file())
}

fn node_binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["node.exe", "node.cmd", "node"]
    } else {
        &["node"]
    }
}

fn pi_binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["pi.cmd", "pi.exe", "pi.bat", "pi"]
    } else {
        &["pi"]
    }
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::first_existing;

    #[test]
    fn the_first_entrypoint_that_exists_wins() {
        let dir = std::env::temp_dir().join(format!("rift-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pi/dist/bundle")).unwrap();
        std::fs::write(dir.join("pi/dist/bundle/cli.js"), "export {};").unwrap();

        // The documented `pi/cli.js` is absent; the packaged layout must still
        // be found, since a release ships the npm package's own `bin`.
        let found = first_existing(
            &dir,
            &["pi/cli.js", "pi/dist/bundle/cli.js", "pi/dist/cli.js"],
        )
        .expect("the bundled entry point exists");
        assert!(found.ends_with("pi/dist/bundle/cli.js"), "{found:?}");

        std::fs::write(dir.join("pi/cli.js"), "export {};").unwrap();
        let found = first_existing(
            &dir,
            &["pi/cli.js", "pi/dist/bundle/cli.js", "pi/dist/cli.js"],
        )
        .expect("the first candidate is preferred");
        assert!(found.ends_with("pi/cli.js"), "{found:?}");

        assert!(first_existing(&dir, &["pi/dist/cli.js"]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
