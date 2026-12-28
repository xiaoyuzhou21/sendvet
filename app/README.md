# sendvet 桌面版（Tauri v2 样板）

给不用命令行的人准备的 sendvet：双击打开，把 Word / Excel / PPT 文件
拖进窗口（或者点按钮选文件），就能看到中文体检报告——高危 / 警告分级、
每一项的中文说明和修法、退出码是什么意思。

它没有自己实现任何检查逻辑。桌面版只是一个壳：文件路径交给打包在
App 里的 sendvet CLI（sidecar）跑 `sendvet check <文件> --json`，
界面把 CLI 返回的 JSON 展示出来。所以：

- **只读**：不会修改你的原文件，界面上也明说了；
- **不回显敏感值**：CLI 本来就只报「有什么、在哪、多少」，报告里
  没有批注原文、底价、路径之类的东西；
- **本地运行**：App 代码里没有网络请求，不上传文件；
- 检查范围、严重程度分级、退出码（0 放行 / 1 先别发 / 2 没查成）
  与 CLI 完全一致，细节看仓库根目录的 README。

> 状态说明（诚实版）：这是**样板工程**。写它的时候，作者的机器上没有
> Rust 工具链、也没有 webkit/gtk 系统库，所以**没有在本机编译运行过**；
> 前端 JS 语法、JSON 配置合法性做过本地校验，真正的三平台打包靠
> `ci-app.yml` 在 GitHub Actions 上验证，第一次跑 CI 时请盯着日志，
> 尤其是图标、sidecar 命名和各平台 bundler 的小脾气。

## 未签名，先说清楚

这个 App **没有买代码签名证书**，所以：

- **macOS**：只做了 ad-hoc 签名（`signingIdentity: "-"`），不是
  Developer ID 签名，也没有公证（notarization）。第一次打开大概率被
  Gatekeeper 拦下，提示「无法验证开发者」之类。打开方法：
  **右键（或按住 Control 点）App 图标 → 打开 → 在弹窗里再点「打开」**；
  如果还不行，去「系统设置 → 隐私与安全性」，在底部找到被拦的提示，
  点「仍要打开」。只需要做一次。
- **Windows**：没有 Authenticode 签名，SmartScreen 会弹
  「Windows 已保护你的电脑」。点 **「更多信息」→「仍要运行」**。
- **Linux**：AppImage 下载后先加执行权限：`chmod +x sendvet*.AppImage`，
  然后双击或在终端运行；`.deb` 用系统包管理器安装即可。

被系统拦不等于有毒，但也请只从你信任的来源（比如本仓库的构建产物）
下载，并核对来源。将来如果买了证书，把 `tauri.conf.json` 里的
`signingIdentity` 换成 Developer ID、给 Windows 配置签名即可，
代码不用改。

## 体积预期（别被 CLI 的小个头骗了）

CLI 本体只有约 416 KiB，但桌面版不是：Tauri 用系统自带的 WebView
渲染界面（macOS 用 WKWebView、Windows 用 WebView2、Linux 用
webkit2gtk），所以比 Electron 小很多，但 GUI 本体 + sidecar +
安装包外壳加起来，**预期是几 MB 到十几 MB 量级**（不同平台、
dmg/msi/nsis/AppImage/deb 各不一样）。这只是量级预期、**没有实测**，
以第一次 CI 产出的 artifact 实际大小为准。注意 Windows 上如果系统
没有 WebView2 运行时（较老的 Windows 10），安装程序默认会联网
下载它；Linux 的 `.deb` 依赖系统里的 `libwebkit2gtk-4.1-0`。

## 目录结构

```
app/
├── README.md                  # 你正在看的
├── ci-app.yml                 # GitHub Actions 工作流（集成时移到 .github/workflows/app.yml）
├── ui/                        # 前端：纯 HTML/CSS/JS，无构建工具
│   ├── index.html
│   ├── style.css
│   └── main.js
└── src-tauri/                 # Tauri v2 工程（独立 crate，不影响根目录 CLI）
    ├── Cargo.toml             # 包名 sendvet-app；[workspace] 与根 crate 隔离
    ├── build.rs
    ├── tauri.conf.json        # productName=sendvet，identifier=com.xiaoyuzhou21.sendvet
    ├── capabilities/default.json
    ├── icons/                 # 程序生成的简单图标（盾牌+放大镜），可替换
    ├── binaries/              # 构建时放入 sidecar（gitignored，不提交二进制）
    └── src/main.rs            # check_file / pick_file 两个 command + 拖拽事件转发
```

