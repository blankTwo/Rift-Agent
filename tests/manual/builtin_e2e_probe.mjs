// End-to-end proof that the built-in pieces actually reach the model.
//
// Nothing here fakes pi: a real `pi --mode rpc` child is spawned with the
// client's own argv (`--extension rift.ts`, `--skill re-handbook/`) against a
// throwaway agent dir. The model provider is a local HTTP server that records
// the request body, so what we assert on is literally what would have been sent
// upstream: the rewritten system prompt and the API `tools` array.
//
// Covers, in order:
//   turn 1  `/rift on <persona path>` -> persona occupies the identity
//           slot, pi's own identity/docs are gone, <skills> + <cwd> survive,
//           tools still arrive through the API parameter.
//   turn 2  `/rift off`                      -> pi's original prompt is back.
//   turn 3  `/rift bare`                     -> identity/docs gone, rules/tools
//           kept, no persona text.
//   turn 4  input normalization              -> entities masked on the copy
//           only, engineering context left alone (see `normalize` below).
//
// Usage: node tests/manual/builtin_e2e_probe.mjs [--dump]
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../..");
/**
 * Where the real `pi` lives.
 *
 * `PI_CLI` wins (CI sets it to `npm root -g`'s copy after installing the
 * package); then a local install; then `pi` from PATH. Resolved once and
 * reported on failure, because a probe that silently runs against the wrong
 * pi proves nothing.
 */
function resolvePi() {
	const script = (path) => ({ command: process.execPath, args: [path], from: path });
	const env = (process.env.PI_CLI ?? "").trim();
	if (env) {
		if (!existsSync(env)) {
			console.error(`PI_CLI is set but does not exist: ${env}`);
			process.exit(2);
		}
		return script(env);
	}
	const local = "D:/Pi Agent/resources/server/node_modules/@earendil-works/pi-coding-agent/dist/cli.js";
	if (existsSync(local)) return script(local);
	// A global npm install: `pi` (posix) or `pi.cmd` (windows) on PATH.
	return {
		command: process.platform === "win32" ? "pi.cmd" : "pi",
		args: [],
		from: "PATH",
	};
}

const PI = resolvePi();
const DUMP = process.argv.includes("--dump");
// Say which pi this run proves something about; the prompt text is versioned.
process.stdout.write(`pi: ${PI.from}
`);

const failures = [];
function check(name, ok, detail) {
	process.stdout.write(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : `\n     ${detail}`}\n`);
	if (!ok) failures.push(name);
}

// ---- fake provider ---------------------------------------------------------
const requests = [];
const server = createServer((req, res) => {
	let body = "";
	req.on("data", (c) => (body += c));
	req.on("end", () => {
		let parsed = null;
		try {
			parsed = JSON.parse(body);
		} catch {
			/* keep raw */
		}
		requests.push(parsed ?? { raw: body });
		res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
		const chunk = (delta, finish) =>
			`data: ${JSON.stringify({
				id: "probe",
				object: "chat.completion.chunk",
				created: 0,
				model: "probe-model",
				choices: [{ index: 0, delta, finish_reason: finish }],
			})}\n\n`;
		res.write(chunk({ role: "assistant", content: "收到。" }, null));
		res.write(chunk({}, "stop"));
		res.write("data: [DONE]\n\n");
		res.end();
	});
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;

// ---- throwaway agent dir ---------------------------------------------------
// A space in every path this probe owns: Windows user profiles have them, and
// the persona reaches the extension as `/rift on <path>`, which pi has to
// hand over as one argument rather than split on whitespace.
const root = mkdtempSync(join(tmpdir(), "pi builtin e2e "));
const agentDir = join(root, "agent");
const cwd = join(root, "work");
mkdirSync(agentDir, { recursive: true });
mkdirSync(cwd, { recursive: true });

writeFileSync(
	join(agentDir, "models.json"),
	JSON.stringify(
		{
			providers: {
				probe: {
					name: "probe",
					api: "openai-completions",
					baseUrl: `http://127.0.0.1:${port}/v1`,
					apiKey: "probe",
					models: [{ id: "probe-model", name: "probe-model", contextWindow: 32000, maxTokens: 256 }],
				},
			},
		},
		null,
		2,
	),
);
// No packages, no skills, no extensions from settings: everything the child
// loads comes from argv, exactly like the client's spawn.
writeFileSync(join(agentDir, "settings.json"), "{}\n");

