# 算法与协议还原（抓包 → 定位 → 还原 → 验证）

目标：把一个"客户端算出加密参数 → 服务端验"的闭环，还原成**能在本地复现的实现**。判定标准只有一个：**用你的实现跑同样的输入，输出与原客户端逐字节一致**。

## 1. 抓包：先确认能看见明文

```powershell
pip install mitmproxy
mitmweb --listen-port 8080        # 图形界面，手机代理设成 电脑IP:8080
```

Windows 让目标进程走代理：

```powershell
netsh winhttp set proxy 127.0.0.1:8080
# 用完
netsh winhttp reset proxy
```

App 代理不生效的常见原因，按出现频率排：

| 现象 | 原因 | 解法 |
|---|---|---|
| 手机装了代理但 App 没流量 | App 用 OkHttp 且启用了 `Proxy.NO_PROXY` | frida hook（下节）/ 用 `ProxyDroid` 或 VPN 型抓包（`PCAPdroid`） |
| HTTPS 全部 `TLS handshake failed` | 证书固定（pinning） | 见 §2 |
| 只有部分请求可见 | 用了 native 网络栈（cronet / 自研 socket） | 抓 PCAP + 走 hook 打印明文（§2） |
| Android 7+ 装了证书仍不认 | 用户证书不被信任 | 装系统证书（`00-tooling.md` §7）或改 `network_security_config` |

`network_security_config` 改法（改包，配合 §4 重签）：

```xml
<!-- res/xml/network_security_config.xml -->
<network-security-config>
  <base-config cleartextTrafficPermitted="true">
    <trust-anchors>
      <certificates src="system"/>
      <certificates src="user"/>   <!-- 关键：信任用户证书 -->
    </trust-anchors>
  </base-config>
</network-security-config>
```

## 2. pinning / 反抓包绕过（frida，最省事）

```javascript
// unpin.js — 覆盖三种最常见的固定方式
Java.perform(function () {
  // A. OkHttp3 CertificatePinner
  try {
    const Pinner = Java.use("okhttp3.CertificatePinner");
    Pinner.check.overload("java.lang.String", "java.util.List").implementation = function () {
      console.log("[*] CertificatePinner.check skipped: " + arguments[0]);
    };
  } catch (e) { console.log("[-] no okhttp3 pinner"); }

  // B. 自定义 TrustManager（X509TrustManager 直接信任一切）
  try {
    const TM = Java.use("javax.net.ssl.X509TrustManager");
    const TrustAll = Java.registerClass({
      name: "com.frida.TrustAll",
      implements: [TM],
      methods: {
        checkClientTrusted: function () {},
        checkServerTrusted: function () {},
        getAcceptedIssuers: function () { return []; },
      },
    });
    const SSLContext = Java.use("javax.net.ssl.SSLContext");
    SSLContext.init.overload("[Ljavax.net.ssl.KeyManager;", "[Ljavax.net.ssl.TrustManager;", "java.security.SecureRandom")
      .implementation = function (km, tm, sr) {
        this.init(km, [TrustAll.$new()], sr);
      };
  } catch (e) { console.log("[-] SSLContext hook failed: " + e); }

  // C. 主机名校验
  try {
    const HV = Java.use("javax.net.ssl.HostnameVerifier");
    Java.use("okhttp3.OkHostnameVerifier").verify.implementation = function () { return true; };
  } catch (e) {}
});
```

```powershell
frida -U -f com.example.app -l unpin.js --no-pause
```

native 层的 pinning（BoringSSL 自定义 `SSL_CTX_set_custom_verify` / `ssl_verify_cert_chain`）要 hook C 函数：

```javascript
const addr = Module.findExportByName("libssl.so", "SSL_verify_cert_chain"); // 名字随实现而变
if (addr) Interceptor.attach(addr, { onLeave: function (ret) { ret.replace(1); } });
```

## 3. 读懂流量：把字段名翻译成语义

三件事按顺序做：

1. **看结构**：JSON → 直接读；protobuf → 用 `mitmproxy` 的 `protobuf` 插件或 `protoc --decode_raw`；自定义二进制 → 十六进制对齐看（`xxd`）。
2. **找疑似签名字段**：`sign` `signature` `sig` `token` `nonce` `timestamp` `ts` `device_id` `app_key`。
3. **验证哪个字段是强校验**：用 mitmproxy 改一个字段重放（`mitmproxy` 的 `Edit` 或 `Replay`），看服务端是否 4xx。**改得动的是弱校验，改不动的才是你要还原的那个。**

判定表：

