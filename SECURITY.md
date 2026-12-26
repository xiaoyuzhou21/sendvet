# Security Policy

`sendvet` exists to stop accidental leaks, so its own security and privacy
behaviour is part of the product. This policy covers how to report problems
and what guarantees the tool aims to keep.

## Reporting a vulnerability

Please report security issues privately through GitHub's private
vulnerability reporting for this repository
(<https://github.com/xiaoyuzhou21/sendvet/security/advisories/new>), rather
than opening a public issue.

**Never attach a real confidential document** to a report — public or
private. If a bug needs a sample file, create a minimal synthetic one with
invented names, text, and paths that reproduces the problem. If you cannot
reproduce it synthetically, describe the structure (format, package parts,
elements involved) without sharing the file, and we will work from there.

Please include, where possible:

- the `sendvet` version or commit;
- the file format (docx/xlsx/pptx) and the command you ran;
- what happened vs. what you expected, including the exit code;
- a synthetic reproducer, if you have one.

You can expect an acknowledgement and, once a fix is ready, a coordinated
disclosure with credit unless you prefer otherwise. This is a small personal project; reports are handled on a best-effort basis.

## Supported versions

| Version | Supported |
| --- | --- |
| Latest release | Yes |
| Older releases | No |

## Security and privacy guarantees

These are invariants; a violation of any of them is a security bug, and we
want to hear about it:

1. **Read-only.** Checking a file never modifies it and never writes to disk
   elsewhere.
2. **No echo of sensitive values.** Human and JSON reports contain finding
   types, counts, and structural locations only. Comment text, speaker-note
   text, hidden text, author/company names, and local paths from external
   links must never appear in output, error messages, or logs.
3. **No network access.** `sendvet` makes no network requests of any kind.
4. **No execution of embedded content.** Macros, embedded objects, and
   external links are detected structurally; nothing inside the checked file
   is ever executed, rendered, or fetched.
5. **Safe on hostile input.** Malformed or crafted Office files (broken ZIP
   structure, oversized or deeply nested parts, entity-expansion tricks in
   XML) should produce exit code `2` or a clean error — never a crash that
   leaks data, unbounded memory/CPU use, or a misleading "clear" result.

## Out of scope

- `sendvet` is not an antivirus and does not judge whether a file is
  malicious; "a macro is present" is a finding, not a malware verdict.
- `sendvet` does not clean or repair files, so it cannot be used to sanitise
  a document by itself.
- A clean result means none of the documented checks fired. It is not a
  guarantee that a document contains nothing sensitive, and it says nothing
  about the visible content of the file.
- PDFs and legacy binary Office formats (`.doc`, `.xls`, `.ppt`) are not
  inspected; they exit with code `2` rather than reporting "clear".
