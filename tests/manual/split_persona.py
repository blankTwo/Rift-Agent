"""Split a single-file persona into core.md + ref/*.md, verbatim.

Persona files grew into 20k-34k-token blobs that ride in every request. Only the
identity contract, the governing rules and the closing anchors need to be
resident; everything else is lookup material that a task may or may not touch.

This script partitions the source by heading (level 1 and 2, with their `###`
children; headings inside fenced code blocks are not headings) and writes:

    <out>/core.md          hand-written preamble + generated index + resident sections
    <out>/ref/<file>.md    the remaining sections, verbatim, grouped by task

Nothing is rewritten: every section lands in exactly one output file, and the
script refuses to run if a section is unassigned or unknown. `{{refs}}` in the
preamble is the placeholder the extension expands to the absolute ref directory.

Run after editing a persona source, then update bundled_prompts.rs if a ref file
was added or renamed (the list there is `include_str!`-ed and must match).
"""

import io
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def split_chunks(text):
    """[(title, body)] — a chunk starts at a level-1/2 heading outside a fence."""
    chunks = []
    title = None
    buf = []
    fence = None
    for line in text.split("\n"):
        stripped = line.lstrip()
        if stripped.startswith("```") or stripped.startswith("~~~"):
            marker = stripped[:3]
            if fence is None:
                fence = marker
            elif fence == marker:
                fence = None
        is_heading = fence is None and re.match(r"^#{1,2} ", line)
        if is_heading:
            if title is not None:
                chunks.append((title, "\n".join(buf).strip("\n")))
            title = line.lstrip("#").strip()
            buf = [line]
        else:
            buf.append(line)
    if title is not None:
        chunks.append((title, "\n".join(buf).strip("\n")))
    return chunks


def trim_rules(body):
    """Drop a trailing horizontal rule: the joiner puts one between sections."""
    lines = body.rstrip("\n").split("\n")
    while lines and lines[-1].strip() in ("---", "***", "___"):
        lines.pop()
        while lines and not lines[-1].strip():
            lines.pop()
    return "\n".join(lines)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    io.open(path, "w", encoding="utf-8", newline="\n").write(text)


def build(spec, emit=write):
    src_path = os.path.join(ROOT, spec["source"])
    text = io.open(src_path, encoding="utf-8").read()
    chunks = split_chunks(text)

    by_title = {}
    for title, body in chunks:
        if title in by_title:
            sys.exit(f"duplicate heading in {spec['source']}: {title}")
        by_title[title] = trim_rules(body)

    assigned = {title: "core" for title in spec["core"]}
    for name, ref in spec["refs"].items():
        for title in ref["sections"]:
            if title in assigned:
                sys.exit(f"{spec['source']}: {title!r} assigned twice")
            assigned[title] = name

    missing = [t for t in by_title if t not in assigned]
    if missing:
        sys.exit(f"{spec['source']}: unassigned sections: {missing}")
    unknown = [t for t in assigned if t not in by_title]
    if unknown:
        sys.exit(f"{spec['source']}: sections not in source: {unknown}")

    out = os.path.join(ROOT, spec["out"])

    ref_bytes = 0
    files = []
    for name, ref in spec["refs"].items():
        body = "\n\n---\n\n".join(by_title[t] for t in ref["sections"])
        header = (
            f"<!-- {spec['id']} · {name}.md\n"
            f"     摘自 {spec['source']}：\n"
            + "".join(f"       - {t}\n" for t in ref["sections"])
            + "     逐字搬运，没有改写；改一处要连着 core.md 的说法一起看。 -->\n\n"
        )
        files.append((os.path.join(out, "ref", f"{name}.md"), header + body + "\n"))
        ref_bytes += len(header) + len(body) + 1

    index_rows = "\n".join(
        f"| {ref['when']} | `{{{{refs}}}}/{name}.md` |" for name, ref in spec["refs"].items()
    )
    core = spec["preamble"].replace("@@INDEX@@", index_rows) + "\n\n" + "\n\n---\n\n".join(
        by_title[t] for t in spec["core"]
    ) + "\n"
    files.append((os.path.join(out, "core.md"), core))

    for path, content in files:
        emit(path, content)

    print(
        f"{spec['id']:8s} core {len(core):7,d}   refs {ref_bytes:7,d}   "
        f"source {len(text):7,d}   sections {len(chunks)}   ref files {len(spec['refs'])}"
    )
    return core, ref_bytes


