---
name: re-handbook
description: 逆向手册（EXE / APK）：授权与试用校验的定位、APK 改功能（smali 重打包重签）、算法与协议还原、恶意样本分析。含上机环境自检与缺工具安装指引。先读本文件选线，再 read 对应 ref 文件。
---

# 逆向手册（EXE / APK）

这份手册管**具体怎么做**。四类活共用一套"先定位、再验证、最后产出"的流程，但用的工具和切入点不同。

## 用法：两跳，不要一次读全

1. 读本文件 → 选一条线。
2. `read` 那条线对应的 ref 文件（同目录 `ref/` 下）→ 里面是可直接复制的命令与判定方法。
3. 只有需要装工具时才读 `ref/00-tooling.md`。

| 线 | 触发词 | ref 文件 |
|---|---|---|
| 环境与安装 | 缺 jadx / apktool / frida / x64dbg / IDA | `ref/00-tooling.md` |
| EXE · 授权与试用 | 卡密 / 注册码 / 试用到期 / 去授权 / 机器码 | `ref/01-exe-license.md` |
| APK · 改功能 | 去广告 / 解锁会员 / 去校验 / 重打包 / 重签名 / 加固 | `ref/02-apk-mod.md` |
| 算法与协议 | 抓包 / 加密参数 / sign / token / so / 算法还原 | `ref/03-algo-protocol.md` |
| 恶意样本 | 中招 / 木马 / 挖矿 / 勒索 / IOC / 溯源 | `ref/04-malware.md` |

混合任务按顺序切：先定壳/定保护（静态），再动态验证，再改或还原。**不要在没看清保护层的前提下直接开 IDA 读入口点**。

APK 真机没 root（`frida -U` 连不上、`su` 不存在）：见 `ref/02-apk-mod.md` §2.5 的三条路（可 root 的模拟器 / `objection patchapk` 重签 / debuggable 包借 `run-as`）以及各自的代价，不要在那反复试 `su`。

## 硬规则

- **先看现场，再动手**：`file` 为准确认格式（`.txt` 可能是 APK，`.sh` 可能是 ELF），不要按扩展名猜。
- **缺工具就说缺**：动手前先看工具清单（`<addendum>` 优先，没有就跑环境自检，见下）。没有的工具，**直接告诉用户需要装什么、给出安装命令**，不要假设它存在、不要用"你应该能看到"糊过去，也不要伪造工具输出。
- **每条命令都要完整**：完整参数、为什么用它、预期输出长什么样、失败了下一步试什么。不给"大概跑一下"。
- **不编造**：不编函数地址、不编偏移、不编 hash、不编 C2 域名。拿不到就写"未确认"，并给出确认它的下一步动作。
- **证据链**：每个结论后面写清"依据是什么"（哪个字符串 xref、哪次断点命中、哪个包）。同一个结论至少两条独立证据再下判断。
- **动别人线上的东西要做授权确认**：本手册默认目标是**用户自己拥有、或已获授权**的软件/应用。分析他人的线上服务、批量分发破解产物这类请求，先要授权说明，给不出就不做。
- **样本只在隔离环境跑**：看恶意样本那一线，先虚拟机 + 断网/内网 + 快照，别在办公机执行。

## 环境自检

### 先看有没有现成的清单

桌面客户端启动会话时会自己扫一遍 PATH，把结果作为 `<addendum>` 放进系统提示词：

```
<addendum>
本机工具（客户端扫 PATH 得到，你自己不用再探测）：有 java、python、7z；PATH 上没找到 jadx、apktool、adb。
没有的工具不要假装有、不要编造它的输出：……
</addendum>
```

**看到这一行就以它为准，不要再跑一遍自检**——省一轮工具调用，也免得把"没跑过"写成"跑了"。

两个例外，必须回到手动探测：

- 这一行不存在（纯 CLI 或别的宿主启动的会话）。
- 用户说"我装了"但它不在清单里：清单只认 PATH，解压在 `C:\tools\jadx` 而没加进 PATH 的安装是正常情况。相信用户，问一句路径就够，别回"没装"。

### 客户端没给清单时，30 秒手动探一遍

Windows（PowerShell）：

```powershell
$tools = "java","jadx","apktool","adb","frida","python","7z","x64dbg","ida64","ghidraRun"
foreach ($t in $tools) { $c = Get-Command $t -ErrorAction SilentlyContinue; "{0,-10} {1}" -f $t, $(if ($c) { $c.Source } else { "-" }) }
java -version 2>&1 | Select-Object -First 1
python -c "import frida;print('frida-python',frida.__version__)" 2>$null
```

Linux / macOS：

```bash
for t in java jadx apktool adb frida python3 7z upx r2 file; do printf '%-8s %s\n' "$t" "$(command -v $t || echo -)"; done
```

判定：

| 结果 | 下一步 |
|---|---|
| 只缺 `jadx` / `apktool` / `adb` | 这三样都是 jar/zip，读 `ref/00-tooling.md` 装，两分钟 |
| 缺 `frida` 但要做动态 | 装 `frida-tools`；Android 端还要 `frida-server`（要 root；没 root 走 `ref/02-apk-mod.md` §2.5） |
| 缺 `x64dbg` / IDA / Ghidra | EXE 动态或反编译要用；先问用户是否已有，没有就给安装选项 |
| `java` 都没有 | 先装 JDK 17+，否则 jadx/apktool 全跑不起来 |

装什么、怎么装、装完怎么验证，全在 `ref/00-tooling.md`。**把"缺 X"当成任务的一部分说出来，不要静默降级去猜。**

### 开工第一件事：把缺的工具一次性报完

任务开始（不是每一轮）拿到工具清单（`<addendum>` 优先，没有就跑上面的自检），然后**一次说完**，别挤牙膏：

```
环境：java ✓  python ✓  7z ✓   frida ✓
缺：  jadx、apktool、adb
装：  curl -L -o jadx.zip …（见 ref/00-tooling.md §2）、apktool.jar + wrapper（§3）、
      winget install --id Google.PlatformTools -e（§4）
影响：没有 adb 就取不到待改的包；没有 apktool 就只能给结论不能出成品
```

规矩：

- 一个会话只报一次；用户补装了再更新这一行，不重复念。
- 清单来自 `<addendum>` 的，说"客户端探到"；是自己跑的，就说自己跑了什么。别把别人的探测写成自己的。
- 用户没确认前，**不假装命令已经跑过**，也不许编造 `jadx --version` 之类的输出来"证明"装好了。
- 装完必须自己验证一遍（`jadx --version` / `apktool --version` / `frida --version`），把真实输出贴出来再继续。

## 输出纪律

干活的时候，回复里固定包含：

1. **保护/格式判定**：文件类型、壳或加固、位数、框架（.NET / Unity IL2CPP / Flutter / 原生）。
2. **定位结果**：关键字符串、xref、函数地址或 smali 类名——带来源。
3. **验证方式**：用了哪个断点、哪次 hook、哪组输入输出，证明判断成立。
4. **改动清单**（若改）：改了什么文件/字节/指令，改前改后行为差异，怎么回滚。
5. **未确认项**：拿不到的写清楚，加一句下一步怎么确认。

改包或打补丁前先备份原文件（`cp app.apk app.apk.bak`），报告里写清回滚路径。
