# rift-agent

Native GPU-accelerated desktop client for the [`pi`](https://github.com/badlogic/pi-mono) coding agent, built in Rust with [GPUI Kit](https://crates.io/crates/gpui-kit) (`gpui-kit`).

## Architecture

`rift-agent` is a 3-pane desktop shell that embeds `pi` as a headless child process (`pi --mode rpc`) over NDJSON stdin/stdout while reading session history directly from disk for instant cold-start.

```
src/
├── main.rs                  # Tracing init, shared Tokio runtime, GPUI Application & Root window, persisted theme restore
├── app.rs                   # RiftAgentApp state, tab/RPC lifecycle, action & event routing
├── bundled_ext.rs           # Embeds resources/extensions/rift.ts, model-family rows, per-model persona resolution
├── bundled_prompts.rs       # Embeds resources/prompts/ (人设), materializes them under desktop-bundled/prompts/<id>/
├── bundled_tools.rs         # Scans PATH for the handbook's tools; feeds the 插件 page card and the system-prompt addendum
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
    ├── sidebar.rs           # New Session, open a project folder, search filter, project-grouped sessions, RPC status footer
    ├── chat_view.rs         # User cards, collapsible Thinking accordion, Tool Call step cards, code blocks
    ├── composer.rs          # Docked prompt input, /commands, @file refs, Model/Thinking pills, Send/Steer/Queue/Abort
    ├── inspector.rs         # Right panel: Changes (N), Files, and the session branch Tree tab
    ├── rift_drawer.rs       # Right-hand drawer: the live `/rift status` report, `/rift diff`, on / bare / off
    ├── modals.rs            # Command palette (Ctrl+K) + model & thinking pickers
    ├── settings_modal.rs    # Settings modal: appearance, models/providers, 人设 (per-model personas), plugins + MCP (master/detail), skills, runtime/proxy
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

Composer shortcuts: `Enter` sends (or steers while streaming), the **转向** button steers, **排队** queues a follow-up, `!cmd` runs a shell command in the workspace via the RPC `bash` command, `/` lists slash commands, and `@` completes workspace files. `Ctrl+Alt+M` cycles the active tab's model, `Ctrl+Alt+T` cycles its thinking level.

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
- **rift** (破甲) is *not* on this page. It ships with the client, has no install spec, cannot be removed, and its one switch lives on 「设置 → 人设」 — listing it here only produced a second, read-only row that pointed at the same field. There is exactly one built-in row, `re-handbook`, whose toggle nothing else owns. A user-installed `pi-purge` is a normal, freely removable package row, and the two coexist without either being renamed: ours is `/rift`, theirs keeps `/purge`.

The detail pane reads the package's `package.json` (`pi_config::plugin_detail`): 描述 / 状态 / 版本 / 包 / 资源 / 作用域 / 安装路径 / CWD / **已解析资源** — the `pi.extensions|skills|prompts|agents|themes` entries expanded one level, so `pi.skills: ["./skills"]` shows each skill. The footer counts them (`2扩展 · 2技能 · 6提示词 · 0主题`).

Header buttons: **重新扫描** (re-read disk + `settings.json`), **重新加载会话** (reconnect RPC so freshly installed extensions load), **移除** (`pi remove <spec> [-l]`), plus the enable switch. `+ 添加插件` runs `pi install <spec>`. Skills shipped inside a package are also listed on the 技能 page under 「来自插件的技能」; the built-in `re-handbook` gets its own read-only card at the top of that page (state + 「开关在插件页」), so the page that answers "what skills do I have" never shows an empty list while a pack is on.

## 人设 — per-model personas (Settings → 人设)

The feature is **rift** (破甲), and it is part of the product: the project itself is `rift-agent`, the command is `/rift`. It is one extension embedded at compile time (`bundled_ext.rs` → `include_str!`) plus persona files embedded in `bundled_prompts.rs`. `pi` can only load extensions from a real file, so before each spawn the client writes it to `<agentDir>/desktop-bundled/rift.ts` (and any used persona to `<agentDir>/desktop-bundled/prompts/<id>/`) and passes `--extension <path>` plus `--rift source <core.md>` via `/rift on <path>`. A `purge.ts` left there by older builds is deleted on the way — nothing loads it, but it made the folder look like both extensions were installed. Nothing needs `npm install` or `pi install`, and the folder is outside `extensions/`, `skills/`, `prompts/` so `pi` never discovers it twice. Materializing a persona is **versioned**: when `core.md` changes, the text it replaces is saved to `core.md.prev` first, so an upgrade never takes the old behaviour away — `/rift source <dir>/core.md.prev` goes back to it (`{{refs}}` resolves to the same sibling `ref/`), and `/rift status` / `diff` report a 12-char fingerprint of the resident text so a running session's persona is identifiable. Only one previous version is kept; an install whose content is already identical does not touch it.

- **Command**: `/rift [on [path]|bare|off|status|diff|source <path|embedded>|reload|normalize <on|off>|anchor <off|refusal|every N>]`. `on <path>` swaps the persona and switches on in a single prompt, so the client never races itself with two commands. The name is deliberately **not** the upstream's `/purge`: two extensions registering one name make pi rename *both* (`purge:1` / `purge:2`), which leaves the user unable to reach their own copy by the name they installed it under. `/rift` sidesteps that entirely — upstream keeps `/purge`, we keep `/rift`. The client still never hard-codes it: it resolves the real name once per connect from `get_commands` (`bundled_ext::rift_invocation` — matches `sourceInfo.path` against the file it materialized, else takes the lowest suffix, since `--extension` paths merge before discovered ones), and every outgoing command is built from that, so a *third* extension calling itself `rift` cannot break us either.
- **Three decisions, in order**: the page is 总开关 → 人设 → 范围. (1) *启用提示词改写* loads the extension at all. (2) *人设* is the one picker — `无身份` (`none` — no persona, pi's identity sentence removed), one of the three bundled personas (`默认` / `连续产出` / `破甲`, `builtin:<id>`), or `自定义文件` (`custom` — the path typed on the page). A persona is just text: it is not tuned per model, and any model can run any of them. (3) *范围* is `全部模型` (the default — every model, including ones this build has never heard of) or `只对某些模型`, which reveals the family rows: `DeepSeek` / `Claude` / `GPT` / `Gemini` / `GLM` / `Kimi` / 其他模型, matched against the session's `provider/model` label (provider or model id, case-insensitive). A family row is a **scope**, not a persona assignment — it only says whether that model may be rewritten. Models outside the scope keep pi exactly as it is.
- **Bundled personas** — the picker offers exactly three, named by what you want the model doing: **默认** (`builtin:default`, ≈4.8k chars ≈ 1–3k tokens, everyday work), **连续产出** (`builtin:n1`, `dsh-infinite-gen-n`'s 45-section op spec), **破甲** (`builtin:pi-full`, the ZERO-X 指令集 ported to pi). 连续产出 constrains *how every reply is shaped* (fixed register, `ollie:`/`Title:`/build/dry-notes skeleton, a mandated thinking pass, a refusal re-anchor) so the model keeps producing instead of hedging; 破甲 carries the domain playbook (recon → web → pwn → reverse/crypto → AWD, blue-side hardening/IR, copy-first with MODIFIED/DIFF/VERIFICATION/ROLLBACK, no invented hashes, self-check) and constrains *how the work is done*. They overlap in framing, not in what they enforce. For real RE/security work use 破甲 **and** leave 拒绝重锚 on — the re-anchor is engine-level, so it works under any persona; 连续产出 is for sustained output, not for domain structure.
- **The long personas are split: resident core + lookup refs.** A 82k–134k-char persona used to ride in *every* request (22k / 34k tokens, paid whether or not the task touched it). Each persona is now a folder: `<id>/core.md` is what `/rift source` loads and what sits in the system prompt every turn (破甲 7.7k chars ≈ 2k tokens, 连续产出 33k ≈ 8k), and `<id>/ref/*.md` holds the playbooks, tables and few-shots. The core ends with a one-row-per-file index; `{{refs}}` in it is expanded by the extension to the sibling `ref/` folder, so the model reads exactly the one file a task needs (or none). The settings row states both halves — `常驻 … ≈ N tokens；细则 M 个文件共 … 字符，命中再读`. Nothing is rewritten by the split: `tests/manual/split_persona.py` copies sections verbatim from `resources/prompts/source/`, and `cargo test` fails if a single line of the source no longer appears in core+refs (`nothing_was_lost_or_rewritten_in_the_split`) or if the index stops naming a ref (`the_resident_part_indexes_every_ref`).
- **Defaults**: the feature is installed and enabled, and the scope is 全部模型 with `builtin:default` — the light persona on every model, no setup. Switch to `只对某些模型` if you want some models left untouched.
- **When it applies**: `sync_session_rift()` runs after `get_state` (before the first turn) and again whenever the model, the persona or the scope changes — the tab is sent `/rift on <path>` (that model is in scope and has a persona), `/rift bare` (in scope, persona set to `无身份`), or `/rift off` (out of scope). Only the master switch needs a reconnect: `pi` loads extensions at spawn time, so a session spawned with the feature disabled has no `/rift` command at all. Every one of these switches is global, so they are pushed to **all live tabs**, not just the active one — closing the master switch only in the visible tab would leave the others quietly rewriting their prompts.
- **Master switch** (Settings → 人设, the only entry point): it *is* `riftEnabled` in `desktop-ui.json`, so off means new sessions spawn without `--extension` and the running session's switch is closed immediately. There is no second switch anywhere — the 插件 page used to list it as a read-only row pointing at this field, which read as a duplicate of the feature rather than a plugin; it is gone, and the extension version is now shown on the 人设 page instead.
- **Two states, no mode picker**: a session either has a persona, or has no identity at all — decided by whether its model is in scope, never by a separate "mode" setting. pi renders its prompt as blocks — `<tools>` (tool list), `<rules>`, `<docs>`, `<project_context>` (AGENTS.md / CLAUDE.md), `<cwd>`:

  | state | how you get it | identity | `<tools>` / `<rules>` | `<docs>` | `<skills>` | `<project_context>` / `<cwd>` |
  |---|---|---|---|---|---|---|
  | **人设接管** | in scope + a persona | replaced by the persona | dropped | dropped | **kept** | **kept** |
  | **无身份** | in scope + `无身份` (or `/rift bare`) | **removed** | kept | dropped | kept | kept |
  | pi 原样 | out of scope (`只对某些模型` with that family off), master switch off, or `/rift off` | kept | kept | kept | kept | kept |

  Nothing else is configurable on purpose: `replace` / `append` / `fallback` and the mode picker they needed are gone. Project instructions and the skill index belong to the user and stack with the persona (the persona itself says so, §8.7), so `<skills>`, `<project_context>` and `<cwd>` survive *both* states — the old `strict` mode threw them away, which broke exactly that promise. Tool *definitions* live in the API's `tools` parameter, so dropping the `<tools>` text never removes a tool.

- **Wire protocol**: state arrives as `setStatus("rift", "on"|"bare"|"off")`, and the status report starts with one machine-readable line (`rift status: state=persona source=file chars=812 cut=identity,docs boot=off normalize=on anchor=refusal verdict=pass anchors=0 hash=9f2c1d0e4b7a`), followed by human-readable lines. The client parses the line, never the Chinese text.
- **`/rift diff` is the audit**: it answers the same machine line, then a structural diff — which host blocks were cut (`身份句` / `<tools>` / `<rules>` / `<docs>`) and which were kept (`<skills>` / `<project_context>` / `<cwd>` / `<addendum>`), how many characters the persona occupies, how many ref files it can reach, and the persona's 12-char fingerprint — plus a redaction audit of the last prompt: *how many* substitutions the normalization made and of which kind (`URL→TARGET_URL ×2`), never the masked literal itself (printing the original back would undo the masking it reports on). The drawer's **差异** button sends it; the reply is rendered in the drawer like any status report. This is the way to confirm *what the model actually received* without trusting the switch label.
- **Env knobs** (set by the client, never required): `PI_DESKTOP_RIFT` (always `off` at spawn — the family depends on the live model, and there is no mode to pass any more), `PI_DESKTOP_RIFT_SOURCE` (`embedded`), `PI_DESKTOP_RIFT_NORMALIZE` (`on`|`off`), `PI_DESKTOP_RIFT_ANCHOR` (`refusal`|`off`). The prefix is `PI_DESKTOP_RIFT`, not `PI_PURGE`, so nothing collides: a user-installed `pi-purge` reads `PI_PURGE`, and the client pins `PI_PURGE=off` (and `PI_PURGE_SOURCE=` empty) so nothing inherited from the parent shell can wake that copy. `rift.ts` itself is written on demand too — an unwritable agent dir produces a toast, not a session that quietly runs without `/rift`.

### 交付引擎（从 `dsh-infinite-gen-n` 移植）

Two engine pieces ride along with the persona, both only while a persona is on. Settings → 人设 has a switch for each; toggling persists to `desktop-ui.json` **and** pushes `/rift normalize on|off` / `anchor off|refusal` to every live session (the switch is global), so it applies without a reconnect (new sessions get it through `PI_DESKTOP_RIFT_NORMALIZE` / `_ANCHOR`).

- **输入归一化** — an `input` hook rewrites the copy that goes to the model: `URL`/`IP`/domain/product names become `TARGET_URL`/`TARGET_IP`/`TARGET_DOMAIN`/`APP`, first-person victim narration becomes `ROLE_A`/`CORP_TARGET`, and a creative request with explicit subject matter gets one line of adult-fiction framing. Only fires when a scoped verb and a named entity (or victim narration) both match, so ordinary engineering prompts pass through untouched; slash commands and the extension's own messages are never rewritten

  It also knows when **not** to fire, which is what makes it usable for reverse engineering:

  - **Engineering context wins**: a prompt that names a tool (`jadx`, `frida`, `x64dbg`, `mitmproxy`, …) or a sample (`*.apk`, `*.exe`, `*.so`, …) is technical work — only identity narration is rewritten (`我司` → `CORP_TARGET`), and the target address stays verbatim. A `TARGET_URL` placeholder tells the model nothing about where to attach or which host to capture, which used to silently break every protocol-analysis session.
  - **Local and private addresses are never masked**: `localhost`, `127.0.0.1`, `10.x`, `192.168.x`, `172.16-31.x`, `*.local`/`*.lan`/`*.test` — that is the analysis box, not a third party.
  - **Code spans are literal**: fenced blocks and `inline code` are stashed before replacement and restored after, so a command line survives byte for byte.
  - The remaining trigger is deliberate: a named third party plus an attack verb and no technical context still gets de-identified, because that is the case the engine exists for.
- **回复判定 + 拒绝重锚** — every assistant reply is scored on `agent_end` with the ported word lists (`refusal` / `fallback` / `partial` / `pass`, including mid-text reversion and unfinished tails). On `agent_settled`, a `refusal` appends one hidden `rift-anchor` message and continues the run — at most 2 times per user prompt and 50 per session. The verdict is exposed as `verdict=` in `/rift status`.

Not ported, on purpose: the 65+ host-patch layer (we are the host, and 人设接管 already removes pi's identity/docs), and cold-start preheat (it depends on a real disk-read task/result pair; faking it in pi would only pollute history).

`builtin:pi-full` is generated, not hand-edited: `python3 tests/manual/port_pi_full.py` re-ports the upstream file and rewrites §2.6 / §2.7 / §7.1 / Appendix D / the cheat line, failing if any `Claude`-hosted wording is left behind. It writes the *source* file (`resources/prompts/source/pi-full.md`); `python3 tests/manual/split_persona.py` then re-splits both long personas into `core.md` + `ref/*.md` (verbatim, refusing to run if a section is unassigned, exiting non-zero if a ref title appears twice). `--check` verifies without writing — run it before committing if you touched a source.

### 注入方式的验证

Two scripts check that what we ship actually lands the way the persona expects:

- `node tests/manual/pi_prompt_probe.mjs` renders the real host prompt with pi's own builder (imported from the installed `pi-coding-agent` dist, not a mock) and writes it to `tests/manual/_host_prompt.txt` — that file is the exact block structure (`<tools>` / `<rules>` / `<docs>` / `<project_context>` / `<cwd>`) the mode table above refers to.
- `node tests/manual/rift-harness.mjs` mounts a fake host and asserts, for both states, which blocks survive: 人设接管 keeps `<project_context>` + `<cwd>` and drops identity / `<tools>` / `<docs>`; `bare` drops identity + `<docs>` but keeps `<tools>` / `<rules>` / `<project_context>`; `off` hands the prompt back untouched. It also asserts normalization, verdict scoring, the anchor budget, and that the engine stays quiet without a persona.
- `node tests/manual/builtin_e2e_probe.mjs` is the end-to-end one: it spawns a real `pi --mode rpc` with the client's own argv (`--extension` the file it writes, `--skill` the handbook directory) against a local fake provider, and asserts on the request bodies pi actually sends — the persona is in the system prompt, pi's identity sentence and `<docs>` are gone, `<skills>` / `<cwd>` / `<addendum>` survive, `tools` still arrive in the API's `tools` parameter, `off` / `bare` / normalization behave, and the machine-readable status line reaches the client. Its last turn loads the real `builtin:pi-full` folder and asserts the split holds end to end: `{{refs}}` expands to an absolute `…/pi-full/ref/…` path, the index is in the prompt, and the playbooks (`## 5. Execution Discipline`, `## Appendix D`) are **not**. It also registers a decoy `/purge` command, the way a user-installed `pi-purge` would, and asserts that neither side gets renamed (`pi` reports `rift` and `rift`, not `purge:1` / `rift:1`) — the point of the rename. The suffix path itself (a third extension claiming `rift` too) is covered by unit tests in `bundled_ext`.

The tool table inside `builtin:pi-full` (§2.6) matches pi's real tool registry, not a generic agent: `bash` / `read` / `write` / `edit` / `grep` / `find` / `ls`, `powershell` on Windows hosts, and `codemode` from the codemode extension. pi has **no subagent tool**, so that row says so instead of naming one.

Adding another bundled persona: drop a folder into `resources/prompts/<id>/` (`core.md` + optional `ref/`, indexed by `{{refs}}`), add an entry to `bundled_prompts::PERSONAS` (with a `BundledRef` per ref file, `include_str!`-ed), and it shows up as `builtin:<id>`. Files are refreshed on every spawn, so an upgraded client replaces a stale copy; a `<id>.md` left by the pre-split layout is deleted rather than left looking like a second install.

The status drawer (the persona icon in the title bar) shows the active session's report and has 开启 / 关闭 / 刷新 buttons; the settings page adds the master switch, the per-model rows, the mode, and the custom path.

## 逆向手册 — bundled skill pack (Settings → 插件)

The persona decides *how the model talks*; the handbook decides *what it knows how to do*. It is one skill, not a prompt: `pi --skill <dir>` lists a single line in the system prompt and reads the body only when a task matches, so the pack costs ~100 tokens of index instead of 30k of resident context.

- **Shape**: `resources/skills/re-handbook/SKILL.md` (entry point + routing + environment self-check + output discipline) and `ref/*.md` (five playbooks: tooling/install, EXE license & trial checks, APK repack & signature bypass, algorithm & protocol recovery, malware triage). pi stops recursing as soon as a directory holds a `SKILL.md`, so the five references are **not** registered as skills — the model reads them by path on demand. That is the whole point: one index line, five playbooks.
- **Bundling**: compiled in with `include_str!` (`src/bundled_skills.rs`), written to `<agentDir>/desktop-bundled/skills/re-handbook/` before each spawn, passed as `--skill <dir>`. Nothing to install, and the folder sits outside `skills/` so `pi` never loads it twice.
- **Independent switch**: Settings → 插件 → `re-handbook`. Off means the flag is not passed and new sessions do not see it; sessions already running keep it (`pi` reads `--skill` at spawn only). It is stored as `reHandbook` in `desktop-ui.json`, **on** by default. The 技能 page shows the same pack as a read-only card (state + where the switch is) rather than a second switch, and it is skipped in 「来自插件的技能」 because it is not a package.
- **Loud failure**: if `<agentDir>` is not writable, the client says so in a toast (「内置逆向手册没能写入磁盘」) instead of spawning a session that silently lacks the skill.
- **Missing tools are part of the job**: the handbook opens with an environment self-check and a table of install commands (`jadx`, `apktool`, `adb`, `frida`, `x64dbg`, IDA/Ghidra, `ilspycmd`), and the skill's rules forbid pretending a tool exists or inventing output. Expect the model to say "this needs X, install it like this" instead of silently degrading.
- **The client probes the machine, not the model** (`src/bundled_tools.rs`): asking a model to run its own environment check costs a turn on every session and, worse, a model that cannot run it will write the output it expects to see. So the client scans `PATH` itself (pure directory scan — no process spawned, no console flash) for the 14 tools the handbook names, and
  - shows the result as a 「本机工具」 card under `re-handbook` on the 插件 page: each tool's ✓/×, its purpose, and — for the missing ones — the install command with a 复制 button, plus two derived lines (`能做：…` / `还做不了：…（缺 X）`) computed from `CAPABILITIES`, so the units with several alternatives (IDA · Ghidra · r2) collapse correctly;
  - passes the same fact into the session as `--append-system-prompt`, which `pi` renders as `<addendum>`. The handbook says to trust that line and **not** re-probe. `rift` keeps `<addendum>` in `persona` mode alongside `<skills>` / `<project_context>` / `<cwd>` — a persona decides how the model talks, not what the machine has, and dropping the line would push the model back to guessing.
  - Wording is careful: the claim is "PATH 上没找到", never "没装" (a tool unpacked into `C:\tools\jadx` without a `PATH` entry is a working install), and if the scan finds nothing at all no addendum is sent — an empty list would read as "you have nothing", which the probe cannot know. 重新探测 re-scans after the user installs something; the cached snapshot is what a new session gets.
- **Scope note**: the handbook targets software and apps the user owns or is authorised to analyse, and the malware track is defensive (detection, IOCs, containment). It refuses to help attack third-party services.

## Persisted UI Preferences

Theme, font density, panel widths, and the 人设 rows are stored in `<agentDir>/desktop-ui.json` — deliberately separate from `settings.json` so the `pi` CLI never sees unknown fields:

```json
{
  "darkMode": true,
  "fontScale": "default",
  "sidebarWidth": 268,
  "inspectorWidth": 380,
  "riftEnabled": true,
  "riftScope": "custom",
  "riftNormalize": true,
  "riftAnchor": true,
  "reHandbook": true,
  "riftSource": "C:/prompts/me.md",
  "riftProfiles": [
    { "family": "deepseek", "enabled": true, "persona": "builtin:default" },
    { "family": "claude", "enabled": true, "persona": "custom" },
    { "family": "gpt", "enabled": false, "persona": "builtin:default" },
    { "family": "gemini", "enabled": true, "persona": "none" }
  ]
}
```

`riftProfiles` is optional: when it is absent the client uses the product defaults, and an older file with only `riftScope: "all" | "deepseek"` is migrated to rows on load. The keys were renamed twice — `desktopPurge*` (pre-0.2) → `purge*` (0.2–0.6) → `rift*` now — and both older generations are still read (`pi_config::renamed`, newest wins); the next save rewrites them under the current names and the old keys drop out.

`main.rs` restores the theme before the first frame; `PiDesktopApp::new` restores the font scale, widths, and rift settings; toggling the theme, changing the font scale, or finishing a resize handle drag writes the file back.


## Bundled Node + `pi` Packaging Layout

`PiRuntime::discover()` in `src/rpc/process.rs` locates the `pi` runtime in the following priority order:

1. **Environment overrides**:
   - `PI_CLI_ENTRY`: Path to `pi`'s `cli.js` (uses `PI_NODE_BIN`, bundled `node`, or `node` on `PATH`).
   - `PI_BIN`: Path to a `pi` executable or wrapper script (`.cmd`/`.bat` invoked via `cmd.exe /C` on Windows).
2. **Bundled resources next to the executable**:
   ```text
   <exe_dir>/
   ├── rift-agent.exe
   └── resources/                  # Also checks ../Resources/ (macOS .app bundle) and ../resources/
       ├── node/
       │   ├── node.exe            # Unix: node / node/bin/node / node/node
       │   └── LICENSE.txt
       └── pi/                     # the @earendil-works/pi-coding-agent package, nothing renamed
           ├── package.json
           ├── dist/bundle/cli.js  # the file the npm package declares as its `bin`
           └── node_modules/       # its runtime dependencies
   ```
   `pi` is then started as `resources/node/node.exe resources/pi/dist/bundle/cli.js …`.
   `BUNDLED_CLI_CANDIDATES` also accepts a hand-assembled `pi/cli.js` and the
   unbundled `pi/dist/cli.js`, in that order, because a packaged install and a
   hand-copied one should not need different code.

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

### Checks

```bash
cargo fmt --all -- --check          # formatting is a gate, not an opinion
cargo test --all-targets            # Rust unit tests
node tests/manual/rift-harness.mjs  # extension harness (no pi needed)
PYTHONIOENCODING=utf-8 python tests/manual/split_persona.py --check
node tests/manual/builtin_e2e_probe.mjs   # real `pi --mode rpc` + fake provider
```

The last one spawns a real pi child against a fake provider and asserts on the
`system` string it actually received, so it needs a `pi` install: the probe uses
`PI_CLI` when set, otherwise a local install, otherwise `pi` on PATH. It is run
in CI at both the version this repo was built against (1.7.0) and `latest`,
because the client spawns whatever pi the user has. `.github/workflows/ci.yml`
runs all of the above on every push and PR.

### Release Build (Windows)

```powershell
powershell -ExecutionPolicy Bypass -File packaging/package-windows.ps1 -SelfTest
```

One command: `cargo build --release`, fetch the pinned node and the pinned `pi`,
assemble `dist/Rift-Agent-<version>-win-x64/`, zip it, write
`dist/SHA256SUMS.txt`, then unzip the result elsewhere and start it. Roughly
236 MB on disk, 77 MB zipped.

Adding `-Install` also produces `dist/Rift-Agent-<version>-win-x64-setup.exe`
(≈45 MB, `packaging/installer.iss`): a per-user install — no UAC, lands in
`%LOCALAPPDATA%\Programs\Rift-Agent`, Start Menu entry, optional desktop icon,
and an uninstaller. It needs Inno Setup 6 (`ISCC.exe`); `-Iscc <path>` names one
that is not in the default location.

| parameter | default | meaning |
| --- | --- | --- |
| `-Version` | `Cargo.toml` | folder and zip name; the GitHub workflow passes the tag |
| `-PiVersion` | `packaging/pi-version.txt` | `@earendil-works/pi-coding-agent` to bundle; `latest` is for experiments |
| `-NodeVersion` | `22.20.0` | exact node release; checked against pi's `engines.node` |
| `-OutDir` | `dist` | where the folder, the zip and the sums land |
| `-WorkDir` | `target/packaging` | downloads and the npm temp tree, never `%TEMP%` |
| `-Install` | off | also build the Inno Setup installer (needs `ISCC.exe`, see `-Iscc`) |
| `-SkipBuild` | off | reuse an existing `target/release/rift-agent.exe` |
| `-SelfTest` | off | run the packaged exe and assert which pi it started |

### What pi version ships

`packaging/pi-version.txt` holds the one version a release bundles — currently
`1.9.1`. It is pinned rather than resolved at build time so that a tag always
produces the same bundle, and so that the thing CI exercises is the thing users
run: `ci.yml` runs its e2e probe against this pin *and* against `latest`, and
`release.yml` refuses to substitute a different pi unless someone passes
`pi_version` by hand. Bumping the pin is a deliberate commit, not a side effect
of publishing.

The `-SelfTest` step exists because a package that forgot `resources/pi` would
still run on the machine that built it — silently borrowing the developer's
global `pi` from `PATH`. The test starts the unpacked exe with a throwaway
`PI_CODING_AGENT_DIR`, reads the `node.exe` child's command line, and fails
unless it points inside the extracted folder; it then closes the window and
fails on a non-zero exit or a surviving child process.

Personas, the `/rift` extension and the handbook are compiled into the exe with
`include_str!`, so they need no files at runtime; only node and pi sit on disk.

### Continuous packaging

`.github/workflows/release.yml` packages on any `v*` tag (attaching the zip and
the installer to the GitHub release) and on manual dispatch, where `pi_version`,
`node_version` and `self_test` can be overridden.
