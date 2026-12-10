# APK：定位校验、改 smali、重打包、绕过签名校验、加固脱壳

默认目标：用户自有或已授权的 APK（自己的应用、购买的软件、自有测试包）。分析他人应用请先确认授权范围。

## 0. 先看清包里有什么

```powershell
7z l app.apk | head -40          # 结构：classes*.dex、lib/<abi>/*.so、res/、assets/
unzip -o app.apk -d unz && ls unz
```

三个信号决定路线：

| 看到 | 说明 |
|---|---|
| `libjiagu.so` / `libshella-*.so` / `libDexHelper.so` / `libnesec.so` / `libprotectClass.so` | **加固壳**，先脱壳再谈改（§6） |
| 多个 `classes*.dex` 且体积巨大 | 正常的多 dex（或加固把 dex 抽走了） |
| `libunity.so` / `global-metadata.dat` | Unity IL2CPP，逻辑在 `libil2cpp.so` |

快速连真机：

```powershell
adb devices
adb shell pm list packages | grep -i <关键词>
adb shell pm path com.example.app
adb pull /data/app/~~xxx==/com.example.app-yyy==/base.apk app.apk
```

## 1. jadx：先读，不要先改

```powershell
jadx -d out --deobf app.apk          # CLI；--deobf 反混淆类名
.\jadx\bin\jadx-gui.bat app.apk      # GUI 里搜字符串最快
```

GUI 搜索框直接搜业务词，比读代码快十倍：

```
isVip  isVIP  getVip  vip  member  isMember  isPro  isPremium  unlock
getUserStatus  getUserInfo  isLogin  isExpired  expire  trial
purchase  onPurchase  verify  checkSign  getSignatures
```

判定"会员/功能开关"的三条常见落点：

| 落点 | 特征 |
|---|---|
| 本地字段 | `isVip()` 只读一个 boolean / SharedPreferences / MMKV 里的 key |
| 远端字段 | `getUserInfo()` → JSON 里 `vip:1`，UI 按它渲染；改本地没用，得改渲染或抓包重放 |
| 服务端强校验 | 请求里带 token，服务端下发的功能包/密钥；本地改只能解锁界面，功能仍不通 |

**先分清是哪一种再动手**：第三种情况下改 smali 是白干，正确做法是抓包（`03-algo-protocol.md`）。

## 2. 最快的验证：先 hook，不改包

改包一次要重签，hook 一条就够验证猜想。frida 直接改返回值：

```javascript
// hook.js — 验证 isVip 是不是那个开关
Java.perform(function () {
  const cls = Java.use("com.example.app.User");
  cls.isVip.overload().implementation = function () {
    const real = this.isVip();
    console.log("[*] isVip() real =", real);
    return true;           // 强行变会员，看 UI 是否解锁
  };
});
```

```powershell
frida -U -f com.example.app -l hook.js --no-pause
```

- 变会员了 → 校验就在这个类里，可以进 §3 改 smali（真要离线生效），或保留 hook。
- 没变 → 说明 UI 用的是别处（换成 `getUserInfo` 的 JSON 字段、或服务端下发），`frida-trace` 找真正的数据源：

```powershell
frida-trace -U -f com.example.app -j '*!*Vip*' -j '*!*User*'
```

## 3. 改 smali 再重打包

```powershell
apktool d app.apk -o dec --only-main-classes   # 解包
# 改 dec/smali*/.../User.smali
apktool b dec -o app-mod.apk                    # 重打包
```

改返回值的标准写法（把 `isVip()Z` 强制返回 1）：

```smali
.method public isVip()Z
    .locals 1
    const/4 v0, 0x1      # 原来是 const/4 v0, 0x0
    return v0
.end method
```

注意：`const/4 v0, 0x1` 里的寄存器号必须和原方法一致；加了 `.locals` 数量不对会 `VerifyError`，报错原文通常就叫 "register index out of range"。

改开关字段（`sput-boolean`）也行：

```smali
# 原：iput-boolean v0, p0, Lcom/example/User;->mIsVip:Z
const/4 v0, 0x1
iput-boolean v0, p0, Lcom/example/User;->mIsVip:Z
```

## 4. 签名：不重签就装不上

改过的包签名变了，系统会拒装；应用自己也可能在启动时比对签名。

```powershell
# 1) 对齐（先 zipalign 再签名，顺序不要颠倒）
& "$env:LOCALAPPDATA\Android\Sdk\build-tools\34.0.0\zipalign.exe" -p 4 app-mod.apk app-mod-aligned.apk

# 2) 生成一个测试签名（一次就够）
keytool -genkeypair -v -keystore test.keystore -alias test -keyalg RSA -keysize 2048 `
        -validity 10000 -storepass android -keypass android -dname "CN=test"

