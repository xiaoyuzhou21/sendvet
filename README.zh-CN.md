**🌐 语言 / Language：简体中文 | [English](README.md)**

# sendvet

> 🧭 **统一入口**：这个小工具现在收在 [guardvet 守验](https://github.com/xiaoyuzhou21/guardvet) 一个入口里
> （一个二进制 + 一个 MCP 服务器 + 一个路由 Skill，全部工具清单与安装方法都在里面）。
> 本仓保留、照常可用，维护降频为周巡检，修 bug 和真实反馈照样欢迎。
> 主线在 [pipefit](https://github.com/xiaoyuzhou21/pipefit)，主推 [unpackvet](https://github.com/xiaoyuzhou21/unpackvet)。

> 🛠️ **维护模式**：本项目仍可用，欢迎提 issue；后续只修真 bug 与安全问题，不再加新功能。

**发送 Office 文件之前，先查清里面还藏着什么。**

[![CI](https://img.shields.io/github/actions/workflow/status/xiaoyuzhou21/sendvet/ci.yml?branch=main&label=CI)](https://github.com/xiaoyuzhou21/sendvet/actions)
[![Release](https://img.shields.io/github/v/release/xiaoyuzhou21/sendvet)](https://github.com/xiaoyuzhou21/sendvet/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**约 416 KiB · 只读、绝不修改你的文件 · docx/xlsx/pptx · JSON + 退出码供 agent/CI 做门禁。** 安装：下载 [Release 二进制](https://github.com/xiaoyuzhou21/sendvet/releases)（Linux/macOS/Windows），或 `git clone https://github.com/xiaoyuzhou21/sendvet && cd sendvet && cargo build --release`

`sendvet` 是一个小巧、只读的 Rust 命令行工具，检查 `.docx`、`.xlsx`、
`.pptx` 文件里你可能并不想分享出去的内容：隐藏 / `veryHidden` 工作表、
隐藏行列、未接受的修订、批注（含现代 threaded 线程批注）、
批注作者身份、隐藏幻灯片、演讲者备注、数据透视缓存
（PivotCache）、指向本地路径的外部链接、宏、嵌入对象、ActiveX 控件、
customXml、自定义文档属性、切片器/时间线缓存、Word 文档变量、
Excel 修订日志、Word 术语表/构建基块、打印机设置、数字签名、
PowerPoint 自定义标记、Word 邮件合并数据源（含内嵌密码）、
图表数据缓存、嵌入字体、自定义 UI 部件、Excel 文件共享身份、
拉取外部/本地内容的 Word 域代码（含 DDE）、Office 加载项
（webextensions）、保护密码哈希、作者/公司元数据、隐藏文字、隐藏形状、
超链接工具提示/屏幕提示、外部链接缓存值，以及
含元数据、外部引用或脚本的嵌入 SVG 图片。

它只报告**发现了什么类型、有多少、在哪里**——默认绝不回显敏感值本身
（不输出批注内容、不输出备注内容、不输出作者姓名、不输出本地路径），
也绝不修改你的文件。

```console
$ sendvet check quarterly-report.xlsx
$ sendvet check proposal.docx --json
$ sendvet check deck.pptx --fail-on warn
```

退出码为脚本、CI 和 AI agent 设计：

| 退出码 | 含义 |
| --- | --- |
| `0` | 没有达到或超过 `--fail-on` 阈值的发现（默认阈值：`high`） |
| `1` | 至少一项发现达到或超过阈值——先别发 |
| `2` | 用法错误或文件不受支持 |


**不想用命令行？** 有[桌面 App](https://github.com/xiaoyuzhou21/sendvet/releases/tag/app-v0.1.13)：把 Office 文件拖进来体检（macOS 双架构 .dmg / Windows setup.exe / Linux .deb 与 AppImage，未签名，首次打开方式见 Release 说明）。下面的 tar.gz/zip 是命令行版，给终端和 AI agent 用。

## 安装（一键 / 让 AI 装 / 手动）

macOS / Linux 一行搞定（自动识别系统、校验 SHA256、装到 `~/.local/bin`，不用 sudo）：

```sh
curl -fsSL https://raw.githubusercontent.com/xiaoyuzhou21/sendvet/main/install.sh | sh
```

Windows PowerShell：

```powershell
irm https://raw.githubusercontent.com/xiaoyuzhou21/sendvet/main/install.ps1 | iex
```

> 不放心 `curl | sh` 很正常：脚本很短，先打开 [install.sh](install.sh) 看完再跑，或者到 [Releases](https://github.com/xiaoyuzhou21/sendvet/releases) 手动下载对应系统的包并核对 `SHA256SUMS.txt`。装好后运行 `sendvet --version` 验证。

**让 AI 帮你装**——把这一句话复制给你的 AI agent：

> 请帮我安装 sendvet：从 https://github.com/xiaoyuzhou21/sendvet 的最新 Release 下载适合我系统的版本，校验 SHA256，装到 PATH 并运行 `sendvet --version` 验证，装好告诉我怎么用（一句话：发送前查 Office 文件泄密点：`sendvet <文件.docx>`）。

有 Rust 工具链也可以从 [crates.io](https://crates.io/crates/sendvet) 装：`cargo install sendvet`

## 为什么不用 mat2 或 Document Inspector？

两者都是好工具，只是解决相邻的问题。

| | mat2 | Microsoft Document Inspector | sendvet |
| --- | --- | --- | --- |
| 主要职责 | **清除**多种文件的元数据 | 在 Office 应用内**检查并删除**隐藏数据 | 发送前**体检** Office 文件 |
| 是否修改文件 | 是——这正是它的目的 | 删除时是 | 从不——严格只读 |
| 界面 | 命令行 | GUI，一次一个文档 | 命令行，带 `--json` 和退出码 |
| 范围 | 多种格式的元数据 | Office 隐藏数据与个人信息 | Office 隐藏内容、修订、缓存、链接、宏、嵌入对象、元数据 |
| 能否做自动化的发送前闸门 | 可以，但会改动文件 | 没有机器可读输出 | 可以——JSON 报告 + `0`/`1`/`2` 退出码 |

简单说：想**删除**东西时用 Document Inspector 或 mat2；想要一个快速、
可脚本化的**是/否答案**——「这里面有没有我不想发出去的东西？」——然后
自己决定怎么处理时，用 `sendvet`。`sendvet` 不做清除、不做修复、不重写
文件，不是杀毒软件，也不检查 PDF。

## 检查项目

| 检查 | 格式 | 默认级别 |
| --- | --- | --- |
| `veryHidden` 工作表 | xlsx | critical |
| 隐藏工作表 | xlsx | high |
| 隐藏行 / 隐藏列 | xlsx | high |
| 未接受的修订（插入/删除/移动，含页眉页脚与脚注/尾注） | docx | high |
| 批注（含现代 threaded 线程批注） | docx、xlsx、pptx | high |
| 批注作者身份（`people`/`persons`/`commentAuthors`） | docx、xlsx、pptx | warn |
| 隐藏幻灯片 | pptx | high |
| 演讲者备注 | pptx | high |
| 数据透视缓存（缓存的源数据） | xlsx | critical |
| 指向本地路径的外部链接 | docx、xlsx、pptx | critical |
| 外部数据连接（`connections.xml`）；内嵌密码/本地路径 | xlsx | high / critical |
| 指向隐藏工作表的定义名称 | xlsx | high |
| 隐藏的定义名称 | xlsx | warn |
| 宏工程（`vbaProject`） | docx、xlsx、pptx | critical |
| 嵌入对象 | docx、xlsx、pptx | critical |
| customXml 部件 | docx、xlsx、pptx | high |
| 自定义文档属性（`docProps/custom.xml`） | docx、xlsx、pptx | warn |
| 作者 / 公司 / 主题 / 类别元数据 | docx、xlsx、pptx | warn |
| 隐藏文字（含页眉页脚与脚注/尾注） | docx | warn |
| ActiveX 控件 | docx、xlsx、pptx | critical |
| 切片器 / 时间线缓存（缓存的条目列表） | xlsx | warn |
| 文档变量（`w:docVars`） | docx | warn |
| Excel 修订日志（旧值、修改者姓名） | xlsx | high |
| 术语表/构建基块（存储的自动图文集） | docx | high |
| 打印机设置（打印机名/网络路径） | docx、xlsx、pptx | warn |
| 数字签名（签名者身份） | docx、xlsx、pptx | warn |
| 自定义标记（`ppt/tags/`） | pptx | warn |
| 邮件合并数据源（`w:mailMerge`）；内嵌密码 | docx | high / critical |
| 图表数据缓存（绘图精确数值） | xlsx、pptx | warn |
| 嵌入字体（`fonts/*.fntdata`、`*.odttf`） | docx、pptx | warn |
| 自定义 UI 部件（`customUI/`） | docx、xlsx、pptx | warn |
| 文件共享身份（`fileSharing`） | xlsx | warn |
| 拉取外部内容的域代码（`INCLUDETEXT`/`LINK`/`DATABASE`）；本地路径 / DDE | docx | high / critical |
| Office 加载项（`webextensions/`） | docx、xlsx、pptx | warn |
| 保护密码哈希（工作表/工作簿/文档/演示） | docx、xlsx、pptx | warn |
| 工作簿绝对路径（`absPath` 保存来源目录）；本地路径 | xlsx | warn / high |
| 未被引用的共享字符串（已从所有工作表删除、仍留在字符串表的文字） | xlsx | high |
| 孤儿内容部件（已删除的幻灯片/工作表/备注/页眉页脚/图表仍在包里） | docx、xlsx、pptx | high |
| 嵌入数据模型（`xl/model/`，Power Pivot 完整数据集） | xlsx | critical |
| 查询表（`xl/queryTables/`，外部查询定义） | xlsx | high |
| 裁剪过的图片（`a:srcRect`；完整原图仍在文件里） | docx、xlsx、pptx | warn |
| 替代文本（图片/形状上的 `descr`，正常视图看不见） | docx、xlsx、pptx | warn |
| 数据验证输入信息/错误警告（选中单元格时显示的文字） | xlsx | warn |
| 元数据里列出的隐藏表名（`app.xml` 的 `TitlesOfParts`） | xlsx | warn |
| 嵌入图片的 EXIF/XMP 或注释/文本块元数据（设备/作者/时间戳/备注）；GPS 定位 | docx、xlsx、pptx | warn / high |
| 隐藏形状（幻灯片/绘图/文档中 `cNvPr`/`docPr` 的 `hidden="1"`） | docx、xlsx、pptx | high |
| 超链接工具提示/屏幕提示（仅悬停时显示的文字） | docx、xlsx、pptx | warn |
| 外部链接缓存值（`xl/externalLinks/` 中源工作簿的单元格） | xlsx | warn |
| 伸出工作簿之外的公式（DDE、`WEBSERVICE`/`RTD` 拉取远程数据、指向本地路径的 `HYPERLINK`） | xlsx | high / critical |
| 嵌入 SVG 图片（`media/*.svg`）：元数据/标题/说明/注释或编辑器原始文件名；外部网络/本地引用；脚本/事件处理程序 | docx, xlsx, pptx | warn / high / high |

级别只是默认的分诊参考，不是对文档的判决：隐藏工作表可能是有意的，
演讲者备注也可能正是你想分享的。`sendvet` 把它们摆出来，让决定由你
有意识地做。

## 用法

```console
sendvet check <file.docx|file.xlsx|file.pptx> [--json] [--fail-on warn|high|critical] [--lang en|zh]
sendvet mcp [--lang en|zh]   # stdio 上的 MCP 服务器（工具：check_office_file）
```

- `--json` —— 输出机器可读的报告，而不是给人看的文本。
- `--fail-on warn|high|critical` —— 使退出码为 `1` 的最低级别。默认
  `high`，即 warn 会被报告但不拦截。严格的发送前闸门可用
  `--fail-on warn`；只拦截最严重问题可用 `--fail-on critical`。
- `--lang en|zh` —— 界面语言（help、人类报告、错误信息），可出现在任意
  位置（含 `--help` 旁）。默认跟随 locale（`LC_ALL` > `LC_MESSAGES` >
  `LANG`，首个非空值含 `zh` 为中文，否则英文）。JSON 字段名保持英文；
  报告始终同时带 `message`/`fix` 与 `message_zh`/`fix_zh`。

### 示例（真实输出，自带样例）

```console
$ sendvet check examples/evil-quote.xlsx --lang zh
sendvet 体检报告 examples/evil-quote.xlsx（xlsx，7 个部件）
✗ [严重] EXTERNAL_LOCAL_PATH ×1 — 外部链接指向本地文件路径，可能泄漏你的目录/用户名
✗ [严重] PIVOT_CACHE ×1 — 含数据透视表缓存记录；即使源表已删，原始行可能仍在文件里
✗ [严重] VERY_HIDDEN_SHEET ×1 — 含 veryHidden 工作表；界面里看不见，但接收方完全可读
✗ [高] COMMENTS ×1 — 含批注部件（含现代 threaded comments 线程批注），审阅批注会随文件发出
✗ [高] HIDDEN_ROWS_COLS ×2 — 1 行、1 列被隐藏，数值仍会随文件发出
✗ [高] HIDDEN_SHEET ×1 — 含隐藏工作表
! [警告] METADATA ×1 — 含文档元数据（作者），不回显具体值
结论: 不要发送（do-not-send）
```

注意输出里**没有**批注原文、隐藏表内容、本地路径和作者名。发现项只带类型、数量和位置。（每项下还有修复建议，此处省略。）

### JSON 报告

```console
$ sendvet check examples/leaky-deck.pptx --json
```

```json
{
  "tool": "sendvet", "version": "0.1.18",
  "file": "examples/leaky-deck.pptx", "kind": "pptx", "parts": 6, "verdict": "do-not-send",
  "findings": [
    {"severity": "high", "code": "HIDDEN_SLIDE", "count": 1, "location": "ppt/slides/", "message": "hidden slide(s) present", "message_zh": "含隐藏幻灯片", "fix": "delete hidden slides you do not intend to share", "fix_zh": "删除不打算分享的隐藏幻灯片"},
    {"severity": "high", "code": "SPEAKER_NOTES", "count": 1, "location": "ppt/notesSlides/", "message": "speaker notes present; your talk track travels with the deck", "message_zh": "含演讲者备注，你的讲稿会随演示文件发出", "fix": "send a notes-free copy if notes are private", "fix_zh": "备注私密时发送无备注副本"},
    {"severity": "warn", "code": "METADATA", "count": 1, "location": "docProps/", "message": "document metadata present (company); values not shown", "message_zh": "含文档元数据（company），不回显具体值", "fix": "clear document properties if they should not travel", "fix_zh": "如不应随文件发出，清除文档属性"}
  ]
}
```

字段：`tool`、`version`、`file`、`kind`、`parts`、`verdict`（`clean` / `review` / `do-not-send`），`findings[]` 每项含 `severity`、`code`、`count`、`location`、`message`、`message_zh`、`fix`、`fix_zh`。

### 在脚本和 agent 流程中使用

```sh
if sendvet check report.docx --json > report.sendvet.json; then
  echo "clear to send"
else
  case $? in
    1) echo "hidden content found — review report.sendvet.json before sending" ;;
    2) echo "sendvet could not check this file" ;;
  esac
fi
```

驱动 `sendvet` 的 agent skill 在
[`skills/sendvet/SKILL.md`](skills/sendvet/SKILL.md)。
### MCP 服务器（Claude Code / Cursor / 任意 MCP 客户端）

`sendvet mcp` 把同一套体检通过 stdio 提供为 MCP 工具
`check_office_file`（必填参数 `path`）。返回与 `check --json` 完全
同语义的报告——看 `verdict`（`clean` / `review` / `do-not-send`；
`do-not-send` 时不要发送，先问用户）。文件根本查不了时返回
`isError`。只读、敏感值绝不回显，与 CLI 一致。工具描述中英双语，
默认中文在前，`sendvet mcp --lang en` 时英文在前。

一句话接入：先 `cargo install sendvet`，再把下面这段加进 MCP
客户端配置（Claude Code 的 `.mcp.json`、Cursor 的
`~/.cursor/mcp.json` 等）：

```json
{
  "mcpServers": {
    "sendvet": {
      "command": "sendvet",
      "args": ["mcp"]
    }
  }
}
```

或者让 AI 帮你装——复制这一句：「请帮我安装 sendvet
（`cargo install sendvet`），并把它注册为名为 sendvet 的 MCP
服务器，command 为 `sendvet`、args 为 `["mcp"]`，之后发送 Office
文件前先用 `check_office_file` 体检。」


## 隐私与安全模型

- **只读。** `sendvet` 打开并读取文件，不修改、不清除、不修复、不重新
  保存，也不发起任何网络请求。
- **默认不回显。** 报告只包含发现类型、数量和结构性位置——不包含
  批注/备注/隐藏文字的内容，不包含作者或公司名称，不包含外部链接中
  发现的本地文件路径。
- **不是杀毒软件。** 宏发现只表示「存在宏工程」，不表示「该文件是
  恶意的」。`sendvet` 不做恶意判定。
- **不是清除工具。** 发现问题后，删除由你决定（例如用 Document
  Inspector），然后重跑 `sendvet` 确认。
- **仅支持 Office Open XML。** `.docx`、`.xlsx`、`.pptx`。旧式二进制
  格式（`.doc`、`.xls`、`.ppt`）、启用宏的格式和 PDF 不受支持，
  退出码为 `2`。

`sendvet` 检查通过只表示上述检查均未触发，不保证文档不含任何敏感
信息——可见内容是你的责任，没有检查工具能知道你原本想分享什么。

## 安装

v0.1.18 预编译二进制在
[GitHub Releases](https://github.com/xiaoyuzhou21/sendvet/releases/tag/v0.1.18)：

| 平台 | 下载 |
| --- | --- |
| Linux x86_64 | [sendvet-v0.1.18-linux-x86_64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-linux-x86_64.tar.gz) |
| Linux arm64 | [sendvet-v0.1.18-linux-arm64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-linux-arm64.tar.gz) |
| macOS arm64（Apple Silicon） | [sendvet-v0.1.18-macos-arm64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-macos-arm64.tar.gz) |
| macOS x86_64（Intel） | [sendvet-v0.1.18-macos-x86_64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-macos-x86_64.tar.gz) |
| Windows x86_64 | [sendvet-v0.1.18-windows-x86_64.zip](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-windows-x86_64.zip)（含 `sendvet.exe`） |
| 离线演示页 | [sendvet-demo.html](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-demo.html) |
| 校验和 | [SHA256SUMS.txt](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/SHA256SUMS.txt)（覆盖以上全部资产） |

每个压缩包含 `sendvet` 二进制（Windows 为 `sendvet.exe`）和 MIT
`LICENSE`。Linux/macOS：`tar -xzf sendvet-v0.1.18-<平台>.tar.gz` 后运行
`./sendvet-v0.1.18-<平台>/sendvet check <文件>`；Windows 解压后运行
`sendvet.exe check <文件>`。下载校验：
`sha256sum -c SHA256SUMS.txt`（macOS 用 `shasum -a 256 -c SHA256SUMS.txt`）。
二进制未做代码签名：macOS 可能隔离下载文件（被 Gatekeeper 拦时用
`xattr -d com.apple.quarantine ./sendvet` 清除），Windows SmartScreen
首次运行可能提示。

也可从源码构建（需要 Rust 工具链）：

```console
$ git clone https://github.com/xiaoyuzhou21/sendvet
$ cd sendvet
$ cargo build --release
$ ./target/release/sendvet check <file>
```

也可以从 [crates.io](https://crates.io/crates/sendvet) 装：`cargo install sendvet`。

- 二进制体积：约 416 KiB（release stripped；v0.1.10 Linux x86_64 资产 426,296 字节，2026-12-27 实测）
- 测试：60 个单元测试全绿（2026-12-28）；每个发布平台还会在原生 runner 上跑测试加冒烟检查
- 性能：本地检查自带样例远低于 1 秒

## 同系列工具

一组小而专、agent 友好的检查工具：

- [pipefit](https://github.com/xiaoyuzhou21/pipefit) —— 给 CLI 的
  agent 友好程度打分。
- [unpackvet](https://github.com/xiaoyuzhou21/unpackvet) —— 解压前先体检
  ZIP/TAR：路径穿越、解压炸弹、GBK 中文乱码。
- [enclofit](https://github.com/xiaoyuzhou21/enclofit) —— 参数化电子外壳
  生成器：JSON 进，单流形 STL 底盒+上盖与验收报告出。
- [allowvet](https://github.com/xiaoyuzhou21/allowvet) —— 跨 agent 放行
  规则审计：24 条危险动作语料模拟 Claude Code / Codex / Cursor 三家
  权限规则，判定差异与爆炸半径一并算清。

`sendvet` 把同样的思路用在流程的另一端：**发送** Office 文件之前先体检。

## 参与贡献

欢迎 bug 报告、合成测试样本和新检查项——见
[CONTRIBUTING.md](CONTRIBUTING.md)，其中有 good first issue 清单。
请勿把真实的机密文档附在 issue 或 PR 里；安全问题报告方式见
[SECURITY.md](SECURITY.md)。

## 许可证

MIT——见 [LICENSE](LICENSE)。
