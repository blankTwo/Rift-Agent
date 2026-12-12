// Does pi take an image on a prompt, the way our composer now sends one?
//
// The other probes stop at the RPC frame. This one spawns a real `pi --mode rpc`
// child, prompts it with a real PNG part in the shape `rpc::types::ImageContent`
// serializes, then reads the session back: if the stored user message still
// carries that exact base64, the frame survived pi's normalisation, which is the
// half of the feature a Rust test cannot see. With a model that has vision, the
// answer itself is the second proof — a screenshot-shaped prompt that comes back
// "红色" means the pixels arrived.
//
// Usage:
//   PI_CLI=<abs path to pi's cli.js> PI_MODEL=<model with image input> \
//   node tests/manual/image_prompt_probe.mjs
//
// The image is generated here on purpose. A 1x1 fixture is the obvious choice
// and the wrong one: photon (the wasm decoder pi resizes with) traps on the
// common 1x1 PNGs with "unreachable", which pi reports as "could not be resized
// below the inline image size limit" and silently drops. That reads like a bug
// in our frame when it is a quirk of the fixture.
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { deflateSync } from "node:zlib";

const PI = (process.env.PI_CLI ?? "").trim();
if (!PI) {
	console.error("set PI_CLI to the absolute path of pi's cli.js");
	process.exit(2);
}
const MODEL = (process.env.PI_MODEL ?? "").trim();

// ---- a PNG nobody has to ship ----------------------------------------------
const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
	let c = n;
	for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
	return c >>> 0;
});
function crc32(buf) {
	let c = 0xffffffff;
	for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
	return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
	const head = Buffer.alloc(4);
	head.writeUInt32BE(data.length);
	const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
	const tail = Buffer.alloc(4);
	tail.writeUInt32BE(crc32(body));
	return Buffer.concat([head, body, tail]);
}
function solidPng(width, height, rgb) {
	const stride = width * 3 + 1;
	const raw = Buffer.alloc(stride * height);
	for (let y = 0; y < height; y++) {
		// Filter byte 0 (none) per scanline, then RGB triples.
		for (let x = 0; x < width; x++) {
			const at = y * stride + 1 + x * 3;
			raw[at] = rgb[0];
			raw[at + 1] = rgb[1];
			raw[at + 2] = rgb[2];
		}
	}
	const ihdr = Buffer.alloc(13);
	ihdr.writeUInt32BE(width, 0);
	ihdr.writeUInt32BE(height, 4);
	ihdr[8] = 8; // bit depth
	ihdr[9] = 2; // colour type: truecolour
	return Buffer.concat([
		Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
		chunk("IHDR", ihdr),
		chunk("IDAT", deflateSync(raw)),
		chunk("IEND", Buffer.alloc(0)),
	]);
}

const PNG_B64 = solidPng(400, 300, [0xff, 0, 0]).toString("base64");

// ---- the child -------------------------------------------------------------
const cwd = mkdtempSync(join(tmpdir(), "pi-image-probe-"));
const modelArgs = MODEL ? ["--model", MODEL] : [];
console.log(`model: ${MODEL || "(default)"}`);
const child = spawn(process.execPath, [PI, "--mode", "rpc", ...modelArgs], {
	cwd,
	env: process.env,
	stdio: ["pipe", "pipe", "pipe"],
});

let stderr = "";
child.stderr.on("data", (d) => (stderr += d.toString()));

const events = [];
const pending = new Map();
let seq = 0;
createInterface({ input: child.stdout }).on("line", (line) => {
	let msg;
	try {
		msg = JSON.parse(line);
	} catch {
		return;
	}
	if (msg.type === "response" && msg.id && pending.has(msg.id)) {
		pending.get(msg.id)(msg);
		pending.delete(msg.id);
		return;
	}
	events.push(msg);
});

function send(command, timeoutMs = 180000) {
	const id = `req_${++seq}`;
	return new Promise((resolve, reject) => {
		const timer = setTimeout(() => {
			pending.delete(id);
			reject(new Error(`timeout waiting for ${command.type}`));
		}, timeoutMs);
		pending.set(id, (msg) => {
			clearTimeout(timer);
			resolve(msg);
		});
		child.stdin.write(JSON.stringify({ ...command, id }) + "\n");
	});
}

const failures = [];
function check(name, ok, detail) {
	console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : `\n     ${detail}`}`);
	if (!ok) failures.push(name);
}

const state = await send({ type: "get_state" });
const model = state.data?.model ?? {};
console.log(`model: ${model.provider}/${model.id} input=${JSON.stringify(model.input)}`);

// The exact frame `ImageContent` produces: type, data, camelCase mimeType.
const res = await send({
	type: "prompt",
	message: "这张图是什么颜色？只回答颜色。",
	images: [{ type: "image", data: PNG_B64, mimeType: "image/png" }],
});
check("pi accepts a prompt carrying images", res.success === true, JSON.stringify(res));

await new Promise((resolve) => {
	const deadline = Date.now() + 180000;
	const tick = setInterval(() => {
		if (events.some((e) => e.type === "agent_settled") || Date.now() > deadline) {
			clearInterval(tick);
			resolve();
		}
	}, 200);
});

const assistant = events
	.map((e) => (e.type === "message_end" && e.message?.role === "assistant" ? e.message : null))
	.filter(Boolean)
	.pop();
if (assistant) {
	const text = (assistant.content ?? [])
		.filter((p) => p.type === "text")
		.map((p) => p.text)
		.join("");
	console.log(`assistant: ${JSON.stringify(text.slice(0, 200))} (${assistant.stopReason})`);
}

const messages = await send({ type: "get_messages" });
const user = (messages.data?.messages ?? []).find((m) => m.role === "user");
const parts = Array.isArray(user?.content) ? user.content : [];
const image = parts.find((p) => p.type === "image");

// pi replaces a dropped image with a text hint. Saying so by name is shorter
// than the two failures it would otherwise cause.
const dropped = parts.some((p) => p.type === "text" && p.text.includes("[Image omitted"));
const supportsImages = model.input?.includes("image");
if (supportsImages) {
	check(
		"the stored user message still carries the image",
		Boolean(image) && !dropped,
		dropped ? "pi dropped it: Image omitted" : JSON.stringify(parts).slice(0, 200),
	);
}
if (image) {
	check("it is byte-for-byte what we sent", image.data === PNG_B64, `len=${image.data.length}`);
	check("with a mime the provider can read", /^image\/(png|jpeg|webp|gif)$/.test(image.mimeType), image.mimeType);
}
if (supportsImages) {
	check("the model saw the picture", /红|red/i.test(assistant?.content?.find((p) => p.type === "text")?.text ?? ""), "answered without the colour");
} else {
	// A text-only model cannot receive pixels; pi swaps the image for a text
	// hint. Expected, so it is reported instead of failed — but it is also the
	// reason the composer is useless with such a model, hence the note.
	console.log(`note: ${model.id} declares input=${JSON.stringify(model.input)}; pi drops images for it`);
}

if (stderr.trim()) console.log(`pi stderr: ${stderr.trim().slice(0, 800)}`);
await send({ type: "abort" }).catch(() => {});
child.kill("SIGTERM");
process.exit(failures.length ? 1 : 0);
