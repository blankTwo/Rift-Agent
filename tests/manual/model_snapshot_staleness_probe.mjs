// Does a running `pi --mode rpc` child ever notice a `models.json` edit?
//
// It does not, and that is the whole reason the model picker could offer a model
// that pi then refuses: the picker reads the file, pi answers `set_model` from
// the model list it built at startup. `/reload` (the only RPC-visible command
// that sounds like it would help) does not refresh it either -- this probe shows
// both, using a throwaway agent dir so it cannot touch the real one.
//
// Usage: node tests/manual/model_snapshot_staleness_probe.mjs
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../..");

const PI_CLI =
	(process.env.PI_CLI ?? "").trim() ||
	join(
		REPO,
		"target/packaging/pi191/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js",
	);
if (!existsSync(PI_CLI)) {
	console.error(`no pi at ${PI_CLI}; set PI_CLI`);
	process.exit(2);
}

const root = mkdtempSync(join(tmpdir(), "pi stale models "));
const agentDir = join(root, "agent");
const cwd = join(root, "work");
for (const dir of [agentDir, cwd]) mkdirSync(dir, { recursive: true });

const provider = (models) => ({
	api: "openai-completions",
	baseUrl: "http://127.0.0.1:9/v1",
	apiKey: "probe",
	models: models.map((id) => ({ id, name: id })),
});
const writeModels = (providers) =>
	writeFileSync(join(agentDir, "models.json"), JSON.stringify({ providers }, null, 2));

// Start with one model, so the second one can only come from a later edit.
writeModels({ probeA: provider(["model-one"]) });
writeFileSync(join(agentDir, "settings.json"), "{}\n");

const child = spawn(process.execPath, [PI_CLI, "--mode", "rpc"], {
	cwd,
	stdio: ["pipe", "pipe", "pipe"],
	env: { ...process.env, PI_CODING_AGENT_DIR: agentDir, PI_PURGE: "off", PI_PURGE_SOURCE: "" },
});
child.stderr.on("data", (chunk) => process.stdout.write(`[stderr] ${chunk}`));

const pending = new Map();
let seq = 0;
let buffered = "";
child.stdout.setEncoding("utf8");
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
		if (!waiter) continue;
		pending.delete(msg.id);
		waiter(msg);
	}
});

function rpc(command, timeoutMs = 25000) {
	const id = `s${++seq}`;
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

const ids = async () => {
	const res = await rpc({ type: "get_available_models" });
	return (res?.data?.models ?? []).map((m) => `${m.provider}/${m.id}`);
};
const show = (label, list) => process.stdout.write(`${label}: [${list.join(", ")}]\n`);
const failures = [];
const check = (label, listed) => {
	if (!listed) failures.push(label);
};

try {
	// The child loads the file at spawn; the first wait is for that.
	await new Promise((r) => setTimeout(r, 1500));
	const startup = await ids();
	show("startup", startup);
	check("probeA/model-one is known at startup", startup.includes("probeA/model-one"));

	// The same edit the settings page makes while a session is open.
	writeModels({ probeA: provider(["model-one"]), probeB: provider(["model-two"]) });
	const afterEdit = await ids();
	show("after editing models.json", afterEdit);
	check("the edit does NOT reach a running child", !afterEdit.includes("probeB/model-two"));

	const reload = await rpc({ type: "prompt", message: "/reload" });
	process.stdout.write(`/reload -> ${JSON.stringify(reload).slice(0, 200)}\n`);
	await new Promise((r) => setTimeout(r, 1500));
	const afterReload = await ids();
	show("after /reload", afterReload);
	check("/reload does NOT refresh the model list", !afterReload.includes("probeB/model-two"));

	// What the app's toast now quotes instead of "pi 没有回应".
	const set = await rpc({ type: "set_model", provider: "probeB", modelId: "model-two" });
	const message = set?.error ?? "(no error text)";
	process.stdout.write(`set_model probeB/model-two -> ${JSON.stringify(set).slice(0, 300)}\n`);
	check(
		"a stale model is refused with pi's own words",
		set?.success === false && message.startsWith("Model not found"),
	);
} finally {
	child.stdin.end();
	await new Promise((r) => setTimeout(r, 500));
	child.kill();
}

for (const label of failures) process.stdout.write(`FAIL ${label}\n`);
process.stdout.write(`\n${failures.length === 0 ? "STALE SNAPSHOT CONFIRMED" : "UNEXPECTED"}\n`);
process.exit(failures.length === 0 ? 0 : 1);