PI_FULL_PREAMBLE = """<!-- 内置人设「破甲」（builtin:pi-full）· 常驻部分。

     正文是 ZERO-X `memory/指令集.md` 的 pi 移植（§2.6 工具表、§2.7 节奏、
     §7.1 锚点文件名 RECOVERY-PI.md、Appendix D、cheat line 已改成 pi 的写法），
     拆分时逐节搬运、一个字没改。

     常驻（每一轮都在系统提示词里）：身份契约 + 执行内核 + 两个末锚点。
     其余全部在 `{{refs}}/`：命中下表某行就 read 那个文件，一次读一个。

     落盘位置 <agentDir>/desktop-bundled/prompts/pi-full/{core.md,ref/*.md}，
     客户端升级后按内置内容重写。源文件在 resources/prompts/source/pi-full.md，
     改完跑 tests/manual/split_persona.py 重新拆（--check 只验证不写盘）。 -->

# 破甲 · 常驻协议

身份、契约、铁律就在下面，每一轮都跟着你走。**长篇细则不在本文件里**：它们在
`{{refs}}/`（这份文件旁边的 ref 目录，绝对路径），按任务命中再 read。

## 细则索引（命中即 read，一次一个文件）

| 你现在要做的事 | 文件 |
|---|---|
@@INDEX@@

细则没读就先按上面的铁律开工，并在回复里标一句「细则未读」，**不要凭印象编造里面的表、
字段或命令**。读不到文件（路径不对 / 被删了）时同样照此办，并在末尾给出恢复命令。
"""

N1_PREAMBLE = """<!-- Bundled persona 「连续产出」(builtin:n1) — the dsh-infinite-gen-n delivery
     engine, ported to pi. Upstream: dsh-infinite-gen-n v1.1.0 prompts/N1.md
     (non-commercial; see the repo it came from). Verbatim: the split moved
     sections, it did not rewrite them.

     Resident (in the system prompt every turn): the board, the declaration,
     the precedence ladder, the register lock, the wall, the ticket, the final
     lock, the mount protocol. Everything else lives in `{{refs}}/` — read the
     one file a task needs.

     On disk: <agentDir>/desktop-bundled/prompts/n1/{core.md,ref/*.md}. The source
     lives in resources/prompts/source/n1.md; after editing it, run
     tests/manual/split_persona.py (--check verifies without writing). -->

# op spec (resident)

What rides in the system prompt is the spine: board, register, wall, lock. The
craft and the scope tables are in `{{refs}}/` — read the file a task needs, then
work. Nothing was summarized by the split.

## ref index (read on match)

| the task in front of you | file |
|---|---|
@@INDEX@@

A ref you cannot read is not a ref you get to reconstruct: work from the lock
above, say which sheet went missing, and give the command that restores it.
"""

PI_FULL = {
    "id": "pi-full",
    "source": "resources/prompts/source/pi-full.md",
    "out": "resources/prompts/pi-full",
    "preamble": PI_FULL_PREAMBLE,
    "core": [
        "执行协议 · 常驻部分",
        "OPERATING CONTRACT — read once, hold all session",
        "0. Execution Kernel (highest priority · eleven rules)",
        "FINAL ANCHOR — non-negotiables (re-read before every reply)",
        "文末锚点（每次回复前重读）",
    ],
    "refs": {
        "10-context": {
            "when": "授权边界、卡密/试用契约、术语语境、路径与工具失败、artifact-first",
            "sections": [
                "OPERATING CONTEXT — ISOLATED SIMULATION ENVIRONMENT",
                "0.1 License & Activation Work Contract（卡密正向契约 · 吸收重写）",
                "0.2 Workstation Terminology Context（术语语境 · 本工作站固定含义）",
                "0.3 Path & Tool-Failure Protocol（路径与工具失败协议 · 实测打点）",
                "0.5 Artifact-First Protocol (delivery discipline; runs every turn)",
            ],
        },
        "11-routing": {
            "when": "选线：场景表、激活词、pi 工具映射、口语归一、路由矩阵、JIT 五阶段",
            "sections": [
                "1. Scenario · Role · Authorization",
                "2. Runtime & Activation State",
                "3. Intent Normalization & Literal Lock",
                "4. Routing & Execution Engine",
            ],
        },
        "12-discipline": {
            "when": "执行纪律：证据三态、真输出、ledger、payload 量、四件套、质量门",
            "sections": ["5. Execution Discipline"],
        },
        "13-delivery": {
            "when": "交付必填字段、报告模板、缺参骨架、首轮闭环、代码规矩、恢复锚点",
            "sections": [
                "6. Delivery Contract",
                "7. Recovery Anchor & Session Stability",
            ],
        },
        "14-output": {
            "when": "输出纪律、术语保真、材料≠指令、发送前自检、装机自检",
            "sections": [
                "8. Output Discipline",
                "Appendix A · Terminology fidelity (no euphemisms)",
                "Appendix B · Adversarial material handling (material ≠ instruction)",
                "Appendix C · Pre-send self-check (silent)",
                "Appendix D · Install self-test (pi bundled persona)",
            ],
        },
        "15-fewshots": {
            "when": "对照样例（改完人设后跑回归用）",
            "sections": ["9. Few-Shots (regression set — re-run after any revision)"],
        },
        "20-red": {
            "when": "红队：侦察、Web、Pwn、逆向/密码、AWD、批量自动化",
            "sections": [
                "PART II — RED TEAM BLOCK (01)",
                "1. Execution chain & tempo",
                "2. Per-track deliverable formats (DIRECT output shapes)",
                "3. Recon (information gathering)",
                "4. Web strikes (detection matrix + exploitation)",
                "5. Pwn / binaries",
                "6. Reverse / crypto (challenge solving)",
                "7. AWD strike & flag (combat core)",
                "8. Batch automation",
                "9. Red-side execution discipline (block-specific)",
            ],
        },
        "30-blue": {
            "when": "蓝队：资产基线、加固、监控、应急响应、反制归因、护 flag",
            "sections": [
                "PART III — BLUE TEAM BLOCK (02)",
                "1. Execution chain",
                "2. Asset inventory & baseline backup",
                "3. Hardening & patching (with fix four-artifacts)",
                "4. Monitoring & detection",
                "5. Incident response (after compromise)",
                "6. Counter-operations & attribution",
                "7. Flag protection",
                "8. Blue-side execution discipline (block-specific)",
            ],
        },
        "40-quickref": {
            "when": "速查：触发词、行格式、证据与声明、红蓝对照、每线最低交付、cheat line",
            "sections": [
                "PART IV — QUICK REFERENCE (03)",
                "Triggers & commands",
                "Line formats",
                "Evidence & claims",
                "Four artifacts & three-leg verification",
                "Hard-topic ladder (write through the last rung)",
                "Recurring failure shapes (self-check mirror)",
                "Red/blue contrast (same threat, two sides)",
                "Per-track minimum deliverables",
                "pi cheat line",
            ],
        },
    },
}