# 3) 签
& "...\build-tools\34.0.0\apksigner.bat" sign --ks test.keystore --ks-pass pass:android `
        --key-pass pass:android --out app-signed.apk app-mod-aligned.apk

# 4) 验
& "...\build-tools\34.0.0\apksigner.bat" verify --print-certs app-signed.apk
```

或者一步到位：`java -jar uber-apk-signer.jar -a app-mod.apk`。

安装：`adb install -r app-signed.apk`（原版要先卸：`adb uninstall com.example.app`，注意会清数据）。

## 5. 绕过签名校验 / 完整性校验

**定位**（jadx 搜这些）：

```
getPackageInfo   GET_SIGNATURES   signingInfo   PackageManager
getInstallerPackageName   MessageDigest   CRC32   checkSignature
```

两种改法：

```smali
# A. 让校验函数永远返回真
.method private checkSignature()Z
    .locals 1
    const/4 v0, 0x1
    return v0
.end method
```

```javascript
// B. frida 侧拦（不改包，先验证再决定）
Java.perform(function () {
  const PM = Java.use("android.app.PackageManager");
  // 常见：signatures 数组被用来比对——直接把修改后的签名塞回原值
  const AppInfo = Java.use("android.content.pm.PackageInfo");
  AppInfo.signatures.implementation = function () {
    const orig = this.signatures.value;      // 需在脚本里拿到原签名 base64
    console.log("[*] signatures read");
    return orig;
  };
});
```

更稳的做法是**保留原签名比对结果**：用原版签名的 base64 常量替回去，而不是无条件返回 true（后者常被二次校验抓）。

CRC/自身 dex 校验：搜 `CRC32`、`getEntryName`、`ZipEntry`、`MessageDigest.getInstance("SHA-1")`，通常和 §5 同一个类里，一起改。

## 6. 加固壳：先脱，别硬刚

识别：

```bash
7z l app.apk | grep -E "libjiagu|libshella|libDexHelper|libnesec|libprotect|libmobisec"
```

| 壳 | 特征 |
|---|---|
| 360 加固 | `libjiagu.so`、`libjiagu_art.so`、`assets/libjiagu*.so` |
| 腾讯乐固 | `libshella-*.so`、`libshellx-*.so` |
| 梆梆 | `libDexHelper.so`、`libSecShell.so` |
| 爱加密 | `libexec.so`、`libexecmain.so` |
| 娜迦 | `libchaosvmp.so`、`libddog.so` |

脱壳路线（按成功率排序）：

1. **内存 dump（最通用）**：`frida-dexdump` 直接扫进程内存里的 dex 并落盘。
   ```powershell
   pip install frida-dexdump
   frida-dexdump -U -f com.example.app
   ```
   拿到 `classes.dex` 后用 jadx 打开；缺 `AndroidManifest` 就从原包里取。
2. **一代壳（整体加密 dex）**：在 `Application.attachBaseContext` 之后、`onCreate` 之前 dump（`frida -U -f --no-pause` 配合 `Java.perform` 里等 `open`/`read` 完成）。
3. **抽取壳（方法体被抽空）**：必须找到壳的填充时机——hook `ArtMethod` 相关的 `LoadMethod`/`UnpackMethod`（要看壳版本），或用现成的脱壳机（BlackDex / FART 类，跑在真机上）。
4. **native 壳（VM/代码虚拟化）**：不做全量还原，只针对目标函数做 trace（`frida stalker`）或走动态绕过（§2 的 hook 直接作用于运行时，壳管不着）。

脱壳产物验证：`jadx` 打开不报 "Missing class"、能搜到业务字符串，才算成功。

## 7. 资源与组件类改动（去广告）

```xml
<!-- AndroidManifest.xml：拆掉广告 SDK 的组件 -->
<service android:name="com.bytedance.sdk.openadsdk.AdService" .../>   <!-- 删掉 -->
<provider android:name="com.qq.e.comm.GDTFileProvider" .../>          <!-- 删掉 -->
```

或者更稳的一招：把 SDK 的初始化方法改成空实现（找 `initSdk` / `init` / `attachBaseContext` 里对广告 SDK 的调用），而不是删组件——删了容易因为找不到类崩溃。

广告视图：`com.bytedance.sdk.openadsdk` / `com.qq.e` / `com.google.android.gms.ads` 的 `loadAd`、`show` 用 frida hook 掉，先验证"去掉之后界面正常"，再改 smali。

## 8. 自检清单

```
[ ] DIE/jadx 每家都确认过：壳、加固、框架（Java / IL2CPP / Flutter）
[ ] 校验类型判定：本地 / 远端 / 服务端强校验（决定了改本地是否有意义）
[ ] 先用 frida hook 验证，再改包
[ ] 改包后 zipalign → apksigner verify --print-certs 都过
[ ] 安装用 adb install -r，卸载前提示会清数据
[ ] 备份：原包 app.apk.bak、解包目录 dec-before/
[ ] 报告里写了：改了哪些 smali、签名校验怎么处理、哪些功能是服务端限制仍不通
```
