// What does pi actually send? Renders the real system prompt with pi's own
// builder (no fake), writes it next to this script for inspection.
import { writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const PI_DIST =
	"D:/Pi Agent/resources/server/node_modules/@earendil-works/pi-coding-agent/dist/core/system-prompt.js";
const { normalizeBuildSystemPromptOptions, buildSystemPrompt } = await import(pathToFileURL(PI_DIST).href);

const options = {
	cwd: "D:/work/target",
	selectedTools: ["bash", "read", "write", "edit", "grep", "find", "ls", "codemode"],
	toolSnippets: {
		bash: "Execute bash commands (ls, grep, find, etc.)",
		read: "Read file contents",
		write: "Create or overwrite files",
		edit: "Make precise file edits with exact text replacement, including multiple disjoint edits in one call",
		grep: "Search file contents for patterns (respects .gitignore)",
		find: "Find files by glob pattern",
		ls: "List directory contents",
		codemode: "Run JavaScript that calls other tools",
	},
	toolGuidelines: {},
	promptGuidelines: [],
	contextFiles: [{ path: "D:/work/target/AGENTS.md", content: "Always run cargo test before claiming done." }],
	skills: [],
};

const host = buildSystemPrompt(normalizeBuildSystemPromptOptions(options));
writeFileSync(new URL("./_host_prompt.txt", import.meta.url), host, "utf8");
console.log("host prompt chars:", host.length, "-> tests/manual/_host_prompt.txt");