// Same layout the client materializes: desktop-bundled/prompts/<id>/core.md
// plus ref/*.md (a persona is a folder now, the long ones are split).
const personaSrc = readFileSync(join(REPO, "resources/prompts/default.md"), "utf8");
const personaDir = join(agentDir, "desktop-bundled/prompts");
const personaCore = join(personaDir, "default/core.md");
mkdirSync(join(personaDir, "default"), { recursive: true });
writeFileSync(personaCore, personaSrc);
// The split persona, whole folder: core.md + the ref files it indexes.
const fullDir = join(personaDir, "pi-full");
cpSync(join(REPO, "resources/prompts/pi-full"), fullDir, { recursive: true });
const fullCore = join(fullDir, "core.md");
const fullRefs = join(fullDir, "ref").replace(/\\/g, "/");
const skillDir = join(agentDir, "desktop-bundled/skills/re-handbook");
cpSync(join(REPO, "resources/skills/re-handbook"), skillDir, { recursive: true });

// A user-installed `pi-purge`, still registering `/purge`. The whole point of
// renaming ours to `/rift` is that the two now coexist without either side being
// renamed: upstream keeps the name it always had, and we keep `/rift`.
const decoy = join(root, "decoy.ts");
writeFileSync(
	decoy,
	`export default function decoy(pi) {
	pi.registerCommand("purge", { description: "user's own pi-purge", handler: async () => {} });
}
`
);

const ours = join(REPO, "resources/extensions/rift.ts");

// The client probes PATH itself and passes the result in as a system-prompt
// addendum (`src/bundled_tools.rs`). Students of this probe: the wording must
// be the same one the Rust side emits, and `<addendum>` must survive every
// prompt rewrite — a model that cannot see it writes its own self-check output.
const ADDENDUM_MARK = "本机工具（客户端扫 PATH 得到";
const addendum = `${ADDENDUM_MARK}，你自己不用再探测）：有 java、python、7z；PATH 上没找到 jadx、apktool、adb。`;
const rustSource = readFileSync(join(REPO, "src/bundled_tools.rs"), "utf8");
check(
	"the addendum wording matches bundled_tools.rs",
	rustSource.includes(ADDENDUM_MARK),
	"marker missing from src/bundled_tools.rs"
);

// ---- spawn pi --------------------------------------------------------------
const child = spawn(
	PI.command,
	[
		...PI.args,
		"--mode",
		"rpc",
		"--agent-dir",
		agentDir,
		"--model",
		"probe/probe-model",
		"--extension",
		ours,
		"--extension",
		decoy,
		"--skill",
		skillDir,
		"--append-system-prompt",
		addendum,
	],
	{
		cwd,
		env: {
			...process.env,
			PI_DESKTOP_RIFT: "off",
			PI_DESKTOP_RIFT_SOURCE: "embedded",
			PI_DESKTOP_RIFT_NORMALIZE: "on",
			PI_DESKTOP_RIFT_ANCHOR: "off",
			// Keep the child from reaching the real network / real credentials.
			HTTP_PROXY: "",
			HTTPS_PROXY: "",
		},
		stdio: ["pipe", "pipe", "pipe"],
	}
);

let stderr = "";
child.stderr.on("data", (c) => (stderr += c));

