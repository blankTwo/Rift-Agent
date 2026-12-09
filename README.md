# pi-gpui-desktop

Native GPU-accelerated desktop client for the [`pi`](https://github.com/badlogic/pi-mono) coding agent, built in Rust with [GPUI Kit](https://crates.io/crates/gpui-kit) (`gpui-kit`).

## Architecture

`pi-gpui-desktop` is a 3-pane desktop shell that embeds `pi` as a headless child process (`pi --mode rpc`) over NDJSON stdin/stdout while reading session history directly from disk for instant cold-start.

```
src/
├── main.rs                  # Tracing init, shared Tokio runtime, GPUI Application & Root window, persisted theme restore
├── app.rs                   # PiDesktopApp state, tab/RPC lifecycle, action & event routing
├── platform/
│   ├── mod.rs               # Platform helpers without a portable GPUI API
│   └── clipboard.rs         # System clipboard writer (clip / pbcopy / wl-copy / xclip / xsel)
├── config/
│   ├── mod.rs               # Config module exports
│   └── pi_config.rs         # ~/.pi/agent settings.json, models.json, mcp.json (global + project) read/write, resource discovery, plugin manifests, desktop-ui.json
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
    ├── sidebar.rs           # New Session, search filter, project-grouped sessions, RPC status footer
    ├── chat_view.rs         # User cards, collapsible Thinking accordion, Tool Call step cards, code blocks
    ├── composer.rs          # Docked prompt input, /commands, @file refs, Model/Thinking pills, Send/Steer/Queue/Abort
    ├── inspector.rs         # Right panel: Changes (N), Files, and the session branch Tree tab
    ├── modals.rs            # Command palette (Ctrl+K) + model & thinking pickers
    ├── settings_modal.rs    # Settings modal: appearance, models/providers, plugins + MCP (master/detail), skills, runtime/proxy
    └── extension_dialog.rs  # Modal overlay for extension_ui_request (select, confirm, input, editor)
```

### Key Design Points

- **Cold-start session listing (`src/sessions/store.rs`)**: Resolves the agent directory from `PI_CODING_AGENT_DIR` (with `~` expansion) or defaults to `~/.pi/agent` — a single implementation shared with the settings writer via `config::pi_config::resolve_agent_dir()`. Scans `<agentDir>/sessions/<encoded-cwd>/*.jsonl` without spawning `pi` processes, grouping sessions by project folder and sorting by most recent activity. Once the tab's RPC child is up, the local preview is replaced by the authoritative `get_messages` transcript.
- **RPC transport (`src/rpc/`)**: Spawns `pi --mode rpc` with piped stdio and a dedicated process group (`CREATE_NEW_PROCESS_GROUP` + `taskkill /T /F` on Windows; `setpgid(0, 0)` + `kill(-pid, SIGKILL)` on Unix) so child processes are cleanly terminated on tab close or app exit.
- **Tool-call streaming**: `toolcall_start` records a `content_index → tool_call_id` slot, so partial `toolcall_delta` chunks and `tool_execution_*` events always land in the exact card they belong to (no "last running" heuristics), even when the final id only arrives on `toolcall_end`.
- **Resilience**: An unexpected RPC disconnect marks the tab offline and reconnects automatically with capped backoff (3 attempts); a manual retry is always available from the command palette ("重连 RPC") or the sidebar status footer.
- **Git changes inspector (`src/sessions/git.rs`)**: Runs `git rev-parse --abbrev-ref HEAD`, `git status --porcelain`, `git diff [HEAD] --numstat`, and `git diff [HEAD]` against the active tab's workspace `cwd`.

## Command Palette & Settings

`Ctrl/⌘ + K` opens a single launcher that searches in render order: **commands**, **settings tabs**, **workspaces**, **fork points**, and **sessions**. Keyboard `↑`/`↓`/`Enter` and the mouse act on the same ordered list.

Beyond navigation, the palette wires the less discoverable RPC surfaces:

| Command | RPC |
| --- | --- |
| 压缩上下文 | `compact` |
| 清空排队输入 | `clear_queue` |
| 新建分支会话 | `new_session` (parent = current session) |
| 从这里分叉… | `get_fork_messages` + `fork` |
| 复制最近回复 | `get_last_assistant_text` + OS clipboard |
| 导出会话为 HTML | `export_html` |
| 会话分支树 | `get_tree` (rendered in the inspector "分支" tab) |
| 刷新工作区与会话 | local `git` + `sessions` rescan |
| 重连 RPC | re-spawn `pi --mode rpc` for the active tab |

Composer shortcuts: `Enter` sends (or steers while streaming), the **转向** button steers, **排队** queues a follow-up, `!cmd` runs a shell command in the workspace via the RPC `bash` command, `/` lists slash commands, and `@` completes workspace files.

### Adding a custom provider without typing model IDs

Settings → 模型与服务商 → 添加自定义服务商 has a **获取模型** button next to the model ID field. It calls the provider's `GET {baseUrl}/models` endpoint
(`Authorization: Bearer …` for OpenAI-style APIs, `x-api-key` + `anthropic-version` for `anthropic-messages`), and turns the response into clickable chips:

- every chip toggles that id in the comma separated field, **全部加入** fills them all;
- short result lists (≤ 12 models, e.g. a local LiteLLM/vLLM gateway) are selected automatically;
- when every returned model reports the same context window it is written into 上下文窗口 (only if the field is empty or still the `128000` default);
- while editing an existing provider the stored `apiKey` from `models.json` is reused, so the key field can stay blank.

The parser tolerates `data` / `models` / `result` / bare-array payloads, string entries, OpenRouter's `top_provider.context_length`, Ollama's `meta.n_ctx_train`, and several `id` spellings (`id`, `model`, `name`, `slug`).

### MCP tab: master/detail like `pi mcp list`

Settings → MCP is a two-column view, not a flat list:

- **left**: servers grouped by scope (`项目` for `<cwd>/.pi/mcp.json`, `全局` for `<agentDir>/mcp.json`), each with a status dot, plus a per-scope master switch and `+ 添加 MCP`;
- **right**: the selected server — 状态 / 连接 / 传输方式 / 命令 / URL / 环境变量 / 工具 / 作用域 / 文件 — with **测试连接**, **移除**, and an enable switch in the header.

`测试连接` (and `刷新` in the footer) runs the real `pi mcp list --json`, so 状态 and 工具 are what pi actually connected to, not what the file claims. `环境变量` lists variable *names* only — values never leave `mcp.json`.

Project entries that only set `enabled` / `exposure` are merged onto their global twin the way pi resolves them (`pi_config::load_mcp_servers_scoped`), so toggling such a server writes to the project file while `移除` deletes only the override.

### Plugins tab: same master/detail shape

Settings → 插件 lists what is actually loaded by pi, grouped by scope (`项目` / `全局`):

- **npm packages** (`npm:pi-purge`, `npm:pi-subagents`, …) are first-class rows. Toggling one only adds/removes its spec in the `packages` array of `settings.json` (`pi_config::set_package_listed_at`) — files stay on disk, every other key is preserved, and the change lands in the next session.
- **standalone extensions / agents** (`~/.pi/agent/extensions/*.ts`, `<cwd>/.pi/agents/*.md`) are listed read-only; there is no daemon flag for them, so “停用” means deleting the file.
- **skills** live on their own 技能 page; transitive npm dependencies (`acorn`, `yaml`, …) are filtered out by requiring a `pi` manifest or a listed spec.

The detail pane reads the package's `package.json` (`pi_config::plugin_detail`): 描述 / 状态 / 版本 / 包 / 资源 / 作用域 / 安装路径 / CWD / **已解析资源** — the `pi.extensions|skills|prompts|agents|themes` entries expanded one level, so `pi.skills: ["./skills"]` shows each skill. The footer counts them (`2扩展 · 2技能 · 6提示词 · 0主题`).

Header buttons: **重新扫描** (re-read disk + `settings.json`), **重新加载会话** (reconnect RPC so freshly installed extensions load), **移除** (`pi remove <spec> [-l]`), plus the enable switch. `+ 添加插件` runs `pi install <spec>`. Skills shipped inside a package are also listed on the 技能 page under 「来自插件的技能」.

## Persisted UI Preferences

Theme, font density, and panel widths are stored in `<agentDir>/desktop-ui.json` — deliberately separate from `settings.json` so the `pi` CLI never sees unknown fields:

```json
{
  "darkMode": true,
  "fontScale": "default",
  "sidebarWidth": 268,
  "inspectorWidth": 380
}
```

`main.rs` restores the theme before the first frame; `PiDesktopApp::new` restores the font scale and widths; toggling the theme, changing the font scale, or finishing a resize handle drag writes the file back.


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
