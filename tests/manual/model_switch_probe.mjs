// Why does switching to a model the picker offers fail?
//
// The picker is built from `models.json`, but pi answers `set_model` from its
// own availability snapshot. When those two disagree pi replies
// `Model not found: provider/id`, and the client used to flatten every failure
// into "pi 没有回应".
//
// This probe asks a real `pi --mode rpc` child for its snapshot and then tries
// the switch on every model the config offers, printing what pi actually said.
//
// Usage: node tests/manual/model_switch_probe.mjs [--agent-dir D:/path]
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../..");

function resolvePi() {
	const script = (path) => ({ command: process.execPath, args: [path], from: path });
	const env = (process.env.PI_CLI ?? "").trim();
	if (env && existsSync(env)) return script(env);
	const vendored = join(REPO, "target/packaging/pi191/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js");
	if (existsSync(vendored)) return script(vendored);
	return {
		command: process.platform === "win32" ? "pi.cmd" : "pi",
		args: [],
		from: "PATH",
	};
}

const PI = resolvePi();
const argv = process.argv.slice(2);
const agentDirArg = argv.includes("--agent-dir") ? argv[argv.indexOf("--agent-dir") + 1] : null;
const agentDir = agentDirArg ?? process.env.PI_CODING_AGENT_DIR ?? join(homedir(), ".pi/agent");
process.stdout.write(`pi: ${PI.from}\nagent dir: ${agentDir}\n\n`);

const child = spawn(PI.command, [...PI.args, "--mode", "rpc"], {
	cwd: REPO,
	stdio: ["pipe", "pipe", "pipe"],
	env: { ...process.env, PI_CODING_AGENT_DIR: agentDir, PI_PURGE: "off", PI_PURGE_SOURCE: "" },
});

const pending = new Map();
let seq = 0;
let stderr = "";
child.stderr.on("data", (chunk) => (stderr += chunk.toString()));
child.stdout.setEncoding("utf8");
let buffered = "";
child.stdout.on("data", (chunk) => {
	buffered += chunk;
	let nl;
	while ((nl = buffered.indexOf("\n")) >= 0) {
		const line = buffered.slice(0, nl).trim();
		buffered = buffered.slice(nl + 1);
		if (!line) continue;
		let msg;
		try {
			msg = JSON.parse(line);
		} catch {
			continue;
		}
		const waiter = msg.id ? pending.get(msg.id) : undefined;
		if (waiter) {
			pending.delete(msg.id);
			waiter(msg);
		}
	}
});

function rpc(command, timeoutMs = 30000) {
	const id = `p${++seq}`;
	return new Promise((resolvePromise) => {
		const timer = setTimeout(() => {
			pending.delete(id);
			resolvePromise({ timedOut: true });
		}, timeoutMs);
		pending.set(id, (msg) => {
			clearTimeout(timer);
			resolvePromise(msg);
		});
		child.stdin.write(`${JSON.stringify({ id, ...command })}\n`);
	});
}

const fail = [];
function check(name, ok, detail) {
	process.stdout.write(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : `\n     ${detail}`}\n`);
	if (!ok) fail.push(name);
}

try {
	// 1. what pi is willing to run
	const available = await rpc({ type: "get_available_models" });
	const snapshot = available?.data?.models ?? [];
	process.stdout.write(`\npi offers ${snapshot.length} models:\n`);
	for (const m of snapshot) process.stdout.write(`  ${m.provider}/${m.id}\n`);

	// 2. what the picker offers (models.json, same source as the UI)
	const modelsPath = join(agentDir, "models.json");
	const configured = [];
	if (existsSync(modelsPath)) {
		const cfg = JSON.parse(readFileSync(modelsPath, "utf8"));
		for (const [provider, entry] of Object.entries(cfg.providers ?? {})) {
			for (const model of entry.models ?? []) configured.push({ provider, id: model.id });
		}
	}
	process.stdout.write(`\nmodels.json offers ${configured.length} models:\n`);

	// 3. switch to each one, and say what pi answered
	const key = (m) => `${m.provider}/${m.id}`;
	const offered = new Set(snapshot.map(key));
	let switched = 0;
	for (const target of configured) {
		const res = await rpc({ type: "set_model", provider: target.provider, modelId: target.id });
		const label = key(target);
		if (res.timedOut) {
			process.stdout.write(`  ${label}: no reply at all (timeout)\n`);
			fail.push(label);
		} else if (res.success) {
			switched += 1;
			process.stdout.write(`  ${label}: ok\n`);
		} else {
			process.stdout.write(`  ${label}: ${res.error ?? "(no error text)"}\n`);
			if (!offered.has(label)) {
				process.stdout.write(`     ^ not in pi's snapshot, so the picker is offering what pi will refuse\n`);
			}
			fail.push(label);
		}
	}
	check("every model the picker offers can be switched to", fail.length === 0, fail.join(", "));
	check("pi answered the switch request (not a silent child)", switched > 0 || configured.length === 0);
} finally {
	child.stdin.end();
	setTimeout(() => child.kill(), 500).unref?.();
	await new Promise((r) => setTimeout(r, 300));
}

if (stderr.trim()) process.stdout.write(`\nchild stderr:\n${stderr.trim()}\n`);
process.stdout.write(`\n${fail.length === 0 ? "SWITCH OK" : `SWITCH FAILED (${fail.length})`}\n`);
process.exit(fail.length === 0 ? 0 : 1);
