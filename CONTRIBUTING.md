# Contributing to sendvet

Thanks for helping make "check before you send" a habit. Contributions of all
sizes are welcome: bug reports, synthetic test fixtures, documentation, and
new checks.

## Ground rules

These are product invariants, not preferences. A change that breaks one of
them will not be merged, however useful it looks:

1. **Read-only, always.** `sendvet` never modifies, cleans, repairs, or
   re-saves the file it checks, and never writes anywhere else either.
2. **No echo of sensitive values.** Reports contain finding type, count, and
   structural location only. Never print or log comment text, speaker-note
   text, hidden text, author/company names, or local paths found in external
   links — not in human output, not in JSON, not in error messages, not in
   debug output.
3. **No network.** Checking a file must work fully offline.
4. **Stable machine interface.** Exit codes (`0` clear / `1` findings at or
   above threshold / `2` usage or unsupported) and JSON field names / check
   ids are a contract for scripts and agents. Changing them needs discussion
   first and a CHANGELOG entry.
5. **Not an antivirus, not a cleaner.** Findings describe what is present,
   never whether it is malicious, and `sendvet` never removes anything.
6. **No real confidential documents — ever.** Test fixtures, issue
   attachments, and PR examples must be synthetic files created for the
   purpose, with invented names, text, and paths. If you found a bug with a
   real document, reproduce it with a synthetic one before sharing anything.

## Development setup

You need a stable Rust toolchain.

```console
$ git clone https://github.com/xiaoyuzhou21/sendvet
$ cd sendvet
$ cargo build
$ cargo test
$ cargo run -- check <file.docx|file.xlsx|file.pptx> [--json] [--fail-on warn|high|critical]
```

Before opening a pull request, please make sure these pass:

```console
$ cargo fmt --check
$ cargo clippy --all-targets -- -D warnings
$ cargo test
```

## Reporting bugs

Please include:

- the `sendvet` version or the commit you built from;
- the file format (docx/xlsx/pptx) and which application produced the file,
  if known;
- the exact command you ran, the exit code, and the output (redact anything
  sensitive — remember the output should not contain sensitive values, and if
  it does, that is itself a security bug: see [SECURITY.md](SECURITY.md));
- a minimal **synthetic** file that reproduces the problem, if you can make
  one.

False negatives ("sendvet missed X") and false positives ("sendvet flagged
something harmless") are both valuable reports. For a false negative, say
where the hidden content lives in the package (part name / element) if you
know it.

## Adding a check

A new check should come with:

1. A stable, kebab-case check id (e.g. `speaker-notes`) — ids are part of the
   JSON contract and do not get renamed casually.
2. A default severity (`warn` / `high` / `critical`) with a one-line
   justification: how likely is this to be an unintended leak, and how bad
   if it is?
3. Synthetic fixtures: at least one file that triggers the check and one
   similar file that must not trigger it.
4. A row in the checks table in both `README.md` and `README.zh-CN.md`.
5. A CHANGELOG entry under "Unreleased".

Keep checks structural: look at package parts, relationships, and XML
elements/attributes. Do not try to judge the *content* of text — and per
ground rule 2, never surface that content in a report.

## Good first issues

Small, self-contained tasks that are good entry points. If one of these is
already claimed in an issue, pick another; if none is filed yet, open an
issue saying you are taking it.

- [ ] Add a synthetic `.docx` fixture with unaccepted revisions plus a
      matching clean fixture, and a test asserting exit code `1` vs `0`.
- [ ] Add synthetic `.xlsx` fixtures for `veryHidden`, hidden, and visible
      sheets, covering the severity difference between them.
- [ ] Add a synthetic `.pptx` fixture with a hidden slide and speaker notes,
      and a test that the JSON report contains counts/locations but none of
      the note text.
- [ ] Test that `--fail-on warn` fails on a warn-only file while the default
      threshold passes it, and that `--fail-on critical` passes a high-only
      file.
- [ ] Test exit code `2` for: missing file, unsupported extension (`.pdf`,
      `.doc`), a directory passed as the file, and an unknown flag.
- [ ] Test that checking a file leaves it byte-for-byte unchanged
      (hash before/after) for all three formats.
- [ ] Add or improve `--help` text: one-line description per flag plus two
      usage examples.
- [ ] Document each check id in a table with the package part(s) it inspects
      (e.g. which XML part holds speaker notes), in both READMEs.
- [ ] Add a fixture with an external link to a local path and assert the
      report flags it without printing the path.
- [ ] Add a fixture with author/company metadata and assert the values never
      appear in human or JSON output.
- [ ] Proofread `README.zh-CN.md` against `README.md` and fix any drift in
      the checks table or exit-code table.
- [ ] Add shell-completion generation or a man page, if it can be done
      without new runtime dependencies (discuss in an issue first).

## Pull requests

- One logical change per PR; small is beautiful.
- Describe what changed, why, and how you tested it. Mention any effect on
  exit codes, JSON output, or severities explicitly.
- Update `CHANGELOG.md` under "Unreleased" for user-visible changes.
- Keep the dependency footprint small; justify any new dependency in the PR
  description.

## License

By contributing, you agree that your contributions will be licensed under the
MIT License (see [LICENSE](LICENSE)).
