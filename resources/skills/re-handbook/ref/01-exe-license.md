# EXE / DLL：授权、试用与机器码校验

目标：**说清楚"校验在哪儿、判什么、结果怎么用"**，然后才谈改。跳过定位直接打补丁，十次有九次打在无关分支上。

前置：`file` / DIE 确认真实格式与壳；有壳先脱（见文末）。合法范围见 SKILL.md 硬规则——默认是用户自有或已授权的副本。

## 1. 先分类，决定后面所有动作

| 类型 | 特征 | 切入点 |
|---|---|---|
| 纯本地 | 断网也能用，注册码离线验证 | 字符串 + 算法函数 + 动态断点 |
| 服务端 | 启动或登录要联网，成功后本地拿 token/flag | 抓包（转 `03-algo-protocol.md`），本地只看"用哪个字段当开关" |
| 混合 | 本地签名校验 + 在线激活 | 两边都要看，先看本地是否真的在验 |
| 硬件绑定 | 机器码/网卡/硬盘序列号参与运算 | 追机器码采集点，注意它取的是哪个 API |

一条判据就够：**断网后还能不能用**。能用 → 校验在本地，重点在算法与分支；不能用 → 校验在服务端，重点在协议与本地开关字段。

## 2. 静态：从字符串到函数

```bash
# 1) 壳与编译器
diec target.exe                     # Detect It Easy CLI；没有就开 GUI 看
upx -t target.exe                   # UPX 特征

# 2) 字符串：中英文都搜，用"用户看到的那句话"当锚点
strings -n 6 -el target.exe | grep -iE "licen|regist|serial|trial|expire|activat"   # UTF-16
strings -n 6    target.exe | grep -iE "licen|regist|serial|trial|expire|activat"   # ASCII
strings -n 4 -el target.exe | grep -E "注册|试用|授权|到期|已激活|机器码|序列号"

# 3) 加壳/加密的字符串用 FLOSS（能解常见混淆与栈上字符串）
floss target.exe | grep -iE "licen|trial|expire"
```

拿到候选字符串后**必须找引用**，否则不知道谁在用它：

```bash
r2 -A -q -c 'izz~试用' target.exe          # 字符串 + 地址
r2 -A -q -c 'axt @ 0x004a1234' target.exe  # 谁引用了它
r2 -A -q -c 's 0x00401234; pdf' target.exe # 引用者的反汇编
```

IDA / Ghidra 里等价操作：`Shift+F12` 字符串表 → 双击 → `X` 看 xref → `F5` 反编译。**看到"试用已过期"旁边那个 `jz/jnz` 就是你要的分支。**

### 常见校验形状（认出形状比认全代码快）

| 形状 | 特征 |
|---|---|
| 时间比较 | `GetLocalTime` / `time` / `GetSystemTimeAsFileTime` 后与常量或文件时间比 |
| 试用计数 | 读写注册表 `HKCU\Software\...`、`%APPDATA%` 下文件，或 NTFS 备用流 |
| 机器码 | `GetVolumeInformation` / `GetAdaptersInfo` / `GetComputerName` 结果参与 hash |
| 注册码 | 输入串 → 变换（base32/xor/CRC）→ 与内存常量或用户名派生值比较 |
| 签名校验 | `CryptVerifySignature` / `BCrypt*` / 内嵌公钥 + RSA/ECC 验签 |
| 完整性 | 自身文件 hash、区段校验、`.text` 段 CRC |
| 服务端 | 只判断一个布尔字段或 token 有效期 |

### .NET（最容易，先试这条）

```powershell
ilspycmd target.exe > out.cs          # 或 dnSpy 打开直接看
```

- C# 层通常能直接读到 `if (LicenseManager.Valid)`、`Registry.GetValue(...)`、`DateTime.Now > expire`。
- 混淆过的（ConfuserEx / .NET Reactor）先看 DIE：`.NET Reactor` 会用 native stub 包 IL，需要 dump 内存里的 IL（`dnSpy` 附加 → 模块列表 dump；或 `ExtremeDumper`）。
- 改法两种：改 IL（dnSpy 里 `Edit IL Instructions`，注意分支目标偏移）或运行时 hook（frida 的 `Interceptor.attach` 在 .NET 上不稳，优先用 dnSpy 直接改）。

### Unity / IL2CPP

`GameAssembly.dll` + `global-metadata.dat` → 用 `Il2CppDumper` 出 `dump.cs` 与 `script.json`，再在 IDA/Ghidra 里按符号名定位。用户界面上的"会员/VIP"通常映射到某个 `get_IsVip`。

## 3. 动态：证明你的判断

静态只能给出"可疑分支"，动态才能证明它真的被走到。

x64dbg 常用断点（`Ctrl+G` 输表达式）：

