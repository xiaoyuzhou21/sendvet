# Changelog

All notable changes to `sendvet` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.18] - 2026-12-28

### Added

- MCP stdio server mode: `sendvet mcp [--lang zh|en]` speaks
  newline-delimited JSON-RPC 2.0 (`initialize` with protocol-version
  negotiation across 2024-11-05…2025-11-25, `ping`, `tools/list`,
  `tools/call`) and exposes one read-only tool, `check_office_file`
  (required `path`), returning exactly the `check --json` report as
  text content plus `structuredContent`. Findings are a successful
  result — read `verdict`; only a file that cannot be checked at all
  is `isError`, and no input crashes the server. Tool descriptions are
  bilingual, Chinese first by default and English first with
  `--lang en`. Sensitive values are never echoed, same as the CLI.
  One-line client setup: `cargo install sendvet`, then register
  command `sendvet` with args `["mcp"]` (Claude Code / Cursor config
  in both READMEs).
- 7 new unit tests (60 total): MCP handshake/version negotiation,
  `tools/list`, `isError` paths, and a canary test proving embedded
  passwords/author names never reach the MCP response and that every
  response stays a single NDJSON line.

## [0.1.17] - 2026-12-28

### Added

- Embedded-SVG check (`media/*.svg`): Office stores SVG pictures as
  plain XML, so the editor's original file travels verbatim and was
  previously not read at all. Non-rendering carriers — `<metadata>` /
  `<title>` / `<desc>` / `<foreignObject>`, XML comments (editor
  generator stamps) and the original editor file name
  (`sodipodi:docname`) — are `warn`; references outside the package
  (`href` / `xlink:href`, CSS `url()` / `@import` to web or local
  files) and `<script>` / event handlers (inert in Office, live when
  the extracted SVG is opened in a browser) are `high`. Internal
  fragments (`#id`), `data:` URIs, empty elements and whitespace-only
  comments stay quiet. Count only; text, names and targets are never
  shown.
- 2 new unit tests (53 total), including canary tests proving SVG
  metadata, file names, reference targets and script never reach the
  report, and that self-contained SVGs do not false-positive.

## [0.1.16] - 2026-12-28

### Changed

- 界面中文化 / bilingual interface, Chinese first where a surface has a
  default: `--lang zh|en` is honoured anywhere (including next to
  `--help` and on error paths) and otherwise the locale decides
  (`LC_ALL` > `LC_MESSAGES` > `LANG`, first non-empty value containing
  `zh` means Chinese). Help, the human report and all error messages
  are fully bilingual; every check code already carried a Chinese
  message and fix suggestion, now also with Chinese severity labels
  （警告 / 高 / 严重）, verdict （通过 / 需复核 / 不要发送） and metadata
  field names. JSON field names and severity/verdict values stay
  English, findings still carry both `message`/`fix` and
  `message_zh`/`fix_zh`, and sensitive values are still never echoed
  in either language.
- Demo page: Chinese by default with an English toggle (samples,
  report and JSON demo included). Release title/notes and the README
  language line are bilingual, Chinese first.
- 6 new unit tests (51 total): locale precedence, `--lang` in any
  position, bilingual help/report/errors, stable JSON keys, and
  canary values absent from both languages and the JSON report.

## [0.1.15] - 2026-12-28

### Added

- External-formula check (worksheet `<f>` bodies and defined-name
  formulas): DDE references (`server|'topic'!item`, `critical`) talk
  to another application and can prompt recipients; `WEBSERVICE()` /
  `RTD()` (`high`) fetch remote data on recalc; `HYPERLINK()` to a
  local path (`critical`) leaks the folder/user name. None of these
  create a `.rels` entry, so the external-link check never saw them.
  String literals are stripped before the DDE/function scan, so text
  that merely mentions `WEBSERVICE(` or `|'`, web/internal hyperlinks
  and user-defined lookalike functions stay quiet. Count only;
  formula targets are never shown.
- 2 new unit tests (45 total), including canary tests proving DDE
  commands, fetch URLs and local paths never reach the report.

## [0.1.14] - 2026-12-28

### Added

