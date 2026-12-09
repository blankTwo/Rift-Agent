# pi-gpui-desktop

Native GPU-accelerated desktop client for the [`pi`](https://github.com/badlogic/pi-mono) coding agent, built in Rust with [GPUI Kit](https://crates.io/crates/gpui-kit) (`gpui-kit`).

## Architecture

`pi-gpui-desktop` is a 3-pane desktop shell that embeds `pi` as a headless child process (`pi --mode rpc`) over NDJSON stdin/stdout while reading session history directly from disk for instant cold-start.

```
src/
├── main.rs                  # Tracing init, shared Tokio runtime, GPUI Application & Root window
├── app.rs                   # PiDesktopApp state, tab/RPC lifecycle, action & event routing
├── rpc/
│   ├── mod.rs               # Public RPC exports
│   ├── types.rs             # Serde protocol types matching pi's rpc-types.ts & json-event.ts
│   ├── process.rs           # pi runtime discovery, stdio spawning, Windows/Unix process-tree cleanup
│   └── client.rs            # Async NDJSON client, UUID request/response correlation, event broadcast
├── sessions/
│   ├── mod.rs               # Public session & git exports
│   ├── store.rs             # Cold-start ~/.pi/agent/sessions/<encoded-cwd>/*.jsonl scanner
│   └── git.rs               # Async git branch, porcelain status, --numstat, and unified diff inspector
└── ui/
    ├── mod.rs               # UI module exports
    ├── theme.rs             # Semantic PiPalette tokens derived from gpui-kit ActiveTheme
    ├── titlebar.rs          # Session tabs (with streaming dot), workspace badge, search, inspector toggle
    ├── sidebar.rs           # New Session, search filter, project-grouped sessions, ~/.pi/agent footer
    ├── chat_view.rs         # User cards, collapsible Thinking accordion, Tool Call step cards, code blocks
    ├── composer.rs          # Docked prompt input, /commands, @file refs, Model/Thinking pills, Send/Steer/Abort
    ├── inspector.rs         # Right collapsible panel: Changes (N) with +add/-del & unified diff, Files tab
    └── extension_dialog.rs  # Modal overlay for extension_ui_request (select, confirm, input, editor)
```

### Key Design Points

- **Cold-start session listing (`src/sessions/store.rs`)**: Resolves the agent directory from `PI_CODING_AGENT_DIR` (with `~` expansion) or defaults to `~/.pi/agent`. Scans `<agentDir>/sessions/<encoded-cwd>/*.jsonl` without spawning `pi` processes, grouping sessions by project folder and sorting by most recent activity.
- **RPC transport (`src/rpc/`)**: Spawns `pi --mode rpc` with piped stdio and a dedicated process group (`CREATE_NEW_PROCESS_GROUP` + `taskkill /T /F` on Windows; `setpgid(0, 0)` + `kill(-pid, SIGKILL)` on Unix) so child processes are cleanly terminated on tab close or app exit.
- **Git changes inspector (`src/sessions/git.rs`)**: Runs `git rev-parse --abbrev-ref HEAD`, `git status --porcelain`, `git diff [HEAD] --numstat`, and `git diff [HEAD]` against the active tab's workspace `cwd`.

## Bundled Node + `pi` Packaging Layout

`PiRuntime::discover()` in `src/rpc/process.rs` locates the `pi` runtime in the following priority order:

1. **Environment overrides**:
   - `PI_CLI_ENTRY`: Path to `pi`'s `cli.js` (uses `PI_NODE_BIN`, bundled `node`, or `node` on `PATH`).
   - `PI_BIN`: Path to a `pi` executable or wrapper script (`.cmd`/`.bat` invoked via `cmd.exe /C` on Windows).
2. **Bundled resources next to the executable**:
   ```text
   <exe_dir>/
   ├── pi-gpui-desktop(.exe)
   └── resources/                  # Also checks ../Resources/ (macOS .app bundle) and ../resources/
       ├── node(.exe)              # Or node/node.exe (Windows), node/bin/node (Unix)
       └── pi/
           └── cli.js              # Bundled @mariozechner/pi-coding-agent CLI entrypoint
   ```
3. **System `PATH`**: Falls back to `pi` (`pi.cmd`, `pi.exe`, `pi.bat`, `pi` on Windows; `pi` on Unix).

## Build & Run

### Prerequisites

- Rust toolchain (`rustc` / `cargo`, edition 2021)
- Platform graphics dependencies required by GPUI (`gpui-kit`)
- Either a system `pi` installation on `PATH`, `PI_CLI_ENTRY` / `PI_BIN` set, or bundled `resources/node` + `resources/pi/cli.js`

### Development

```bash
# Check compilation
cargo check

# Run in debug mode (uses system `pi` on PATH by default)
cargo run

# Or point directly to a local pi checkout entrypoint
PI_CLI_ENTRY=/path/to/pi/packages/coding-agent/dist/cli.js cargo run
```

### Release Build

```bash
cargo build --release
```

The compiled binary is written to `target/release/pi-gpui-desktop` (or `target/release/pi-gpui-desktop.exe` on Windows). Place the `resources/` directory alongside the binary to distribute a self-contained bundle.
