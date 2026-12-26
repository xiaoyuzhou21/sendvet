# Changelog

All notable changes to `sendvet` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

## [0.1.0] - 2026-12-26

Initial release. Linux x86_64 binary 357,000 bytes (stripped); 8 unit tests passing.