- Embedded-image comment/text check, extending the v0.1.12 image
  metadata check beyond EXIF/XMP: JPEG COM segments, PNG text chunks
  (`tEXt`/`iTXt`/`zTXt` — Author/Comment/Title and unregistered
  keywords alike) and GIF comment/plain-text/XMP extensions are
  free text that never renders, so notes ride along invisibly.
  GIF media parts are now read at all. A lone PNG `Software` chunk
  (editor name on chart/screenshot exports), empty/whitespace-only
  values and the animated-GIF `NETSCAPE2.0` looping extension stay
  quiet. Count only; comment and chunk values are never shown.
- 2 new unit tests (43 total), including canary tests proving JPEG
  and GIF comment text never reaches the report, and that benign
  editor/looping markers do not false-positive.

## [0.1.13] - 2026-12-28

### Added

- Hidden-shape check (`cNvPr`/`docPr` `hidden="1"` on slides, worksheet
  drawings, and Word body/header/footer drawings, `high`): the shape
  is invisible on screen, but its text and pictures travel with the
  file and any recipient can unhide it. Masters/layouts/themes are
  excluded so template placeholder furniture does not false-positive.
  Count only; shape names and text are never shown.
- Hyperlink tooltip / screen-tip check (`w:tooltip`, DrawingML and
  Excel `tooltip=`, `warn`): hover-only text never shows in normal
  view or print, so internal notes can ride along unnoticed. Count
  only; text is never shown.
- External-link cached-values check (`xl/externalLinks/` `<sheetData>`,
  `warn`): Excel caches last-seen cell values from the source
  workbook, including cells no surviving formula references; breaking
  the link or deleting formulas does not purge the cache. Cached-cell
  count only; values are never shown.
- 2 new unit tests (41 total), including canary tests proving hidden
  shape names, tooltip text and cached values never reach the report,
  and that visible shapes, empty tooltips and hidden master furniture
  do not false-positive.

## [0.1.12] - 2026-12-28

### Added

- Embedded-image metadata check (`media/` JPEG/PNG/TIFF/WebP, `warn`;
  GPS location `high`): Office keeps the original photo bytes, so
  EXIF/XMP device, author and timestamp data — and sometimes the exact
  shooting location — travels with the file even though nothing on
  screen shows it. Judged from container structure only (JPEG APP1/
  APP13, PNG `eXIf`/XMP text chunks, TIFF descriptive tags, WebP
  `EXIF`/`XMP ` chunks); a bare structural TIFF is not flagged, and no
  value, least of all coordinates, is ever shown. Image parts are read
  with a bounded 4 MiB head so huge photos stay cheap.
- 2 new unit tests (39 total), including canary tests proving image
  metadata values never reach the report, and that clean JFIF and
  structural-only TIFF images do not false-positive.

## [0.1.11] - 2026-12-27

### Added

- Alternative-text check (`descr="..."` on pictures/shapes, `warn`):
  invisible in normal view, but it travels with the file and often
  carries internal notes. Count only; text is never shown.
- Data-validation prompt check (`xl/worksheets/` `<dataValidation
  prompt/error/...>`, `warn`): input messages and error alerts only
  appear when a recipient selects the cell, so internal instructions
  can ride along unnoticed. Count only; text is never shown.
- Hidden sheet names in metadata check (`docProps/app.xml`
  `TitlesOfParts`, `warn`): Excel lists every worksheet title there,
  including hidden/veryHidden ones. The `HeadingPairs` worksheet
  count is compared with the visible sheet count (named ranges are
  not counted against it); names are never shown.
- 2 new unit tests (37 total), including canary tests proving alt
  text, validation prompts and hidden sheet names never reach the
  report, and that named ranges do not false-positive the metadata
  check.

## [0.1.10] - 2026-12-27

### Added

- Embedded data-model check (`xl/model/`, `critical`): a Power Pivot
  model carries the full imported dataset, including tables and rows
  no sheet shows; deleting visible sheets does not remove it.
- Query-table check (`xl/queryTables/`, `high`): external query
  definitions with cached field names. The connection check only
  reads `connections.xml`, so a query table could ride along
  unflagged. Query names are never shown.
- Cropped-image check (`a:srcRect`, `warn`): cropping only changes
  the display rectangle — the full original image part still travels
  with the file, so the cropped-out region is one unzip away. Only
  pictures with a nonzero crop count; crop values are never shown.
- 2 new unit tests (35 total), including canary tests proving query
  names and crop values never reach the report.

## [0.1.9] - 2026-12-27

### Added

- Workbook absolute-path check (`xl/workbook.xml` `<absPath url="...">`):
  Excel records the folder the workbook was last saved from. A local path
  (drive/UNC/`file:`/`/Users/`/`/home/`) is `high` — folder/user name
  leak; a site/intranet path is `warn`. The value is never shown.
