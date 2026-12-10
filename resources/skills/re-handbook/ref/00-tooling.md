# 环境与安装（Windows 优先，附 Linux / macOS）

原则：**能在本机跑的就本机跑，跑不了的直说缺什么。** 不要把"没装工具"包装成"分析受限"。

## 1. Java：一切的前置

```powershell
winget install --id EclipseAdoptium.Temurin.17.JDK -e
java -version
```

Linux：`sudo apt install openjdk-17-jre-headless`。macOS：`brew install openjdk@17`。

没有 JDK，`jadx` 和 `apktool` 都是 dead weight——先解决这个。

## 2. jadx：APK 反编译（读 java 层）

单 zip 发布，解压即用：

```powershell
# 下载最新版（把版本号换成 release 页上的）
curl -L -o jadx.zip https://github.com/skylot/jadx/releases/download/v1.5.1/jadx-1.5.1.zip
7z x jadx.zip -ojadx
# 加进 PATH 或直接调用
.\jadx\bin\jadx.bat -d out target.apk
.\jadx\bin\jadx-gui.bat target.apk     # 图形界面，搜索最快
```

Linux/macOS：`brew install jadx` 或解压后 `./jadx/bin/jadx`。

验证：`jadx --version`。

## 3. apktool：拆包改 smali 再打包

```powershell
curl -L -o apktool.jar https://github.com/iBotPeaches/Apktool/releases/download/v2.11.1/apktool_2.11.1.jar
curl -L -o apktool.bat https://raw.githubusercontent.com/iBotPeaches/Apktool/master/scripts/windows/apktool.bat
# 两个文件放同一目录，并加进 PATH
apktool --version
```

Linux：`apt install apktool` 或同样的 jar + wrapper script。

验证：`apktool d target.apk -o out` 能跑出 `out/smali*/` 与 `out/AndroidManifest.xml`。

## 4. adb + platform-tools：连真机

```powershell
winget install --id Google.PlatformTools -e
adb version
adb devices           # 手机开 USB 调试后应看到设备
```

拿包：`adb shell pm path com.example.app` → `adb pull /data/app/.../base.apk`。

## 5. frida：动态 hook（最有价值的一件）

```powershell
pip install frida-tools
frida --version
```

Android 端要在设备上跑 `frida-server`（同版本）：

```powershell
# 手机通常是 arm64
curl -L -o frida-server.xz https://github.com/frida/frida/releases/download/16.5.9/frida-server-16.5.9-android-arm64.xz
7z x frida-server.xz
adb push frida-server /data/local/tmp/
adb shell "su -c 'chmod 755 /data/local/tmp/frida-server'"
adb shell "su -c '/data/local/tmp/frida-server &'"
frida-ps -U            # 能看到进程列表就是通了
```

没有 root 的替代方案三条，判断与代价写在 `02-apk-mod.md` §2.5：可 root 的模拟器（Google APIs 镜像，不是 Play 镜像）、`objection patchapk` 注入 gadget 重签、debuggable 包借 `run-as` 起 server。

## 6. EXE 侧：静态与动态

| 用途 | 工具 | 安装 |
|---|---|---|
| 壳/编译器识别 | Detect It Easy (DIE) | `winget install --id horsicq.DIE -e` 或官网 zip |
| 反编译/反汇编 | IDA Free / Ghidra | IDA Free 需官网注册下载；Ghidra 解压即用（要 JDK 17） |
| 动态调试 | x64dbg | `winget install --id x64dbg.x64dbg -e` |
| .NET 反编译 | dnSpy / ilspycmd | `dotnet tool install -g ilspycmd`；dnSpy 走 GitHub release |
| 命令行反汇编 | radare2 | `winget install --id radare.radare2 -e` |
| 字符串 | FLOSS | `pip install flare-floss` |
| UPX 壳 | upx | `winget install --id UPX.UPX -e` |

Ghidra 跑起来：解压后 `ghidraRun.bat`（要 `java -version` 显示 17+）。

## 7. 抓包

```powershell
pip install mitmproxy
mitmproxy --listen-port 8080      # 或 mitmweb 图形界面
```

Windows 上让目标走代理：`netsh winhttp set proxy 127.0.0.1:8080`（用完记得 `reset proxy`），或 Proxifier 指定进程。

Android 抓 HTTPS：把 `~/.mitmproxy/mitmproxy-ca-cert.cer` 装成**系统证书**（Android 7+ 用户证书不被信任）。两条路：
- Magisk 模块（`cert-fixer` / `AlwaysTrustUserCerts`），需 root；
- 或者不改证书，用 frida 绕过 pinning + 改 `network_security_config`（见 `03-algo-protocol.md`）。

## 8. 快检矩阵

```bash
file target            # 真实格式
7z l target.apk        # APK 内部结构（只看清单，不解压）
unzip -l target.apk | head -30
strings -n 8 target.exe | head -50
```

## 9. 装不上怎么办

| 情况 | 退路 |
|---|---|
| 公司网络拦 GitHub | 让用户提供离线包；不要假装下载成功 |
| 没 root、装不了 frida-server | 见 `02-apk-mod.md` §2.5 的三条路；都不通就退回"纯静态 + 打补丁验证"，并说明结论强度 |
| 没有 IDA/Ghidra | 用 `radare2 -A -q -c 'aaa; afl'` 做基础反汇编，够定位 |
| JDK 版本冲突出错 | 用 `JAVA_HOME` 临时指向 17，别动全局 |

**任何一步装不上，都先把"缺什么 + 报错原文 + 两个可选解法"报给用户，再继续。**