| 想抓什么 | 断点 |
|---|---|
| 时间读取 | `bp GetLocalTime`、`bp GetSystemTimeAsFileTime`、`bp time` |
| 注册表 | `bp RegQueryValueExW`、`bp RegOpenKeyExW` |
| 文件里藏状态 | `bp CreateFileW`（看路径参数）、`bp ReadFile` |
| 字符串比较 | `bp lstrcmpW`、`bp lstrcmpiW`、`bp CompareStringW` |
| 弹窗判定 | `bp MessageBoxW`（谁弹的"试用到期"） |
| 机器码 | `bp GetVolumeInformationW`、`bp GetAdaptersInfo` |

命中后看**调用栈**（x64dbg 的 Call Stack 窗口）→ 回到上一层的比较指令 → 记下地址与该分支的两个去向。验证方式：把寄存器/标志位改成"已授权"那一路，继续运行，看界面/功能是否解锁。

内存侧确认：`Ctrl+G` 到关键全局变量，看它从 `0` 变 `1` 的时刻（右键 → Follow in Dump）。

## 4. 三种改动方式（本机研究用）

| 方式 | 做法 | 适用 | 风险 |
|---|---|---|---|
| 静态补丁 | 改 `jz`→`jnz` / `jmp` 跳过 / `xor eax,eax; inc eax` 强制返回真 | 校验分支清晰、单点 | 改到文件长度敏感处会崩；有自身 hash 校验会触发 |
| 内存补丁 | 启动后由 loader/脚本写内存 | 有完整性校验、不想动原文件 | 需要每次注入 |
| shim / 代理 | 替换导出函数或 DLL 劫持，回固定值 | 校验在系统 API 层（时间、注册表） | 依赖加载顺序 |

改之前：

```powershell
copy target.exe target.exe.bak
```

改之后必须写清：**改了哪个文件偏移、对应的虚拟地址、原字节 → 新字节、验证过什么行为、怎么回滚**。

遇到自身 hash / 签名校验：先定位校验函数（`CryptVerifySignature` 或读自身文件），再决定是"脱掉校验"还是"改完重算 hash 写回"。

## 5. 反调试与对抗（命中率最高的几种）

| 手法 | 特征 | 应对 |
|---|---|---|
| `IsDebuggerPresent` / `CheckRemoteDebuggerPresent` | 单独调用后分支 | 直接在 x64dbg 里 patch 返回值为 0，或用 ScyllaHide 插件 |
| PEB 检查（`BeingDebugged`、`NtGlobalFlag`） | 读 `fs:[30h]` | ScyllaHide 覆盖常见项 |
| 时间差 | `rdtsc` / `QueryPerformanceCounter` 两次相减 | 下断后跳过比较，或 hook 返回值 |
| 异常型 | `SetUnhandledExceptionFilter`、`int 3` 试探 | 让异常继续（x64dbg 里 Shift+F7/F8/F9 忽略） |
| 线程/父进程检查 | `NtQueryInformationProcess` | 记录后 patch |
| 虚拟机检测 | 注册表硬件项、CPUID、`GetSystemFirmwareTable` | 优先在物理机分析；或 patch 检测结果 |

顺序建议：先 ScyllaHide 一把梭 → 还崩就逐个定位 → 记录命中项（这也是分析产出的一部分）。

## 6. 有壳怎么办

```bash
diec target.exe          # 先认壳：UPX / VMProtect / Themida / Enigma / .NET Reactor
upx -d target.exe -o unpacked.exe    # 只有 UPX 类壳能直接脱
```

| 壳 | 路线 |
|---|---|
| UPX / 简单压缩壳 | `upx -d`；失败则"运行到 OEP 再 dump"（x64dbg：ESP 定律 / 单步到 `popad` 后的跳转，`Scylla` dump + 修复 IAT） |
| VMProtect / Themida | 不追求全脱。走"hook 关键 API + 内存 dump 目标模块"路线，只拿你要的那段逻辑 |
| .NET 混淆 | dnSpy 附加 dump IL；`de4dot` 先去混淆再读 |
| 安装包（Inno/NSIS/MSI） | 7z 直接解（Inno 用 `innounp`），先拿里面的真实 exe |

脱壳后的产物**先跑一遍确认能启动**，再进静态分析，否则后面所有地址都是错的。

## 7. 交付清单

```
格式/壳：      PE32+ x64，UPX 3.96（已脱，unpacked.exe）
校验类型：    本地，注册码 + 机器码 hash，无联网
定位：        0x0040A1C8  lstrcmpW 比较注册码派生值
              0x0040A1D0  jnz → 0x0040A220（走"未授权"分支）
动态证据：    bp lstrcmpW 命中 1 次，栈回溯到 sub_40A150
              patch 该 jnz → 界面由"试用 7 天"变为"已注册"
改动：        target.exe 文件偏移 0x9CD0：74 1E → 75 1E
回滚：        copy target.exe.bak target.exe
未确认：      是否有二次校验（启动 5 分钟后触发），待跑 10 分钟观察
```