- Unused shared-strings check (`xl/sharedStrings.xml`, `high`): text
  deleted from every sheet can still sit in the string table. A string
  counts as used only when a worksheet cell (`t="s"`) references its
  index; empty strings are ignored, and the check is skipped if the
  string table or any worksheet looks truncated. Values are never shown.
- Orphaned content-parts check (`high`): a slide / worksheet / notes
  slide / header / footer / chart part that no relationship points at is
  invisible in the app but its full content still travels with the
  package. A category guard avoids false positives on minimal packages
  that omit relationships for a whole category. Part names and contents
  are never shown.
- 3 new unit tests (33 total), including canary tests proving the
  absolute path, deleted strings, and orphaned slide text never reach
  the report.

## [0.1.8] - 2026-12-27

### Added

- Word field-code check (`word/*.xml` `w:instrText` / `w:fldSimple`):
  `INCLUDETEXT`/`INCLUDEPICTURE`/`LINK`/`DATABASE` fields fetch external
  content on update and their targets live in the instruction text, not
  in `.rels`, so the external-link check never saw them (`high`, or
  `critical` when the target is a local path). `DDE`/`DDEAUTO` fields are
  `critical`. A web `HYPERLINK` field and ordinary fields (PAGE, TOC)
  are not findings; targets are never shown.
- Office add-in check (`webextensions/`, `warn`): embedded task-pane
  add-ins carry their store id and source location and may load remote
  content on open. Values are never shown.
- Protection password-hash check (`warn`): sheet/workbook/document/
  presentation protection is not encryption — the password hash travels
  with the file and can be cracked or stripped. A password-free
  protection shell is not a finding; hashes are never shown.
- 3 new unit tests (30 total), including canary tests proving field
  targets, add-in sources, and protection hashes never reach the report,
  and that `https://` is not misread as a local drive path.

## [0.1.7] - 2026-12-27

### Added

- Word mail-merge data-source check (`word/settings.xml` `<w:mailMerge>`,
  `high`): the source file path and query travel with the main document.
  A connection string that appears to embed a password escalates to
  `critical` (`MAIL_MERGE_CREDENTIAL`). A `mailMerge` element with no
  source attached is not a finding; values are never shown.
- Chart data-cache check (`*/charts/*.xml` num/str caches, `warn`): exact
  plotted values, including hidden categories and numbers behind rounded
  labels, travel with the file even if the source sheet is deleted.
  Cached values are never shown.
- Embedded-font check (`*/fonts/*.fntdata`, `*.odttf`, `warn`): the font
  files themselves travel with the document; check the licence allows
  redistribution.
- Custom UI check (`customUI/*.xml`, `warn`): ribbon/toolbar labels and
  macro callback names written by add-ins or templates; values not shown.
- Excel file-sharing identity check (`xl/workbook.xml` `<fileSharing>`,
  `warn`): the name of who reserved the workbook travels with the file.
  An anonymous sharing shell is not a finding; the name is never shown.
- 3 new unit tests (27 total), including canary tests proving mail-merge
  paths/queries/passwords, chart values, UI labels, and the sharing name
  never reach the report.

## [0.1.6] - 2026-12-27

### Added

- Excel revision-log check (`xl/revisions/`, `high`): shared-workbook
  change history records old values and editor names, and turning sharing
  off does not always purge it. Contents are never shown.
- Word glossary/building-block check (`word/glossary/document.xml`,
  `high`): stored AutoText is invisible in the body, so old boilerplate
  can ride along unnoticed.
- Printer-settings check (`*/printerSettings/*.bin`, `warn`): binary
  settings carry printer names, sometimes network printer paths.
- Digital-signature check (`_xmlsignatures/`, `warn`): signer certificate
  identity travels with the file; a review prompt, since signing is often
  intentional.
- PowerPoint custom-tag check (`ppt/tags/`, `warn`): invisible name/value
  pairs written by add-ins and templates; neither names nor values are
  echoed.
- 2 new unit tests (24 total), including canary tests proving revision-log
  and tag contents never reach the report.

## [0.1.5] - 2026-12-27

### Added

- ActiveX control check (`word/xl/ppt activeX/`, `critical`): active
  content and its stored binary state travel with the file, and recipients
  may be prompted to enable it. Controls are counted once each (definition
  part, falling back to the `.bin` state part).
