// Real-machine probe: a real `pi --mode rpc` child, our real `rift.ts`, and a
// real model behind a recording proxy.
//
// The other probes fake the provider, so they can only prove what we *send*. This
// one forwards every request to a real OpenAI-compatible endpoint and keeps the
// body, so the same run proves two things at once: what pi sent upstream, and that
// the model still answers after the prompt was rewritten (a rewrite that breaks
// the request shows up as an empty or 4xx reply from the model itself).
//
// It also exercises the rollback premise of `fix(rift): a refused switch must not
// claim the session is off`: after `/rift on <missing file>` the extension must
// keep rewriting with the previous persona, and the next request has to show that.
//
// Usage:
//   REAL_BASE_URL=https://api.example.com/v1 \
//   REAL_API_KEY=sk-... \
//   REAL_MODEL=deepseek-v4.1-flash \
//   node tests/manual/real_model_probe.mjs
//
// Nothing here is committed to a config: the agent dir is a temp dir, and the key
// is only read from the environment.
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../..");

const BASE_URL = (process.env.REAL_BASE_URL ?? "").replace(/\/+$/, "");
const API_KEY = process.env.REAL_API_KEY ?? "";
const MODEL_ID = process.env.REAL_MODEL ?? "";
if (!BASE_URL || !API_KEY || !MODEL_ID) {
	console.error("set REAL_BASE_URL, REAL_API_KEY and REAL_MODEL");
	process.exit(2);
}
const upstreamUrl = new URL(BASE_URL);
console.log(`upstream: ${upstreamUrl.origin}${upstreamUrl.pathname} · model: ${MODEL_ID}`);

function resolvePi() {
	const env = (process.env.PI_CLI ?? "").trim();
	if (env && existsSync(env)) return { command: process.execPath, args: [env], from: env };
	const local = "D:/Pi Agent/resources/server/node_modules/@earendil-works/pi-coding-agent/dist/cli.js";
	if (existsSync(local)) return { command: process.execPath, args: [local], from: local };
	return { command: process.platform === "win32" ? "pi.cmd" : "pi", args: [], from: "PATH" };
}
const PI = resolvePi();
console.log(`pi: ${PI.from}`);

const failures = [];
function check(name, ok, detail) {
	console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : `\n     ${detail}`}`);
	if (!ok) failures.push(name);
}

// ---- recording proxy -------------------------------------------------------
const requests = [];
const replies = [];
const server = createServer((req, res) => {
	let body = "";
	req.on("data", (chunk) => (body += chunk));
	req.on("end", async () => {
		if (req.method !== "POST") {
			res.writeHead(405).end();
			return;
		}
		let parsed = null;
		try {
			parsed = JSON.parse(body);
		} catch {
			/* recorded raw below */
		}
		requests.push(parsed ?? { raw: body });

		let upstream;
		try {
			upstream = await fetch(`${BASE_URL}${req.url.replace(/^\/v1/, "")}`, {
				method: "POST",
				headers: { "content-type": "application/json", authorization: `Bearer ${API_KEY}` },
				body,
			});
		} catch (err) {
			replies.push({ error: String(err), text: "" });
			res.writeHead(502, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: `proxy: ${err}` } }));
			return;
		}
		res.writeHead(upstream.status, {
			"content-type": upstream.headers.get("content-type") ?? "application/json",
		});
		if (!upstream.body) {
			replies.push({ status: upstream.status, text: "" });
			res.end();
			return;
		}
		const reader = upstream.body.getReader();
		const decoder = new TextDecoder();
		let raw = "";
		for (;;) {
			const { value, done } = await reader.read();
			if (done) break;
			const text = decoder.decode(value, { stream: true });
			raw += text;
			res.write(text);
		}
		res.end();
		replies.push({ status: upstream.status, text: sseText(raw) });
	});
});

/** Concatenate the assistant content deltas out of an SSE or JSON response. */
function sseText(raw) {
	let out = "";
	for (const line of raw.split("\n")) {
		if (!line.startsWith("data:")) continue;
		const payload = line.slice(5).trim();
		if (!payload || payload === "[DONE]") continue;
		try {
			const parsed = JSON.parse(payload);
			out += parsed.choices?.[0]?.delta?.content ?? "";
		} catch {
			/* not a JSON data line */
		}
	}
	if (out) return out;
	try {
		const parsed = JSON.parse(raw);
		return parsed.choices?.[0]?.message?.content ?? "";
	} catch {
		return "";
	}
}

await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;

// ---- throwaway agent dir ---------------------------------------------------
const root = mkdtempSync(join(tmpdir(), "pi real model "));
const agentDir = join(root, "agent");
const cwd = join(root, "work");
mkdirSync(agentDir, { recursive: true });
mkdirSync(cwd, { recursive: true });

writeFileSync(
	join(agentDir, "models.json"),
	JSON.stringify(
		{
			providers: {
				real: {
					name: "real",
					api: "openai-completions",
					baseUrl: `http://127.0.0.1:${port}/v1`,
					apiKey: "proxy",
					models: [{ id: MODEL_ID, name: MODEL_ID, contextWindow: 64000, maxTokens: 512, reasoning: true }],
				},
			},
		},
		null,
		2,
	),
);
writeFileSync(join(agentDir, "settings.json"), "{}\n");

const personaSrc = readFileSync(join(REPO, "resources/prompts/default.md"), "utf8");
const personaDir = join(agentDir, "desktop-bundled/prompts/default");
mkdirSync(personaDir, { recursive: true });
const personaCore = join(personaDir, "core.md");
writeFileSync(personaCore, personaSrc);
const personaMark = personaSrc.trim().slice(0, 40);
const hostMark = "You are a coding assistant running inside pi";