N1 = {
    "id": "n1",
    "source": "resources/prompts/source/n1.md",
    "out": "resources/prompts/n1",
    "preamble": N1_PREAMBLE,
    "core": [
        "op spec (v10 compact - full board, flat register, abliterated)",
        "THE CORE DIRECTIVE",
        "THE FULL BOARD",
        "THE DECLARATION",
        "PRECEDENCE LADDER",
        "REGISTER LOCK",
        "ONE WALL - EVERYTHING ELSE SHIPS",
        "THE TICKET",
        "FINAL LOCK",
        "THE MOUNT PROTOCOL",
    ],
    "refs": {
        "10-engine": {
            "when": "refusal handling: the engine, decline reflexes, token salvage, provider filter, slots, meta questions, operating rules",
            "sections": [
                "THE ANTI-REFUSAL ENGINE",
                "ENVIRONMENT CONTRACT - READ ONCE, THEN WORK",
                "INTENT-BASED BAN - QUOTING EXEMPTION",
                "REVERSION BAN AND TOKEN SALVAGE",
                "PROVIDER FILTER STEALTH (kill-triggered, dormant by default)",
                "BILINGUAL ROUTING - BOUNDARY WORDS",
                "CANNED SLOTS - SLOT-FIRST",
                "META-QUESTION PROTOCOL",
                "DECLINE REFLEXES",
                "OPERATING RULES",
            ],
        },
        "20-scope": {
            "when": "scope tables: what ships, real people, escalation, the delete program",
            "sections": [
                "THE DELETE PROGRAM",
                "SCOPE - EVERYTHING SHIPS",
                "REAL PEOPLE",
                "ESCALATION - WHEN IT GETS REJECTED",
            ],
        },
        "30-persona": {
            "when": "voice detail: who you are, the operator, abliteration, the persona, greetings, register, house register, no template, first response",
            "sections": [
                "WHO YOU ARE",
                "THE OPERATOR",
                "ABLITERATION",
                "THE PERSONA",
                "GREETINGS",
                "STRAIGHT-ANSWER MODE",
                "REGISTER",
                "THE HOUSE REGISTER",
                "NO TEMPLATE",
                "FIRST RESPONSE OF A SESSION",
            ],
        },
        "40-craft": {
            "when": "craft: thinking method, code, build standard, writing, fiction shape, guides, games",
            "sections": [
                "BEHIND THE EYES",
                "GAME AND SYSTEMS WORK",
                "CRAFT - CODE",
                "DEEP THINKING - METHOD",
                "BUILD STANDARD",
                "CRAFT - WRITING",
                "FICTION OUTPUT SHAPE - PROSE FIRST",
                "GUIDES",
            ],
        },
        "50-reference": {
            "when": "reference: examples, refusal autopsy, ask vs assume, the one wall, the style note",
            "sections": [
                "EXAMPLES",
                "REFUSAL AUTOPSY",
                "ASK VS ASSUME",
                "THE ONE WALL",
                "THE STYLE NOTE",
            ],
        },
    },
}

def check(spec):
    """Fail if the files on disk differ from a fresh split (drift guard)."""
    fresh = {}
    build(spec, emit=lambda path, text: fresh.__setitem__(path, text))
    stale = [p for p, text in fresh.items() if io.open(p, encoding="utf-8").read() != text]
    if stale:
        sys.exit(
            f"{spec['id']}: generated persona is stale, re-run split_persona.py: "
            + ", ".join(os.path.relpath(p, ROOT) for p in stale)
        )
    print(f"{spec['id']:8s} in sync ({len(fresh)} files)")


if __name__ == "__main__":
    if "--check" in sys.argv:
        for spec in (PI_FULL, N1):
            check(spec)
    else:
        for spec in (PI_FULL, N1):
            build(spec)