两个容易踩的坑，这里提前绕开了：

1. **主程序和 sidecar 不能同名。** 打包后 sidecar 就叫 `sendvet`，
   和 GUI 主程序躺在同一个目录里，所以 GUI 二进制故意叫
   `sendvet-app`（`Cargo.toml` 的 `[[bin]]` + `tauri.conf.json` 的
   `mainBinaryName`）。App 显示名仍然是 `sendvet`。
2. **版本号要同步。** `src-tauri/Cargo.toml` 和 `tauri.conf.json`
   里的版本应跟根目录 CLI 的版本一致（写这份样板时根目录是 0.1.18）。

## 自己构建

前置条件：Rust stable、Node（只为装 Tauri CLI；前端本身不需要构建），
以及各平台的系统依赖——Linux 需要 webkit2gtk 4.1 等一串包，
完整清单见 Tauri v2 官方 prerequisites 文档，`ci-app.yml` 里的
apt 安装步骤也可以直接抄。

```bash
# 1. 先在仓库根目录构建 CLI（它会成为 App 里的 sidecar）
cargo build --release

# 2. 把 CLI 复制成 Tauri 要求的 sidecar 命名：
#    app/src-tauri/binaries/sendvet-<target-triple>[.exe]
#    target-triple 用 `rustc -vV` 里的 host 行，例如：
#      macOS (Apple Silicon): aarch64-apple-darwin
#      macOS (Intel):         x86_64-apple-darwin
#      Windows:               x86_64-pc-windows-msvc   （带 .exe 后缀）
#      Linux:                 x86_64-unknown-linux-gnu
mkdir -p app/src-tauri/binaries
cp target/release/sendvet \
   "app/src-tauri/binaries/sendvet-$(rustc -vV | sed -n 's/^host: //p')"
chmod +x app/src-tauri/binaries/sendvet-*

# 3. 装 Tauri CLI v2 并打包（在 app/ 目录下运行）
npm install --global "@tauri-apps/cli@^2"
cd app
tauri build                     # 或只打某种格式：tauri build --bundles dmg
```

产物在 `app/src-tauri/target/release/bundle/` 下。
不想装 npm 的话也可以 `cargo install tauri-cli --version "^2" --locked`，
然后用 `cargo tauri build`，只是编译 CLI 本身要等很久，CI 里选了 npm 版。

开发调试：`cd app && tauri dev`（前端是静态文件，没有 dev server）。
开发时如果 sidecar 还没复制到位，Rust 侧会回退去找仓库根目录
`target/release/sendvet`，也可以用环境变量 `SENDVET_BIN=/path/to/sendvet`
直接指定。

## CI

`ci-app.yml` 是手动触发（`workflow_dispatch`）的三平台构建：
`macos-latest`（Apple Silicon，打 app+dmg）、`windows-latest`
（msi+nsis）、`ubuntu-22.04`（装 webkit 依赖，打 appimage+deb）。
每台机器都是先构建根目录 CLI、复制成 sidecar、再 `tauri build`，
最后把安装包上传为 workflow artifact。它不建 Release、不打 tag。

已知覆盖缺口：**Intel Mac 没有构建**（`macos-latest` 是 ARM）。
将来需要的话，加一个 Intel runner 或在 ARM 上交叉编译
`x86_64-apple-darwin`（sidecar 也要对应架构的那份）。

## 安全说明

- 调用 CLI 用的是 argv 数组（`Command::new(...).arg(...)`），
  不拼 shell，文件名里带空格、引号、`$(...)` 都只是普通参数。
- 前端权限只开了 `core:default` 和 `dialog:default`，
  没有 shell / 文件系统 / 网络权限；文件对话框的扩展名过滤只是
  方便，不是安全边界——拖进来的文件一样要过 CLI 的实际校验。
- 界面展示的动态文本（文件名、报告字段）全部做了 HTML 转义。
- App 不联网、不收集数据、不自动更新。