- Slicer/timeline cache check (`xl/slicerCaches/`, `xl/timelineCaches/`,
  `warn`): the cached item list can include values not currently shown, or
  from a source sheet that has since been hidden. Cached values are never
  shown. The visible slicer definition itself is not a finding.
- Word document-variable check (`word/settings.xml` `<w:docVars>`, `warn`):
  invisible name/value pairs set by templates, add-ins, or DLP tooling.
  Only the count is reported — neither names nor values are echoed.
- 3 new unit tests (22 total), including canary tests proving document
  variable names/values never reach the report.

## [0.1.4] - 2026-12-27

### Fixed

- Modern Excel threaded comments (`xl/threadedComments/threadedComment*.xml`)
  were silently missed: the comments check matched the lowercase string
  `comments`, and the threaded-comment part name is capitalised. Matching is
  now case-insensitive.

### Added

- Comment-author identity check (`word/people.xml`, `xl/persons/person.xml`,
  `ppt/commentAuthors.xml`, `warn`): reviewer names and account ids travel
  in these parts even after the comments themselves are deleted. Only the
  count is reported — names and ids are never echoed.
- 2 new unit tests (19 total), including canary tests proving comment text,
  reviewer names, and account ids never reach the report.

## [0.1.3] - 2026-12-27

### Added

- Custom document properties check (`docProps/custom.xml`, `warn`): the
  free-form name/value pairs set by templates, SharePoint, or DLP tooling
  were previously not inspected at all. Only the count is reported — names
  can leak as much as values, so neither is echoed. An empty `custom.xml`
  shell is not a finding.
- Metadata check now also covers subject, category, and description
  (`docProps/core.xml`) and hyperlink base (`docProps/app.xml`, often a
  local or intranet path), still as labels only. Self-closing elements and
  longer tags that merely share a prefix (`<CompanyName>`) no longer count
  as values.
- 2 new unit tests (17 total), including canary tests proving custom
  property names/values and metadata values never reach the report.

## [0.1.2] - 2026-12-27

### Fixed

- Tracked-changes and hidden-text checks now scan every `word/*.xml` part
  (headers, footers, footnotes, endnotes, glossary), not just
  `word/document.xml` — deleted text in a header or footnote was previously
  missed. Tracked moves (`w:moveFrom`/`w:moveTo`) are counted too. Field
  instructions (`w:instrText`) and hidden-style definitions in
  `word/styles.xml` are explicitly not counted. Finding `location` for these
  two checks is now `word/`. 2 new unit tests (15 total).

## [0.1.1] - 2026-12-27

### Added

- External data connection check (`xl/connections.xml`): plain connections
  are `high`; a connection string that appears to embed a password, or one
  pointing at a local file path, is `critical`. Values are never echoed.
  (Closes #2.)
- Defined-name checks: names pointing at hidden/`veryHidden` sheets are
  `high`; hidden defined names are `warn`. Sheet and defined names are
  never echoed. (Closes #1.)
- 5 new unit tests (13 total), including canary tests proving connection
  passwords, server/database names, and sheet names never reach the report.

## [0.1.0] - 2026-12-26

Initial release. Linux x86_64 binary 357,000 bytes (stripped); 8 unit tests passing.

### Added

- `sendvet check <file.docx|file.xlsx|file.pptx>` — read-only pre-send leak
  check for Office Open XML files.
- Checks for: `veryHidden` and hidden worksheets, hidden rows/columns,
  unaccepted revisions, comments, hidden slides, speaker notes, pivot
  caches, external links to local paths, macro projects (`vbaProject`),
  embedded objects, custom XML parts, author/company metadata, and hidden
  text.
- `--json` machine-readable report (finding type, count, and structural
  location only — sensitive values are never echoed).
- `--fail-on warn|high|critical` threshold (default `high`) with exit codes
  `0` (clear), `1` (findings at or above threshold), and `2` (usage error or
  unsupported file), for scripts, CI, and AI agents.
- Agent skill at `skills/sendvet/SKILL.md`.
- English and Simplified Chinese READMEs.
- Multi-platform release workflow (Linux x86_64/arm64, macOS arm64/x86_64,
  Windows x86_64), each built and smoke-tested on a native runner; v0.1.0
  assets backfilled without a version bump, with `SHA256SUMS.txt` covering
  all downloadable assets.