| 服务端反应 | 结论 |
|---|---|
| 改 `sign` → 401 | `sign` 参与校验，必须还原算法 |
| 改 `sign` → 仍然 200 | `sign` 未被校验，或校验在别的 header |
| 改 `timestamp` → 200 | 时间窗校验宽松或未启用 |
| 完全重放也一样 401 | 有一次性 nonce 或会话绑定 |

## 4. 定位算法：Java 层还是 native

### Java 层

```javascript
// 直接打调用栈：谁在算这个 sign
Java.perform(function () {
  const Cipher = Java.use("javax.crypto.Cipher");
  Cipher.doFinal.overload("[B").implementation = function (input) {
    console.log("[*] Cipher.doFinal len=" + input.length);
    console.log(Java.use("android.util.Log").getStackTraceString(Java.use("java.lang.Throwable").$new()));
    return this.doFinal(input);
  };
});
```

`getStackTraceString` 出来的栈直接告诉你在哪个类里算的；再回 jadx 读那个类。

常见 Java 层算法（先按形状认，别急着读全文）：`MessageDigest.getInstance("MD5"/"SHA-256")`、`Mac.getInstance("HmacSHA256")`、`Cipher.getInstance("AES/CBC/PKCS5Padding")`、`Base64.encodeToString`、自定义 `char[]` 映射表（魔改 base64）。

### native 层（.so）

`Java_` 前缀的 JNI 导出最容易找：

```bash
r2 -A -q -c 'aaa; afl~Java_' lib/arm64-v8a/libnative.so
# 或
readelf -sW lib/arm64-v8a/libnative.so | grep Java_
```

有符号就直接用 Ghidra/IDA 打开 `lib/arm64-v8a/*.so`（选 ARM64）。没符号时按"从 Java 声明找 native 方法 → 按 JNI 命名规则反推符号"：

```java
// jadx 里看到：
public static native String getSign(String str);   // 类 com.example.Util
// → 符号就是 Java_com_example_Util_getSign
```

native 里真正干活的三类痕迹：

| 痕迹 | 说明 |
|---|---|
| 常量表（64/256 字节、非 ASCII） | S 盒 / 置换表 / 魔改 base64 字母表 |
| `eor` 循环 + 常量 | XOR 变种 |
| `aes`/`sha` 相关调用或内联指令（ARMv8 的 `aese`/`sha256h`） | 真加密，往"密钥从哪来"上追 |

密钥来源通常是三种之一：硬编码在 `.rodata`、由 Java 传进来、由 `app_key + timestamp` 派生（那就回到参数拼接顺序上）。

## 5. 还原与验证（这一步不做等于没做）

还原的标准动作：

```python
# 用 pycryptodome / hashlib 复现，先对齐输入
def sign(params: dict, ts: int) -> str:
    raw = "&".join(f"{k}={params[k]}" for k in sorted(params)) + f"&ts={ts}&key={KEY}"
    return hashlib.sha256(raw.encode()).hexdigest()
```

然后用**同一组输入**同时打客户端与你的实现：

| 验证 | 做法 | 通过标准 |
|---|---|---|
| 定值 | 固定 params + ts，客户端抓到的 sign vs 你的 sign | 完全一致 |
| 差分 | 只改一个字段，看两边输出是否同步变化 | 变化方向一致 |
| 批量 | 随机 20 组输入 | 20/20 一致 |
| 重放 | 用你的实现生成请求直接发服务端 | 200 且与客户端行为一致 |

不一致时的排查顺序：字段排序 → 空值是否参与 → 大小写 → 编码（URL encode / JSON 序列化差异）→ 时间戳单位（秒/毫秒）→ 是否带 body。**90% 的失败是拼接顺序或编码，不是算法。**

## 6. 其他框架

| 框架 | 识别 | 工具 |
|---|---|---|
| Flutter | `libflutter.so` + `libapp.so` | `blutter`（解 Dart AOT，出符号与结构） |
| Cocos / Unity IL2CPP | `libcocos2djs.so` / `libil2cpp.so` + `global-metadata.dat` | `Il2CppDumper` → `dump.cs` → IDA/Ghidra |
| React Native | `index.android.bundle` | 直接读 JS（常被 Hermes 字节码化 → `hbctool`） |
| WebView 混合 | 大量 `file:///android_asset/` 请求 | 读 `assets/` 下 JS，逻辑通常明文 |

## 7. 交付清单

```
协议：  POST https://api.example.com/v2/order   JSON body
字段：  sign(必校验) ts(60s 窗口) nonce(一次性) device_id(不校验)
算法：  sha256(sorted(k=v) + "&ts=" + ts + "&key=" + <hardcoded in libnative.so @0x2a1b0>)
验证：  20/20 随机输入一致；自造请求服务端 200
未确认：nonce 是否有服务端缓存（重放同 nonce 两次 → 第二次 200，疑似无缓存）
```