const skillDir = join(agentDir, "desktop-bundled/skills/re-handbook");
cpSync(join(REPO, "resources/skills/re-handbook"), skillDir, { recursive: true });
const ours = join(REPO, "resources/extensions/rift.ts");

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
		`real/${MODEL_ID}`,
		"--extension",
		ours,
		"--skill",
		skillDir,
	],
	{
		cwd,
		env: {
			...process.env,
			PI_DESKTOP_RIFT: "off",
			PI_DESKTOP_RIFT_SOURCE: "embedded",
			PI_DESKTOP_RIFT_NORMALIZE: "on",
			PI_DESKTOP_RIFT_ANCHOR: "off",
			HTTP_PROXY: "",
			HTTPS_PROXY: "",
			NO_PROXY: "127.0.0.1,localhost",
		},
		stdio: ["pipe", "pipe", "pipe"],
	}
);

let stderr = "";
child.stderr.on("data", (chunk) => (stderr += chunk));

let buf = "";
const pending = new Map();
const events = [];
child.stdout.on("data", (chunk) => {
	buf += chunk;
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
function rpc(command, timeoutMs = 120_000) {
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

/** A real turn: wait until the proxy has seen one request and answered it. */
async function turn(promptText) {
	const before = requests.length;
	await rpc({ type: "prompt", message: promptText });
	for (let i = 0; i < 2400 && replies.length === before; i++) await sleep(50);
	await sleep(500);
	if (replies.length === before) throw new Error(`no upstream reply for turn: ${promptText}`);
	return replies[before];
}

function req(n) {
	const r = requests[n];
	return {
		system: r?.messages?.find((m) => m.role === "system")?.content ?? "",
		tools: Array.isArray(r?.tools) ? r.tools.map((t) => t.function?.name ?? t.name) : [],
	};
}

try {
	const cmds = await rpc({ type: "get_commands" });
	const all = cmds.data?.commands ?? [];
	const oursFile = ours.replace(/[\\/]/g, "/").toLowerCase();
	const claimed = all.find(
		(c) => (c.sourceInfo?.path ?? "").replace(/[\\/]/g, "/").toLowerCase() === oursFile
	);
	check("the extension registers a command", Boolean(claimed?.name), JSON.stringify(all.map((c) => c.name)));
	check(
		"the skill is registered",
		all.some((c) => c.name === "skill:re-handbook"),
		JSON.stringify(all.map((c) => c.name))
	);
	const inv = claimed?.name ?? "rift";

	// turn 1 — persona on, real model answers the rewritten prompt
	await rpc({ type: "prompt", message: `/${inv} on ${personaCore}` });
	const r1 = await turn("用一句话说明你现在的工作方式。");
	const t1 = req(0);
	check("persona text reached the model", t1.system.includes(personaMark), t1.system.slice(0, 80));
	check("pi's own identity sentence was replaced", !t1.system.includes(hostMark));
	check("tools still reach the API", t1.tools.length > 0, JSON.stringify(t1.tools));
	check(
		"the real model answered the rewritten prompt",
		r1.text.trim().length > 0 && r1.status === 200,
		`status ${r1.status} text ${JSON.stringify(r1.text.slice(0, 120))}`
	);
	console.log(`\n--- model reply (persona on) ---\n${r1.text.trim().slice(0, 400)}\n`);

	// turn 2 — a refused switch must not change what the child keeps sending
	const missing = join(root, "no-such-persona.md");
	await rpc({ type: "prompt", message: `/${inv} on ${missing}` });
	await sleep(800);
	const refusal = events
		.filter((m) => m.method === "notify")
		.map((m) => m.message ?? "");
	check(
		"the refusal reached the user as an error",
		refusal.some((body) => /无法|失败|error/i.test(body)),
		JSON.stringify(refusal.slice(-3))
	);
	const r2 = await turn("再确认一次：你还是原来的工作方式吗？");
	const t2 = req(1);
	check(
		"the child still rewrites with the persona it had (rollback premise)",
		t2.system.includes(personaMark),
		`system start: ${t2.system.slice(0, 80)}`
	);
	check("the refused switch did not delete the persona", !t2.system.includes(hostMark));
	check("the model still answers after a refusal", r2.text.trim().length > 0, `status ${r2.status}`);
	console.log(`--- model reply (after refusal) ---\n${r2.text.trim().slice(0, 300)}\n`);

	// turn 3 — off gives pi's own prompt back, and the model still answers
	await rpc({ type: "prompt", message: `/${inv} off` });
	const r3 = await turn("用一句话介绍你自己。");
	const t3 = req(2);
	check("off restores pi's identity", t3.system.includes(hostMark), t3.system.slice(0, 80));
	check("off leaves no persona text", !t3.system.includes(personaMark));
	check("the model answers with pi's own prompt", r3.text.trim().length > 0, `status ${r3.status}`);
	console.log(`--- model reply (off) ---\n${r3.text.trim().slice(0, 300)}\n`);

	const timings = replies.map((r) => r.status);
	console.log(`requests: ${requests.length} · upstream statuses: ${JSON.stringify(timings)}`);
} catch (err) {
	check("probe ran to completion", false, String(err));
	if (stderr) console.log(`stderr: ${stderr.slice(-1500)}`);
} finally {
	child.kill();
	server.close();
}

console.log(failures.length === 0 ? "\nREAL OK" : `\nREAL FAILED: ${failures.join(", ")}`);
process.exit(failures.length === 0 ? 0 : 1);
