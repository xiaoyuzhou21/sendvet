**🌐 语言 / Language：[简体中文](README.zh-CN.md) | English**

# sendvet

> 🧭 **One entry point**: this tool is now collected under
> [guardvet 守验](https://github.com/xiaoyuzhou21/guardvet) (one binary + one MCP server +
> one routing Skill, with the full tool index and install guide).
> This repo stays and remains usable; maintenance is now a slower weekly pass —
> bug fixes and real-world reports still welcome. Main line:
> [pipefit](https://github.com/xiaoyuzhou21/pipefit) · Featured:
> [unpackvet](https://github.com/xiaoyuzhou21/unpackvet).

> 🛠️ **维护模式**：本项目仍可用，欢迎提 issue；后续只修真 bug 与安全问题，不再加新功能。
> **Maintenance mode:** still usable and issues are welcome; only real bug and security fixes from here, no new features.

**Before you send that Office file, check what is still hiding inside it.**

[![CI](https://img.shields.io/github/actions/workflow/status/xiaoyuzhou21/sendvet/ci.yml?branch=main&label=CI)](https://github.com/xiaoyuzhou21/sendvet/actions)
[![Release](https://img.shields.io/github/v/release/xiaoyuzhou21/sendvet)](https://github.com/xiaoyuzhou21/sendvet/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**~416 KiB · read-only, never modifies your file · docx/xlsx/pptx · JSON + exit codes for agents/CI.** Install: grab a [release binary](https://github.com/xiaoyuzhou21/sendvet/releases) (Linux/macOS/Windows), or `git clone https://github.com/xiaoyuzhou21/sendvet && cd sendvet && cargo build --release`

`sendvet` is a small, read-only Rust CLI that inspects `.docx`, `.xlsx`, and
`.pptx` files for content you might not mean to share: hidden or `veryHidden`
sheets, hidden rows and columns, unaccepted revisions, comments (incl.
threaded), comment-author identities, hidden slides, speaker notes, pivot
caches, external links that point at local paths,
macros, embedded objects, ActiveX controls, custom XML, custom document
properties, slicer/timeline caches, Word document variables,
Excel revision logs, Word glossary/building blocks, printer settings,
digital signatures, PowerPoint custom tags, Word mail-merge data sources
(incl. embedded passwords), chart data caches, embedded fonts, custom UI
parts, Excel file-sharing identity, Word field codes fetching external or
local content (incl. DDE), Office add-ins (webextensions), protection
password hashes, author/company metadata, hidden text, hidden shapes,
hyperlink tooltips/screen tips, external-link cached values, and
embedded SVG images carrying metadata, external references or script.

It reports **what kind of thing was found, how many, and where** — by default
it never echoes the sensitive values themselves (no comment text, no note
text, no author names, no local paths). It never modifies your file.

```console
$ sendvet check quarterly-report.xlsx
$ sendvet check proposal.docx --json
$ sendvet check deck.pptx --fail-on warn
```

Exit codes are designed for scripts, CI, and AI agents:

| Exit code | Meaning |
| --- | --- |
| `0` | No finding at or above the `--fail-on` threshold (default: `high`) |
| `1` | At least one finding at or above the threshold — do not send yet |
| `2` | Usage error or unsupported file |


**No command line?** Grab the [desktop app](https://github.com/xiaoyuzhou21/sendvet/releases/tag/app-v0.1.13): drop an Office file in for a leak check (macOS .dmg for both archs / Windows setup.exe / Linux .deb + AppImage, unsigned — see release notes for first-open steps). The tar.gz/zip below is the CLI build for terminals and AI agents.

## Install (one line / let your AI do it / manual)

macOS / Linux, one line (detects OS/arch, verifies SHA256, installs to `~/.local/bin`, no sudo):

```sh
curl -fsSL https://raw.githubusercontent.com/xiaoyuzhou21/sendvet/main/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/xiaoyuzhou21/sendvet/main/install.ps1 | iex
```

> Wary of `curl | sh`? Fair. The script is short — read [install.sh](install.sh) first, or grab the package for your OS from [Releases](https://github.com/xiaoyuzhou21/sendvet/releases) and check it against `SHA256SUMS.txt`. Verify with `sendvet --version`.

**Let your AI install it** — paste this one sentence to your AI agent:

> Please install sendvet for me: download the build for my OS from the latest Release at https://github.com/xiaoyuzhou21/sendvet, verify its SHA256, put it on my PATH, run `sendvet --version` to verify, then tell me how to use it (in one line: check an Office file for leaks before sending: `sendvet <file.docx>`).

With a Rust toolchain, install from [crates.io](https://crates.io/crates/sendvet): `cargo install sendvet`

## Why not just use mat2 or Document Inspector?

Both are good tools; they solve adjacent problems.

| | mat2 | Microsoft Document Inspector | sendvet |
| --- | --- | --- | --- |
| Main job | **Clean** metadata from many file types | **Inspect and remove** hidden data inside Office apps | **Check** an Office file before sending |
| Modifies the file | Yes — that is the point | Yes, when you remove items | Never — strictly read-only |
| Interface | CLI | GUI, one document at a time | CLI with `--json` and exit codes |
| Scope | Metadata across many formats | Office hidden data and personal info | Office hidden content, revisions, caches, links, macros, embeds, metadata |
| Fits an automated pre-send gate | Possible, but it changes the file | No machine-readable output | Yes — JSON report + `0`/`1`/`2` exit codes |

In short: use Document Inspector or mat2 when you want to **remove** things.
Use `sendvet` when you want a fast, scriptable **yes/no answer** to "is there
anything in here I didn't mean to send?" — and then decide yourself what to
do about it. `sendvet` does not clean, repair, or rewrite files, it is not an
antivirus, and it does not inspect PDFs.

## What it checks

| Check | Formats | Default severity |
| --- | --- | --- |
| `veryHidden` worksheets | xlsx | critical |
| Hidden worksheets | xlsx | high |
| Hidden rows / hidden columns | xlsx | high |
| Unaccepted revisions (insertions/deletions/moves, incl. headers/footers/footnotes) | docx | high |
| Comments (incl. modern threaded comments) | docx, xlsx, pptx | high |
| Comment-author identities (`people`/`persons`/`commentAuthors`) | docx, xlsx, pptx | warn |
| Hidden slides | pptx | high |
| Speaker notes | pptx | high |
| Pivot caches (cached source data) | xlsx | critical |
| External links to local paths | docx, xlsx, pptx | critical |
| External data connections (`connections.xml`); embedded password / local path | xlsx | high / critical |
| Defined names pointing at hidden sheets | xlsx | high |
| Hidden defined names | xlsx | warn |
| Macro project (`vbaProject`) | docx, xlsx, pptx | critical |
| Embedded objects | docx, xlsx, pptx | critical |
| Custom XML parts | docx, xlsx, pptx | high |
| Custom document properties (`docProps/custom.xml`) | docx, xlsx, pptx | warn |
| Author / company / subject / category metadata | docx, xlsx, pptx | warn |
| Hidden text (incl. headers/footers/footnotes) | docx | warn |
| ActiveX controls | docx, xlsx, pptx | critical |
| Slicer / timeline caches (cached item lists) | xlsx | warn |
| Document variables (`w:docVars`) | docx | warn |
| Excel revision logs (old values, editor names) | xlsx | high |
| Glossary / building blocks (stored AutoText) | docx | high |
| Printer settings (printer names / network paths) | docx, xlsx, pptx | warn |
| Digital signatures (signer identity) | docx, xlsx, pptx | warn |
| Custom tags (`ppt/tags/`) | pptx | warn |
| Mail-merge data source (`w:mailMerge`); embedded password | docx | high / critical |
| Chart data caches (exact plotted values) | xlsx, pptx | warn |
| Embedded fonts (`fonts/*.fntdata`, `*.odttf`) | docx, pptx | warn |
| Custom UI parts (`customUI/`) | docx, xlsx, pptx | warn |
| File-sharing identity (`fileSharing`) | xlsx | warn |
| Field codes fetching external content (`INCLUDETEXT`/`LINK`/`DATABASE`); local path / DDE | docx | high / critical |
| Office add-ins (`webextensions/`) | docx, xlsx, pptx | warn |
| Protection password hashes (sheet/workbook/document/presentation) | docx, xlsx, pptx | warn |
| Workbook absolute path (`absPath` save-from folder); local path | xlsx | warn / high |
| Unused shared strings (text deleted from every sheet, still in the string table) | xlsx | high |
| Orphaned content parts (deleted slide/sheet/notes/header/chart still in the package) | docx, xlsx, pptx | high |
| Embedded data model (`xl/model/`, Power Pivot full dataset) | xlsx | critical |
| Query tables (`xl/queryTables/`, external query definitions) | xlsx | high |
| Cropped images (`a:srcRect`; full original still in the file) | docx, xlsx, pptx | warn |
| Alternative text (`descr` on pictures/shapes, invisible in normal view) | docx, xlsx, pptx | warn |
| Data-validation input messages / error alerts (text shown on cell select) | xlsx | warn |
| Hidden sheet names listed in metadata (`TitlesOfParts` in `app.xml`) | xlsx | warn |
| Embedded-image EXIF/XMP or comment/text-chunk metadata (device/author/timestamps/notes); GPS location | docx, xlsx, pptx | warn / high |
| Hidden shapes (`cNvPr`/`docPr` `hidden="1"` on slides/drawings/document) | docx, xlsx, pptx | high |
| Hyperlink tooltips / screen tips (hover-only text) | docx, xlsx, pptx | warn |
| External-link cached values (source-workbook cells in `xl/externalLinks/`) | xlsx | warn |
| Formulas reaching outside the workbook (DDE, `WEBSERVICE`/`RTD` fetching, `HYPERLINK` to a local path) | xlsx | high / critical |
| Embedded SVG images (`media/*.svg`): metadata/title/description/comments or editor file name; external web/local references; script/event handlers | docx, xlsx, pptx | warn / high / high |

Severities are defaults for triage, not a verdict on your document: a hidden
sheet may be intentional, and speaker notes may be exactly what you want to
share. `sendvet` surfaces them so the decision is yours, made on purpose.

## Usage

```console
sendvet check <file.docx|file.xlsx|file.pptx> [--json] [--fail-on warn|high|critical] [--lang en|zh]
sendvet mcp [--lang en|zh]   # MCP server over stdio (tool: check_office_file)
```

- `--json` — emit a machine-readable report instead of human-readable text.
- `--fail-on warn|high|critical` — lowest severity that makes the exit code
  `1`. The default is `high`, so warnings are reported but do not fail the
  check. Use `--fail-on warn` for a strict pre-send gate, or
  `--fail-on critical` to only block on the most serious findings.
- `--lang en|zh` — interface language for help, the human-readable report
  and errors; may appear anywhere (including next to `--help`). Default:
  follow the locale (`LC_ALL` > `LC_MESSAGES` > `LANG`; a value containing
  `zh` means Chinese, otherwise English). JSON field names stay English;
  reports always carry both `message`/`fix` and `message_zh`/`fix_zh`.

### Example (real output, bundled example)

```console
$ sendvet check examples/evil-quote.xlsx
sendvet check examples/evil-quote.xlsx (xlsx, 7 parts)
✗ [critical] EXTERNAL_LOCAL_PATH ×1 — external link(s) point at a local file path; your folder/user name can leak
✗ [critical] PIVOT_CACHE ×1 — PivotTable cache records present; source rows may still be inside even if the source sheet was deleted
✗ [critical] VERY_HIDDEN_SHEET ×1 — veryHidden worksheet(s); invisible in the UI but fully readable by recipients
✗ [high] COMMENTS ×1 — comment part(s) present (incl. threaded comments); review comments travel with the file
✗ [high] HIDDEN_ROWS_COLS ×2 — 1 hidden row(s) and 1 hidden column(s); values still travel
✗ [high] HIDDEN_SHEET ×1 — hidden worksheet(s) present
! [warn] METADATA ×1 — document metadata present (author); values not shown
verdict: do-not-send
```

Note what is *not* in that output: comment text, hidden sheet contents, the
local path, or the author's name. Findings carry type, count, and location
only. (Fix suggestions are printed under each finding; trimmed here.)

### JSON report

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

### In scripts and agent workflows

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

An agent skill for driving `sendvet` is included at
[`skills/sendvet/SKILL.md`](skills/sendvet/SKILL.md).
### MCP server (Claude Code / Cursor / any MCP client)

`sendvet mcp` serves the same check over stdio as an MCP tool,
`check_office_file` (required argument: `path`). It returns exactly the
`check --json` report — read `verdict` (`clean` / `review` /
`do-not-send`; on `do-not-send`, stop and ask the user). A file that
cannot be checked at all comes back as `isError`. Read-only, sensitive
values never echoed, same as the CLI. Tool descriptions are bilingual
(Chinese first by default, English first with `sendvet mcp --lang en`).

One-line setup: `cargo install sendvet`, then add this to your MCP
client config (Claude Code `.mcp.json`, Cursor `~/.cursor/mcp.json`, …):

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

Or let your AI do it — paste one sentence: "Please install sendvet
(`cargo install sendvet`) and register it as an MCP server named
sendvet with command `sendvet` and args `["mcp"]`, then check my Office
files with `check_office_file` before sending them."


## Privacy and safety model

- **Read-only.** `sendvet` opens the file and reads it. It does not modify,
  clean, repair, or re-save anything, and it makes no network requests.
- **No echo by default.** Reports contain finding types, counts, and
  structural locations — not comment/note/hidden-text content, not author or
  company names, not local file paths found in external links.
- **Not an antivirus.** A macro finding means "a macro project is present",
  not "this file is malicious". `sendvet` makes no malware judgement.
- **Not a cleaner.** If it finds something, removing it is up to you (for
  example with Document Inspector) — then re-run `sendvet` to confirm.
- **Office Open XML only.** `.docx`, `.xlsx`, `.pptx`. Legacy binary formats
  (`.doc`, `.xls`, `.ppt`), macro-enabled formats, and PDFs are unsupported
  and exit with code `2`.

A clean `sendvet` result means none of the checks above fired. It is not a
guarantee that a document contains nothing sensitive — visible content is
your responsibility, and no checker can know what you meant to share.

## Install

Prebuilt binaries for v0.1.18 are on
[GitHub Releases](https://github.com/xiaoyuzhou21/sendvet/releases/tag/v0.1.18):

| Platform | Download |
| --- | --- |
| Linux x86_64 | [sendvet-v0.1.18-linux-x86_64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-linux-x86_64.tar.gz) |
| Linux arm64 | [sendvet-v0.1.18-linux-arm64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-linux-arm64.tar.gz) |
| macOS arm64 (Apple Silicon) | [sendvet-v0.1.18-macos-arm64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-macos-arm64.tar.gz) |
| macOS x86_64 (Intel) | [sendvet-v0.1.18-macos-x86_64.tar.gz](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-macos-x86_64.tar.gz) |
| Windows x86_64 | [sendvet-v0.1.18-windows-x86_64.zip](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-v0.1.18-windows-x86_64.zip) (contains `sendvet.exe`) |
| Offline demo page | [sendvet-demo.html](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/sendvet-demo.html) |
| Checksums | [SHA256SUMS.txt](https://github.com/xiaoyuzhou21/sendvet/releases/download/v0.1.18/SHA256SUMS.txt) (covers all assets above) |

Each archive contains the `sendvet` binary (`sendvet.exe` on Windows) and the
MIT `LICENSE`. On Linux/macOS: `tar -xzf sendvet-v0.1.18-<platform>.tar.gz`,
then run `./sendvet-v0.1.18-<platform>/sendvet check <file>`. On Windows, unzip
and run `sendvet.exe check <file>`. Verify downloads with
`sha256sum -c SHA256SUMS.txt` (macOS: `shasum -a 256 -c SHA256SUMS.txt`).
Binaries are not code-signed: macOS may quarantine the download (clear it
with `xattr -d com.apple.quarantine ./sendvet` if Gatekeeper blocks it) and
Windows SmartScreen may warn on first run.

Or build from source (requires a Rust toolchain):

```console
$ git clone https://github.com/xiaoyuzhou21/sendvet
$ cd sendvet
$ cargo build --release
$ ./target/release/sendvet check <file>
```

Or install from [crates.io](https://crates.io/crates/sendvet): `cargo install sendvet`.

- Binary size: roughly 416 KiB (stripped release build; 426,296 bytes, the v0.1.10 Linux x86_64 asset, measured 2026-12-27)
- Tests: 60 unit tests, all passing (2026-12-28); each release platform also runs them plus a smoke check on a native runner
- Performance: checks the bundled examples in well under a second locally

## Related tools

Part of a small family of single-purpose, agent-friendly checkers:

- [pipefit](https://github.com/xiaoyuzhou21/pipefit) — score how
  agent-friendly a CLI is.
- [unpackvet](https://github.com/xiaoyuzhou21/unpackvet) — vet a ZIP/TAR
  archive before you extract it: path traversal, zip bombs, GBK filename
  mojibake.
- [enclofit](https://github.com/xiaoyuzhou21/enclofit) — parametric
  electronics enclosure generator: JSON in, single-manifold STL base + lid
  and an acceptance report out.
- [allowvet](https://github.com/xiaoyuzhou21/allowvet) — cross-agent
  allowlist audit: simulate 24 dangerous commands against Claude Code /
  Codex / Cursor permission rules and score the blast radius.

`sendvet` applies the same idea at the other end of the workflow: vet an
Office file before *sending* it.

## Contributing

Bug reports, synthetic test fixtures, and new checks are welcome — see
[CONTRIBUTING.md](CONTRIBUTING.md), including a list of good first issues.
Please never attach real confidential documents to issues or pull requests;
see [SECURITY.md](SECURITY.md) for reporting security problems.

## License

MIT — see [LICENSE](LICENSE).