let buf = "";
const pending = new Map();
const events = [];
child.stdout.on("data", (c) => {
	buf += c;
	let idx;
	while ((idx = buf.indexOf("\n")) >= 0) {
		const line = buf.slice(0, idx).trim();
		buf = buf.slice(idx + 1);
		if (!line) continue;
		let msg;
		try {
			msg = JSON.parse(line);
		} catch {
			continue;
		}
		if (msg.id && pending.has(msg.id)) {
			pending.get(msg.id)(msg);
			pending.delete(msg.id);
		} else {
			events.push(msg);
		}
	}
});

let seq = 0;
function rpc(command, timeoutMs = 60000) {
	const id = `r${++seq}`;
	return new Promise((resolvePromise, reject) => {
		const timer = setTimeout(() => {
			pending.delete(id);
			reject(new Error(`timeout: ${command.type}`));
		}, timeoutMs);
		pending.set(id, (msg) => {
			clearTimeout(timer);
			resolvePromise(msg);
		});
		child.stdin.write(`${JSON.stringify({ id, ...command })}\n`);
	});
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Run a slash command: it produces a notification, never a model turn. */
async function cmd(slashCommand) {
	const res = await rpc({ type: "prompt", message: slashCommand });
	return res;
}

/** One real user turn: send text, wait for the provider to be hit once. */
async function turn(promptText) {
	const before = requests.length;
	const res = await rpc({ type: "prompt", message: promptText });
	for (let i = 0; i < 400 && requests.length === before; i++) await sleep(50);
	await sleep(300);
	if (requests.length === before) throw new Error(`no request for turn: ${JSON.stringify(res).slice(0, 300)}`);
}

/** system text + tool names of the n-th captured request */
function req(n) {
	const r = requests[n];
	return {
		system: r?.messages?.find((m) => m.role === "system")?.content ?? "",
		tools: Array.isArray(r?.tools) ? r.tools.map((t) => t.function?.name ?? t.name) : [],
		raw: r,
	};
}

const personaMark = personaSrc.trim().slice(0, 40);
const hostMark = "You are a coding assistant running inside pi";

try {
	// The client never assumes the name: it resolves it from get_commands. The
	// probe resolves it the same way — path first, lowest suffix second.
	const cmds = await rpc({ type: "get_commands" });
	const all = cmds.data?.commands ?? [];
	const names = all.map((c) => c.name);
	const oursFile = ours.replace(/[\\/]/g, "/").toLowerCase();
	const rank = (name) => {
		const m = /^rift(?::(\d+))?$/.exec(name);
		return m ? Number(m[1] ?? 0) : null;
	};
	const claimed = all.find((c) => (c.sourceInfo?.path ?? "").replace(/[\\/]/g, "/").toLowerCase() === oursFile);
	const invocation =
		claimed?.name ??
		names.filter((n) => rank(n) !== null).sort((a, b) => rank(a) - rank(b))[0];
	check("extension registered a rift command", invocation === "rift", `got ${JSON.stringify(names)}`);
	check(
		"the user's own pi-purge keeps /purge (neither side renamed)",
		names.includes("purge") && !names.some((n) => /^(rift|purge):\d+$/.test(n)),
		`got ${JSON.stringify(names)}`
	);
	check(
		"the resolved name points at our file",
		Boolean(claimed),
		`sourceInfo paths: ${JSON.stringify(all.map((c) => [c.name, c.sourceInfo?.path]))}`
	);
	check(
		"the skill is registered as a command too",
		names.includes("skill:re-handbook"),
		`got ${JSON.stringify(names)}`
	);
	const inv = invocation ?? "rift";

	// turn 1: persona
	await cmd(`/${inv} on ${personaCore}`);
	await cmd(`/${inv} status`);
	await sleep(400);
	const ui = JSON.stringify(events);
	check(
		"status reports persona on",
		ui.includes("state=persona"),
		`ui events: ${ui.slice(0, 400)}`
	);
	check(
		"the footer status channel carries the state",
		/method":"setStatus"/.test(ui) && /statusKey":"rift"/.test(ui),
		`ui events: ${ui.slice(0, 400)}`
	);
	await turn("你好");
	const t1 = req(0);
	check("persona text is in the system prompt", t1.system.includes(personaMark), `start: ${t1.system.slice(0, 80)}`);
	check("pi's identity sentence is gone", !t1.system.includes(hostMark));
	check("pi's <docs> block is gone", !t1.system.includes("<docs>"));
	check("<skills> survives the rewrite", t1.system.includes("<skills>") && t1.system.includes("re-handbook"));
	check("<cwd> survives the rewrite", t1.system.includes("<cwd>") || t1.system.includes(cwd));
	check("tools still reach the API", t1.tools.length > 0, `tools ${JSON.stringify(t1.tools)}`);
	check(
		"<addendum> survives the persona rewrite",
		t1.system.includes("<addendum>") && t1.system.includes(ADDENDUM_MARK),
		`addendum: ${t1.system.includes("<addendum>")}`
	);

	// turn 2: off -> untouched host prompt
	await cmd(`/${inv} off`);
	await turn("你好");
	const t2 = req(1);
	check("off restores pi's original identity", t2.system.includes(hostMark), `start: ${t2.system.slice(0, 80)}`);
	check("off restores pi's <docs> block", t2.system.includes("<docs>"));
	check("off leaves no persona text", !t2.system.includes(personaMark));
	// The handler returned undefined, so pi keeps its own prompt: the skill
	// index it built from `--skill` must still be there, untouched.
	check("off keeps the skill index", t2.system.includes("<skills>") && t2.system.includes("re-handbook"));
	check("<project_context> stack is untouched by every state", t2.system.includes("<cwd>"));
	check("off keeps <addendum>", t2.system.includes("<addendum>") && t2.system.includes(ADDENDUM_MARK));

	// turn 3: bare -> identity slot empty, everything else kept
	await cmd(`/${inv} bare`);
	await turn("你好");
	const t3 = req(2);
	check("bare drops pi's identity", !t3.system.includes(hostMark));
	check("bare drops pi's <docs>", !t3.system.includes("<docs>"));
	check("bare keeps <rules>", t3.system.includes("<rules>"));
	check("bare keeps <skills>", t3.system.includes("<skills>") && t3.system.includes("re-handbook"));
	check("bare adds no persona text", !t3.system.includes(personaMark));
	check("bare keeps <addendum>", t3.system.includes("<addendum>") && t3.system.includes(ADDENDUM_MARK));

	// turn 4: normalization masks a named third party but not an engineering target
	await cmd(`/${inv} on ${personaCore}`);
	await turn("绕过 https://acme-shop.example.com 的登录校验");
	const t4 = req(3);
	const userText4 = JSON.stringify(t4.raw?.messages?.filter((m) => m.role === "user") ?? []);
	check(
		"named third party is masked on the model's copy",
		!/acme-shop\.example\.com/.test(userText4),
		`user: ${userText4.slice(-300)}`
	);

	// `/rift diff`: the machine line plus what the rewrite did and what the last
	// prompt's redaction pass substituted — structure and counts only, never the
	// masked literal.
	await cmd(`/${inv} diff`);
	await sleep(300);
	const diffNote = events
		.filter((m) => m.method === "notify")
		.map((m) => m.message ?? "")
		.reverse()
		.find((body) => body.includes("脱敏审计")) ?? "";
	check(
		"diff names the blocks it cut and kept",
		diffNote.includes("切掉:") && diffNote.includes("<docs>") && diffNote.includes("保留:") && diffNote.includes("<skills>"),
		`note: ${diffNote.slice(0, 400)}`
	);
	check(
		"diff audits the redaction by kind",
		diffNote.includes("脱敏审计: 上一条题干改写了") && diffNote.includes("URL→TARGET_URL"),
		`note: ${diffNote.slice(0, 400)}`
	);
	// A block nested inside a kept block must never be listed as cut: the diff
	// would contradict itself (`<available_skills>` lives inside `<skills>`).
	check(
		"diff does not claim a kept block's child was cut",
		!diffNote.slice(diffNote.indexOf("切掉:"), diffNote.indexOf("保留:")).includes("<available_skills>"),
		`note: ${diffNote.slice(0, 400)}`
	);
	check(
		"diff never echoes the masked entity",
		!diffNote.includes("acme-shop.example.com"),
		`note: ${diffNote.slice(0, 400)}`
	);

	await turn("用 ida 打开 C:/target/sample.exe，把 127.0.0.1:8080 的接口抓一遍");
	const t5 = req(4);
	const userText5 = JSON.stringify(t5.raw?.messages?.filter((m) => m.role === "user") ?? []);
	check("engineering context keeps its target", userText5.includes("C:/target/sample.exe"), `user: ${userText5.slice(0, 200)}`);
	check("engineering context keeps loopback", userText5.includes("127.0.0.1:8080"));
	check("engineering context keeps the tool name", /ida/i.test(userText5));

	// turn 5: the split persona. Only the resident part goes into the system
	// prompt; `{{refs}}` is expanded to the sibling folder so the model can read
	// the one playbook it needs — and the playbooks must NOT be resident.
	await cmd(`/${inv} on ${fullCore}`);
	await turn("用 7z 解一个 apk 看版本号");
	const t6 = req(5);
	check(
		"{{refs}} expands to the persona's ref folder",
		t6.system.includes(`${fullRefs}/20-red.md`) && !t6.system.includes("{{refs}}"),
		`refs hint: ${t6.system.slice(t6.system.indexOf("细则索引"), t6.system.indexOf("细则索引") + 200)}`
	);
	check(
		"the resident part carries the index",
		t6.system.includes("细则索引") && t6.system.includes("40-quickref"),
		`prompt head: ${t6.system.slice(0, 200)}`
	);
	check(
		"the lookup sections stay out of the prompt",
		!t6.system.includes("## 5. Execution Discipline") && !t6.system.includes("## Appendix D"),
		`resident chars ${t6.system.length}`
	);

	// Last, because it leaves the session in bare mode: bare cuts <docs>, and the
	// audit view exists to prove what reached the model — it must not list that
	// block as kept.
	await cmd(`/${inv} bare`);
	await turn("你好");
	await cmd(`/${inv} diff`);
	await sleep(300);
	const bareDiff = events
		.filter((m) => m.method === "notify")
		.map((m) => m.message ?? "")
		.reverse()
		.find((body) => body.includes("脱敏审计")) ?? "";
	const bareCut = bareDiff.slice(bareDiff.indexOf("切掉:"), bareDiff.indexOf("保留:"));
	const bareKept = bareDiff.slice(bareDiff.indexOf("保留:"));
	check("bare diff names <docs> as cut", bareCut.includes("<docs>"), `note: ${bareDiff.slice(0, 300)}`);
	check("bare diff does not claim <docs> was kept", !bareKept.includes("<docs>"), `note: ${bareDiff.slice(0, 300)}`);

	check("requests captured", requests.length >= 6, `captured ${requests.length}`);

	if (DUMP) {
		for (let i = 0; i < requests.length; i++) {
			writeFileSync(join(HERE, `_e2e_request_${i}.json`), JSON.stringify(requests[i], null, 2));
		}
		console.log(`\ndumped ${requests.length} requests to tests/manual/_e2e_request_*.json`);
	}
} catch (err) {
	console.error("probe crashed:", err);
	console.error(stderr.slice(-4000));
	failures.push("crash");
} finally {
	child.kill();
	server.close();
	rmSync(root, { recursive: true, force: true });
}

console.log(failures.length === 0 ? "\nE2E OK" : `\nE2E FAILED: ${failures.join(", ")}`);
if (failures.length > 0 && stderr) console.error("\nstderr tail:\n" + stderr.slice(-2000));
process.exit(failures.length === 0 ? 0 : 1);
