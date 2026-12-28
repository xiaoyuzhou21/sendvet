//! sendvet — before you send that Office file, check what is still hiding inside.
//! Read-only. Never modifies the file, never echoes sensitive values.
#![forbid(unsafe_code)]

mod json;

use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_FILE: u64 = 200 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;
const MAX_PART_READ: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_READ: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Sev {
    Info,
    Warn,
    High,
    Critical,
}
impl Sev {
    fn as_str(&self) -> &'static str {
        match self {
            Sev::Info => "info",
            Sev::Warn => "warn",
            Sev::High => "high",
            Sev::Critical => "critical",
        }
    }
    fn parse(s: &str) -> Option<Sev> {
        match s {
            "info" => Some(Sev::Info),
            "warn" => Some(Sev::Warn),
            "high" => Some(Sev::High),
            "critical" => Some(Sev::Critical),
            _ => None,
        }
    }
    /// Human-report label; `as_str` stays the stable JSON value.
    /// Terminology follows the vet family: 警告 / 高 / 严重.
    fn label(&self, zh: bool) -> &'static str {
        if !zh {
            return self.as_str();
        }
        match self {
            Sev::Info => "提示",
            Sev::Warn => "警告",
            Sev::High => "高",
            Sev::Critical => "严重",
        }
    }
}

// ---------- interface language ----------
// Explicit `--lang zh|en` wins, wherever it appears (including next to
// `--help` or on an error path). Otherwise the locale decides:
// `LC_ALL` > `LC_MESSAGES` > `LANG`, first non-empty value; containing
// `zh` (any case) means Chinese, anything else English. JSON field
// names stay English either way; sensitive values are never echoed in
// either language.

fn parse_lang(value: &str) -> Option<bool> {
    let v = value.trim().to_ascii_lowercase();
    if v == "zh" || v.starts_with("zh-") || v.starts_with("zh_") {
        Some(true)
    } else if v == "en" || v.starts_with("en-") || v.starts_with("en_") {
        Some(false)
    } else {
        None
    }
}

fn locale_zh_from(get: impl Fn(&str) -> Option<String>) -> bool {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = get(name) {
            let value = value.trim();
            if !value.is_empty() {
                return value.to_ascii_lowercase().contains("zh");
            }
        }
    }
    false
}

fn locale_zh() -> bool {
    locale_zh_from(|name| std::env::var(name).ok())
}

/// Pull `--lang <v>` / `--lang=<v>` out of the argument list (any
/// position). Returns the explicit choice, if any, plus the remaining
/// arguments. Err(()) on a missing or unrecognised value.
fn extract_lang(args: &[String]) -> Result<(Option<bool>, Vec<String>), ()> {
    let mut explicit = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--lang" {
            let value = args.get(i + 1).ok_or(())?;
            explicit = Some(parse_lang(value).ok_or(())?);
            i += 2;
        } else if let Some(value) = a.strip_prefix("--lang=") {
            explicit = Some(parse_lang(value).ok_or(())?);
            i += 1;
        } else {
            rest.push(a.clone());
            i += 1;
        }
    }
    Ok((explicit, rest))
}

fn t<'a>(zh: bool, en: &'a str, zh_text: &'a str) -> &'a str {
    if zh {
        zh_text
    } else {
        en
    }
}

#[derive(Debug)]
struct Finding {
    sev: Sev,
    code: &'static str,
    count: usize,
    location: String,
    en: String,
    zh: String,
    fix_en: &'static str,
    fix_zh: &'static str,
}

#[allow(clippy::too_many_arguments)]
fn finding(
    sev: Sev,
    code: &'static str,
    count: usize,
    location: &str,
    en: String,
    zh: String,
    fix_en: &'static str,
    fix_zh: &'static str,
) -> Finding {
    Finding {
        sev,
        code,
        count,
        location: location.to_string(),
        en,
        zh,
        fix_en,
        fix_zh,
    }
}

// ---------- ZIP (read-only, central directory) ----------

struct Entry {
    name: String,
    method: u16,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
}

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}

fn parse_central(data: &[u8]) -> Result<Vec<Entry>, String> {
    if data.len() < 22 {
        return Err("file too small to be an OOXML (zip) package".into());
    }
    let scan = data.len().min(65_557);
    let start = data.len() - scan;
    let mut eocd = None;
    for i in (start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("not a zip/OOXML package (no end-of-central-directory)")?;
    let total = u16le(data, eocd + 10).ok_or("corrupt zip")? as usize;
    let cd_size = u32le(data, eocd + 12).ok_or("corrupt zip")? as usize;
    let cd_off = u32le(data, eocd + 16).ok_or("corrupt zip")? as usize;
    if total > MAX_ENTRIES {
        return Err(format!("too many parts ({total}), refusing"));
    }
    if cd_off.checked_add(cd_size).is_none_or(|e| e > data.len()) {
        return Err("corrupt zip (central directory out of bounds)".into());
    }
    let mut entries = Vec::new();
    let mut o = cd_off;
    for _ in 0..total {
        if data.get(o..o + 4) != Some(b"PK\x01\x02") {
            return Err("corrupt zip (bad central directory entry)".into());
        }
        let method = u16le(data, o + 10).ok_or("corrupt zip")?;
        let comp = u32le(data, o + 20).ok_or("corrupt zip")? as u64;
        let uncomp = u32le(data, o + 24).ok_or("corrupt zip")? as u64;
        let nlen = u16le(data, o + 28).ok_or("corrupt zip")? as usize;
        let elen = u16le(data, o + 30).ok_or("corrupt zip")? as usize;
        let clen = u16le(data, o + 32).ok_or("corrupt zip")? as usize;
        let local = u32le(data, o + 42).ok_or("corrupt zip")? as u64;
        let name_bytes = data
            .get(o + 46..o + 46 + nlen)
            .ok_or("corrupt zip (name out of bounds)")?;
        let name = String::from_utf8_lossy(name_bytes).replace('\\', "/");
        entries.push(Entry {
            name,
            method,
            comp_size: comp,
            uncomp_size: uncomp,
            local_offset: local,
        });
        o += 46 + nlen + elen + clen;
    }
    Ok(entries)
}

fn read_part(data: &[u8], e: &Entry) -> Result<Vec<u8>, String> {
    read_part_capped(data, e, MAX_PART_READ)
}

fn read_part_capped(data: &[u8], e: &Entry, limit: u64) -> Result<Vec<u8>, String> {
    let o = e.local_offset as usize;
    if data.get(o..o + 4) != Some(b"PK\x03\x04") {
        return Err(format!("corrupt zip (bad local header for {})", e.name));
    }
    let nlen = u16le(data, o + 26).ok_or("corrupt zip")? as usize;
    let elen = u16le(data, o + 28).ok_or("corrupt zip")? as usize;
    let start = o + 30 + nlen + elen;
    let end = start
        .checked_add(e.comp_size as usize)
        .filter(|&e2| e2 <= data.len())
        .ok_or("corrupt zip (part out of bounds)")?;
    let raw = &data[start..end];
    let cap = limit.min(MAX_PART_READ).min(e.uncomp_size.max(1));
    match e.method {
        0 => Ok(raw.iter().take(cap as usize).copied().collect()),
        8 => {
            let mut dec = flate2::read::DeflateDecoder::new(raw);
            let mut out = Vec::new();
            dec.by_ref()
                .take(cap + 1)
                .read_to_end(&mut out)
                .map_err(|err| format!("cannot inflate {}: {err}", e.name))?;
            Ok(out)
        }
        m => Err(format!("unsupported compression method {m} in {}", e.name)),
    }
}

fn is_text_part(name: &str) -> bool {
    name.ends_with(".xml") || name.ends_with(".rels") || name.ends_with(".vml")
}

fn is_image_part(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("/media/")
        && [
            ".jpg", ".jpeg", ".png", ".tif", ".tiff", ".webp", ".gif", ".svg",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Tag ids in a TIFF IFD0 block (the structure inside JPEG/PNG/WebP EXIF
/// and at the start of a TIFF file). Only tag ids are read; values are
/// never looked at, let alone reported.
fn tiff_ifd0_tags(tiff: &[u8]) -> Vec<u16> {
    let little = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Vec::new(),
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = [*tiff.get(o)?, *tiff.get(o + 1)?];
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = [
            *tiff.get(o)?,
            *tiff.get(o + 1)?,
            *tiff.get(o + 2)?,
            *tiff.get(o + 3)?,
        ];
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    if u16_at(2) != Some(42) {
        return Vec::new();
    }
    let Some(ifd) = u32_at(4).map(|v| v as usize) else {
        return Vec::new();
    };
    let Some(count) = u16_at(ifd).map(|v| v as usize) else {
        return Vec::new();
    };
    // A real IFD0 holds at most a few dozen entries; refuse absurd counts
    // rather than walking off into image data.
    if count > 512 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| u16_at(ifd + 2 + i * 12))
        .collect()
}

/// One GIF sub-block chain: where it ends, its first block (application
/// extensions identify themselves there), and whether any block — or any
/// block after the first (plain-text extensions put a header first) —
/// holds non-whitespace bytes. Block contents are never returned.
struct GifBlocks {
    next: usize,
    first: (usize, usize),
    any_text: bool,
    rest_text: bool,
}

fn gif_sub_blocks(bytes: &[u8], mut o: usize) -> Option<GifBlocks> {
    let mut first = (o, o);
    let (mut any_text, mut rest_text) = (false, false);
    let mut index = 0usize;
    loop {
        let size = *bytes.get(o)? as usize;
        o += 1;
        if size == 0 {
            return Some(GifBlocks {
                next: o,
                first,
                any_text,
                rest_text,
            });
        }
        let block = bytes.get(o..o + size)?;
        if index == 0 {
            first = (o, o + size);
        }
        if block.iter().any(|b| !b.is_ascii_whitespace()) {
            any_text = true;
            if index > 0 {
                rest_text = true;
            }
        }
        o += size;
        index += 1;
    }
}

/// (has camera/author metadata, has GPS) for one embedded image, judged
/// from its container structure only. Office keeps the original photo
/// bytes, so EXIF/XMP from the camera or editor — device, author,
/// timestamps, and sometimes the exact shooting location — travels with
/// the document even though nothing on screen shows it. The same goes
/// for the older free-text carriers: JPEG COM segments, PNG text
/// chunks and GIF comment/plain-text extensions.
fn image_metadata(bytes: &[u8]) -> (bool, bool) {
    const GPS_TAG: u16 = 0x8825;
    // TIFF descriptive tags: ImageDescription, Make, Model, Software,
    // DateTime, Artist, HostComputer, XP* (Windows title/author/...).
    const DESCRIPTIVE: [u16; 12] = [
        0x010E, 0x010F, 0x0110, 0x0131, 0x0132, 0x013B, 0x013C, 0x9C9B, 0x9C9C, 0x9C9D, 0x9C9E,
        0x9C9F,
    ];
    let from_tiff = |tiff: &[u8]| -> (bool, bool) {
        let tags = tiff_ifd0_tags(tiff);
        let gps = tags.contains(&GPS_TAG);
        let meta = gps || tags.iter().any(|t| DESCRIPTIVE.contains(t));
        (meta, gps)
    };
    let merge = |a: (bool, bool), b: (bool, bool)| (a.0 || b.0, a.1 || b.1);

    if bytes.starts_with(&[0xFF, 0xD8]) {
        // JPEG: walk header segments until start-of-scan. APP1 carries
        // EXIF or XMP; APP13 carries Photoshop IRB (captions/credits);
        // COM is a free-text comment that never renders.
        let mut out = (false, false);
        let mut o = 2usize;
        while o + 4 <= bytes.len() {
            if bytes[o] != 0xFF {
                break;
            }
            let marker = bytes[o + 1];
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let len = u16::from_be_bytes([bytes[o + 2], bytes[o + 3]]) as usize;
            if len < 2 || o + 2 + len > bytes.len() {
                break;
            }
            let payload = &bytes[o + 4..o + 2 + len];
            if marker == 0xE1 && payload.starts_with(b"Exif\0\0") {
                // An EXIF block with no descriptive/GPS tag still proves
                // camera metadata is present (timestamps live in the
                // EXIF sub-IFD, which we do not walk).
                let t = from_tiff(&payload[6..]);
                out = merge(out, (true, t.1));
            } else if (marker == 0xE1 && payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0"))
                || (marker == 0xED && payload.starts_with(b"Photoshop 3.0\0"))
                || (marker == 0xFE && payload.iter().any(|b| !b.is_ascii_whitespace()))
            {
                out.0 = true;
            }
            o += 2 + len;
        }
        out
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut out = (false, false);
        let mut o = 8usize;
        while o + 8 <= bytes.len() {
            let len =
                u32::from_be_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
            let kind = &bytes[o + 4..o + 8];
            let Some(payload) = bytes.get(o + 8..o + 8 + len) else {
                break;
            };
            match kind {
                b"eXIf" => {
                    let t = from_tiff(payload);
                    out = merge(out, (true, t.1));
                }
                b"tEXt" | b"iTXt" | b"zTXt" => {
                    // Text chunks never render: Author/Comment/Title and
                    // friends (and unregistered keywords like an image
                    // generator's prompt) ride along invisibly. A lone
                    // Software keyword is just the editor's name — the
                    // one chunk common enough on benign exports (chart
                    // and screenshot tools) to stay quiet about. Only
                    // the keyword and value emptiness are looked at.
                    let mut split = payload.splitn(2, |&c| c == 0);
                    let keyword = split.next().unwrap_or(&[]);
                    let value = split.next().unwrap_or(&[]);
                    let has_value = match kind {
                        // zTXt: one compression-method byte, then the
                        // compressed text; any bytes there mean text.
                        b"zTXt" => value.len() > 1,
                        // iTXt: compression flag/method, language and
                        // translated keyword (both NUL-terminated),
                        // then the text itself.
                        b"iTXt" => value
                            .get(2..)
                            .map(|rest| {
                                rest.splitn(3, |&c| c == 0)
                                    .nth(2)
                                    .is_some_and(|t| t.iter().any(|b| !b.is_ascii_whitespace()))
                            })
                            .unwrap_or(false),
                        _ => value.iter().any(|b| !b.is_ascii_whitespace()),
                    };
                    if has_value && !keyword.eq_ignore_ascii_case(b"software") {
                        out.0 = true;
                    }
                }
                b"IEND" => break,
                _ => {}
            }
            o += 12 + len;
        }
        out
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let mut out = (false, false);
        let mut o = 12usize;
        while o + 8 <= bytes.len() {
            let kind = &bytes[o..o + 4];
            let len = u32::from_le_bytes([bytes[o + 4], bytes[o + 5], bytes[o + 6], bytes[o + 7]])
                as usize;
            let Some(payload) = bytes.get(o + 8..o + 8 + len) else {
                break;
            };
            if kind == b"EXIF" {
                let t = from_tiff(payload);
                out = merge(out, (true, t.1));
            } else if kind == b"XMP " {
                out.0 = true;
            }
            o += 8 + len + (len % 2);
        }
        out
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        // GIF: comment and plain-text extensions are free text that
        // never renders; the XMP application extension carries a full
        // metadata packet. The NETSCAPE2.0 looping extension on every
        // animated GIF is not metadata and stays quiet.
        let mut out = (false, false);
        let Some(&packed) = bytes.get(10) else {
            return out;
        };
        let mut o = 13usize;
        if packed & 0x80 != 0 {
            o += 3 * (1usize << ((packed & 0x07) + 1));
        }
        while let Some(&introducer) = bytes.get(o) {
            match introducer {
                0x3B => break, // trailer
                0x21 => {
                    // Extension: label byte, then a sub-block chain.
                    let Some(&label) = bytes.get(o + 1) else {
                        break;
                    };
                    let Some(blocks) = gif_sub_blocks(bytes, o + 2) else {
                        break;
                    };
                    match label {
                        0xFE if blocks.any_text => out.0 = true,  // comment
                        0x01 if blocks.rest_text => out.0 = true, // plain text
                        0xFF if bytes
                            .get(blocks.first.0..blocks.first.1)
                            .is_some_and(|id| id.starts_with(b"XMP DataXMP")) =>
                        {
                            out.0 = true
                        }
                        _ => {}
                    }
                    o = blocks.next;
                }
                0x2C => {
                    // Image descriptor: 9 bytes, optional local color
                    // table, LZW minimum code size, then sub-blocks.
                    let Some(&ipacked) = bytes.get(o + 9) else {
                        break;
                    };
                    let mut start = o + 10;
                    if ipacked & 0x80 != 0 {
                        start += 3 * (1usize << ((ipacked & 0x07) + 1));
                    }
                    let Some(blocks) = gif_sub_blocks(bytes, start + 1) else {
                        break;
                    };
                    o = blocks.next;
                }
                _ => break,
            }
        }
        out
    } else {
        // TIFF (or anything else): only descriptive/GPS tags count, so a
        // bare structural TIFF is not flagged for merely being a TIFF.
        from_tiff(bytes)
    }
}

// ---------- analysis ----------

fn count_sub(hay: &str, needle: &str) -> usize {
    hay.matches(needle).count()
}

fn attr_values<'a>(xml: &'a str, attr: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let pat = format!("{attr}=\"");
    let mut rest = xml;
    while let Some(i) = rest.find(&pat) {
        let after = &rest[i + pat.len()..];
        if let Some(j) = after.find('"') {
            out.push(&after[..j]);
            rest = &after[j..];
        } else {
            break;
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn element_nonempty(xml: &str, tag: &str) -> bool {
    // <tag ...>value</tag> with non-whitespace value; value itself is never
    // returned. Self-closing <tag/> is empty, and a longer tag that merely
    // starts with this name (<CompanyName> for "Company") is not a match.
    let open = format!("<{tag}");
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after_name = &rest[i + open.len()..];
        match after_name.chars().next() {
            Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('/') => {}
            _ => {
                rest = after_name;
                continue;
            }
        }
        let Some(gt) = after_name.find('>') else {
            return false;
        };
        if after_name[..gt].ends_with('/') {
            rest = &after_name[gt + 1..];
            continue;
        }
        let after = &after_name[gt + 1..];
        if let Some(end) = after.find(&format!("</{tag}>")) {
            if !after[..end].trim().is_empty() {
                return true;
            }
            rest = &after[end..];
        } else {
            return false;
        }
    }
    false
}

/// (metadata items, external references, script items) in one embedded
/// SVG image. Office stores SVG pictures as `media/*.svg` — plain XML —
/// so the original editor file travels verbatim: `<metadata>` /
/// `<title>` / `<desc>` / `<foreignObject>` and XML comments never
/// render, editor attributes (`sodipodi:docname`) keep the original
/// file name, `href` / CSS `url()` can point at web or local files,
/// and `<script>` / event handlers run when the extracted SVG is
/// opened in a browser. Counts only; no text, name or target is ever
/// returned. Internal fragments (`#id`) and `data:` URIs are
/// self-contained and stay quiet, as do empty elements and
/// whitespace-only comments.
fn svg_issues(svg: &str) -> (usize, usize, usize) {
    let mut meta = 0usize;
    for tag in ["metadata", "title", "desc", "foreignObject"] {
        if element_nonempty(svg, tag) {
            meta += 1;
        }
    }
    let mut rest = svg;
    while let Some(i) = rest.find("<!--") {
        let after = &rest[i + 4..];
        match after.find("-->") {
            Some(j) => {
                if !after[..j].trim().is_empty() {
                    meta += 1;
                }
                rest = &after[j + 3..];
            }
            None => break,
        }
    }
    meta += attr_values(svg, "sodipodi:docname")
        .iter()
        .filter(|v| !v.trim().is_empty())
        .count();

    let mut external = 0usize;
    // `href="` also matches the tail of `xlink:href="`.
    for v in attr_values(svg, "href") {
        let v = v.trim();
        if !v.is_empty() && !v.starts_with('#') && !v.to_ascii_lowercase().starts_with("data:") {
            external += 1;
        }
    }
    let lower = svg.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(i) = rest.find("url(") {
        let after = rest[i + 4..].trim_start_matches([' ', '\t', '\n', '\r', '"', '\'']);
        if !after.starts_with('#') && !after.starts_with("data:") {
            external += 1;
        }
        rest = &rest[i + 4..];
    }
    // `@import "x.css"` string form; `@import url(...)` counted above.
    let mut rest = lower.as_str();
    while let Some(i) = rest.find("@import") {
        let after = rest[i + 7..].trim_start();
        if after.starts_with('"') || after.starts_with('\'') {
            external += 1;
        }
        rest = &rest[i + 7..];
    }

    let mut script = 0usize;
    let mut rest = svg;
    while let Some(i) = rest.find("<script") {
        let after = &rest[i + 7..];
        if matches!(
            after.chars().next(),
            Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('/')
        ) {
            script += 1;
        }
        rest = after;
    }
    for handler in ["onload", "onerror", "onclick", "onmouseover", "onbegin"] {
        script += attr_values(svg, handler).len();
        script += count_sub(svg, &format!("{handler}='"));
    }
    (meta, external, script)
}

struct Report {
    kind: &'static str,
    parts: usize,
    findings: Vec<Finding>,
}

#[cfg(test)]
fn analyze(names: &[String], parts: &BTreeMap<String, String>) -> Result<Report, String> {
    analyze_with_media(names, parts, &BTreeMap::new())
}

fn analyze_with_media(
    names: &[String],
    parts: &BTreeMap<String, String>,
    media: &BTreeMap<String, Vec<u8>>,
) -> Result<Report, String> {
    let kind = if parts.contains_key("xl/workbook.xml") {
        "xlsx"
    } else if parts.contains_key("word/document.xml") {
        "docx"
    } else if parts.contains_key("ppt/presentation.xml") {
        "pptx"
    } else {
        return Err(
            "unsupported: not a docx/xlsx/pptx OOXML package (PDF and legacy .doc/.xls/.ppt are not checked)"
                .into(),
        );
    };
    let mut f: Vec<Finding> = Vec::new();
    let has = |pred: &dyn Fn(&str) -> bool| names.iter().filter(|n| pred(n)).count();

    let macros = has(&|n| n.ends_with("vbaProject.bin"));
    if macros > 0 {
        f.push(finding(
            Sev::Critical,
            "MACRO",
            macros,
            "vbaProject.bin",
            "macro project present; recipients may be prompted to enable macros".into(),
            "文件含宏工程，接收方可能被提示启用宏".into(),
            "send a macro-free copy (.xlsx/.docx/.pptx) unless macros are intended",
            "除非确需宏，否则另存为无宏格式再发送",
        ));
    }
    let embedded =
        has(&|n| n.contains("/embeddings/") || n.ends_with(".bin") && n.contains("oleObject"));
    if embedded > 0 {
        f.push(finding(
            Sev::Critical,
            "EMBEDDED_OBJECT",
            embedded,
            "embeddings/",
            "embedded OLE object(s) present; their full contents travel with the file".into(),
            "含嵌入 OLE 对象，其完整内容会随文件一起发出".into(),
            "remove embedded objects or replace them with static images/values",
            "删除嵌入对象，或替换为静态图片/数值",
        ));
    }
    let pivot_records = has(&|n| n.contains("pivotCacheRecords"));
    if pivot_records > 0 {
        f.push(finding(Sev::Critical, "PIVOT_CACHE", pivot_records, "xl/pivotCache/",
            "PivotTable cache records present; source rows may still be inside even if the source sheet was deleted".into(),
            "含数据透视表缓存记录；即使源表已删，原始行可能仍在文件里".into(),
            "paste values into a fresh workbook, or clear the pivot cache before sending",
            "将数值粘贴到新工作簿，或发送前清除透视缓存"));
    }
    // Power Pivot data model (xl/model/): the embedded columnar store
    // holds the full imported dataset, including tables/rows no sheet
    // shows. Deleting the visible sheets does not remove it.
    let data_model = has(&|n| n.starts_with("xl/model/"));
    if data_model > 0 {
        f.push(finding(Sev::Critical, "DATA_MODEL", data_model, "xl/model/",
            "embedded data model (Power Pivot) present; the full imported dataset travels with the file, including data no sheet shows".into(),
            "含嵌入数据模型（Power Pivot）；完整导入数据集随文件发出，包括任何工作表都不显示的数据".into(),
            "remove the data model (Data > Manage Data Model) or paste values into a fresh workbook before sending",
            "发送前删除数据模型（数据 > 管理数据模型），或将数值粘贴到新工作簿"));
    }
    // Query tables (xl/queryTables/): external query definitions with
    // cached field names; the connection check only sees
    // connections.xml, so a query table can ride along unflagged.
    let query_tables = has(&|n| n.starts_with("xl/queryTables/") && n.ends_with(".xml"));
    if query_tables > 0 {
        f.push(finding(Sev::High, "QUERY_TABLE", query_tables, "xl/queryTables/",
            "query table(s) present; external query definitions and cached field names travel with the file".into(),
            "含查询表；外部查询定义与缓存的字段名会随文件发出".into(),
            "remove the query (Data > Queries & Connections), keeping values only, before sending",
            "发送前删除查询（数据 > 查询和连接），只保留数值"));
    }
    // Cropped images (<a:srcRect>): cropping only changes the display
    // rectangle — the full original image part still travels, so the
    // cropped-out region (a face, a whiteboard, a price) is one
    // unzip away. Count pictures with any nonzero crop; the crop
    // values themselves are not reported.
    let mut cropped = 0usize;
    for (name, xml) in parts {
        if !name.ends_with(".xml") {
            continue;
        }
        for chunk in xml.split("<a:srcRect").skip(1) {
            let head = &chunk[..chunk.find('>').unwrap_or(chunk.len())];
            let nonzero = ["l", "t", "r", "b"].iter().any(|a| {
                attr_values(head, a)
                    .first()
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .is_some_and(|v| v != 0)
            });
            if nonzero {
                cropped += 1;
            }
        }
    }
    if cropped > 0 {
        f.push(finding(Sev::Warn, "CROPPED_IMAGE", cropped, "media (srcRect)",
            "cropped image(s) present; cropping hides part of the picture on screen but the full original image still travels with the file".into(),
            "含裁剪过的图片；裁剪只在屏幕上隐藏一部分，完整原图仍随文件发出".into(),
            "replace cropped pictures with copies cropped in an image editor (or use Compress Pictures > Delete cropped areas) before sending",
            "发送前用图片编辑器真正裁剪后替换（或用“压缩图片 > 删除图片的裁剪区域”）"));
    }
    // Embedded-image metadata (EXIF/XMP, JPEG comments, PNG text chunks
    // and GIF comment extensions inside media parts): Office keeps the
    // original photo bytes, so camera/device/author/timestamp data —
    // and sometimes GPS shooting location — travels with the file even
    // though nothing on screen shows it. Structure only; no value (least
    // of all coordinates) is ever read into the report. GPS escalates.
    let (mut image_gps, mut image_meta) = (0usize, 0usize);
    let (mut svg_meta, mut svg_external, mut svg_script) = (0usize, 0usize, 0usize);
    for (name, bytes) in media {
        if name.to_ascii_lowercase().ends_with(".svg") {
            let (m, e, s) = svg_issues(&String::from_utf8_lossy(bytes));
            svg_meta += m;
            svg_external += e;
            svg_script += s;
            continue;
        }
        match image_metadata(bytes) {
            (_, true) => image_gps += 1,
            (true, false) => image_meta += 1,
            _ => {}
        }
    }
    if image_gps > 0 {
        f.push(finding(Sev::High, "IMAGE_GPS", image_gps, "media/",
            "embedded image(s) carry GPS location metadata; where the photo was taken travels with the file (coordinates not shown)".into(),
            "嵌入图片含 GPS 定位元数据；照片拍摄地点会随文件发出（不回显坐标）".into(),
            "strip image metadata (re-export the photo without location, then replace it) before sending",
            "发送前清除图片元数据（导出不含定位的照片后替换）"));
    }
    if image_meta > 0 {
        f.push(finding(Sev::Warn, "IMAGE_METADATA", image_meta, "media/",
            "embedded image(s) carry EXIF/XMP or comment/text-chunk metadata (device, author, timestamps or notes); it travels with the file (values not shown)".into(),
            "嵌入图片含 EXIF/XMP 或注释/文本块元数据（设备、作者、时间戳或备注）；会随文件发出（不回显具体值）".into(),
            "strip image metadata before sending if device/author details should not travel",
            "如设备/作者信息不应随文件发出，发送前清除图片元数据"));
    }
    // Embedded SVG images (media/*.svg): plain XML, so the editor's
    // original file travels verbatim — metadata/title/desc/comments
    // and the original file name never render in Office, hrefs can
    // point outside the package, and script runs if the extracted
    // SVG is opened in a browser. Counts only; values never shown.
    if svg_meta > 0 {
        f.push(finding(Sev::Warn, "SVG_METADATA", svg_meta, "media/*.svg",
            "embedded SVG image(s) carry metadata/title/description/comments or the original editor file name; none of it renders, but it travels with the file (values not shown)".into(),
            "嵌入的 SVG 图片含元数据/标题/说明/注释或编辑器原始文件名；画面上不显示，但会随文件发出（不回显具体值）".into(),
            "re-export the SVG without metadata/comments (or replace it with a PNG) before sending",
            "发送前重新导出不含元数据/注释的 SVG，或替换为 PNG"));
    }
    if svg_external > 0 {
        f.push(finding(Sev::High, "SVG_EXTERNAL", svg_external, "media/*.svg",
            "embedded SVG image(s) reference external web/local files; the targets travel with the file and may be fetched when the SVG is opened outside Office (targets not shown)".into(),
            "嵌入的 SVG 图片引用了外部网络/本地文件；引用目标会随文件发出，SVG 在 Office 外打开时还可能被加载（不回显目标）".into(),
            "embed referenced assets into the SVG (or replace it with a PNG) before sending",
            "发送前把引用的资源内嵌进 SVG，或替换为 PNG"));
    }
    if svg_script > 0 {
        f.push(finding(Sev::High, "SVG_SCRIPT", svg_script, "media/*.svg",
            "embedded SVG image(s) contain script or event handlers; inert inside Office, but they run if the extracted SVG is opened in a browser".into(),
            "嵌入的 SVG 图片含脚本或事件处理程序；在 Office 内不运行，但解包后用浏览器打开 SVG 时会执行".into(),
            "remove script/handlers from the SVG (or replace it with a PNG) before sending",
            "发送前删除 SVG 中的脚本/事件处理程序，或替换为 PNG"));
    }
    // Alternative text (descr="..." on pictures/shapes): invisible in
    // normal view, but it travels with the file and often carries
    // internal notes (or OCR text) the sender forgot was there.
    // Count only; the text itself is never read into the report.
    let mut alt_text = 0usize;
    for (name, xml) in parts {
        if name.ends_with(".xml") {
            alt_text += attr_values(xml, "descr")
                .iter()
                .filter(|v| !v.trim().is_empty())
                .count();
        }
    }
    if alt_text > 0 {
        f.push(finding(Sev::Warn, "ALT_TEXT", alt_text, "descr (alt text)",
            "alternative text present on picture(s)/shape(s); invisible in normal view but it travels with the file (text not shown)".into(),
            "图片/形状含替代文本；正常视图里看不见，但会随文件发出（不回显具体文字）".into(),
            "review alt text (right-click > Edit Alt Text) and remove anything not meant for recipients",
            "检查替代文本（右键 > 编辑替代文字），删除不打算给接收方看的内容"));
    }
    // Hidden shapes (cNvPr/docPr hidden="1" on slides, worksheet
    // drawings, and Word body/header/footer drawings): the shape is
    // invisible on screen (Selection Pane eye off), but its text and
    // picture travel with the file and any recipient can unhide it.
    // Masters/layouts/themes are excluded — templates legitimately
    // carry hidden placeholder furniture. Count only; shape names and
    // text are never read into the report.
    let mut hidden_shapes = 0usize;
    for (name, xml) in parts {
        let content_part = (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
            || (name.starts_with("xl/drawings/") && name.ends_with(".xml"))
            || name == "word/document.xml"
            || ((name.starts_with("word/header")
                || name.starts_with("word/footer")
                || name == "word/footnotes.xml"
                || name == "word/endnotes.xml")
                && name.ends_with(".xml"));
        if !content_part {
            continue;
        }
        for marker in [":cNvPr", ":docPr"] {
            for chunk in xml.split(marker).skip(1) {
                // Skip longer element names sharing the prefix
                // (e.g. cNvGrpSpPr / cNvPicPr never match ":cNvPr",
                // but a hypothetical ":docProps" must not match).
                match chunk.chars().next() {
                    Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('/') | Some('>') => {}
                    _ => continue,
                }
                let head = &chunk[..chunk.find('>').unwrap_or(chunk.len())];
                if head.contains("hidden=\"1\"") || head.contains("hidden=\"true\"") {
                    hidden_shapes += 1;
                }
            }
        }
    }
    if hidden_shapes > 0 {
        f.push(finding(Sev::High, "HIDDEN_SHAPE", hidden_shapes, "slides/drawings/document",
            "hidden shape(s) present; invisible on screen but their text/pictures travel with the file and recipients can unhide them (values not shown)".into(),
            "含隐藏形状；屏幕上看不见，但其文字/图片会随文件发出，接收方可以取消隐藏（不回显具体内容）".into(),
            "unhide shapes (Selection Pane) and delete any you do not intend to share before sending",
            "发送前在选择窗格中取消隐藏，删除不打算分享的形状"));
    }
    // Hyperlink tooltips / screen tips (w:tooltip in Word, tooltip=
    // on DrawingML hlinkClick and Excel hyperlinks): hover-only text
    // that never shows in normal view or print, so internal notes —
    // or a local path — can ride along unnoticed. Count only; the
    // text itself is never read into the report.
    let mut tooltips = 0usize;
    for (name, xml) in parts {
        if name.ends_with(".xml") {
            tooltips += attr_values(xml, "tooltip")
                .iter()
                .filter(|v| !v.trim().is_empty())
                .count();
        }
    }
    if tooltips > 0 {
        f.push(finding(Sev::Warn, "HYPERLINK_TOOLTIP", tooltips, "tooltip (screen tip)",
            "hyperlink tooltip(s)/screen tip(s) present; hover-only text travels with the file (text not shown)".into(),
            "含超链接工具提示/屏幕提示；仅悬停时显示的文字会随文件发出（不回显具体文字）".into(),
            "review hyperlink screen tips and remove anything not meant for recipients",
            "检查超链接屏幕提示，删除不打算给接收方看的内容"));
    }
    // Data-validation input messages / error alerts (xl/worksheets
    // <dataValidation prompt="..." error="...">): the text only appears
    // when a recipient selects the cell, so internal instructions can
    // ride along unnoticed. Count only; text is never shown.
    let mut dv_prompts = 0usize;
    for (name, xml) in parts {
        if !(name.starts_with("xl/worksheets/") && name.ends_with(".xml")) {
            continue;
        }
        for chunk in xml.split("<dataValidation").skip(1) {
            // Skip the <dataValidations> container element itself.
            if chunk.starts_with('s') {
                continue;
            }
            let head = &chunk[..chunk.find('>').unwrap_or(chunk.len())];
            let has_text = ["prompt", "error", "promptTitle", "errorTitle"]
                .iter()
                .any(|a| {
                    attr_values(head, a)
                        .first()
                        .is_some_and(|v| !v.trim().is_empty())
                });
            if has_text {
                dv_prompts += 1;
            }
        }
    }
    if dv_prompts > 0 {
        f.push(finding(Sev::Warn, "DATA_VALIDATION_PROMPT", dv_prompts, "xl/worksheets/",
            "data-validation input message(s)/error alert(s) present; the text appears when a recipient selects the cell (text not shown)".into(),
            "含数据验证输入信息/错误警告；接收方选中单元格时就会看到（不回显具体文字）".into(),
            "review validation prompts (Data > Data Validation) and remove internal instructions before sending",
            "发送前检查数据验证提示（数据 > 数据验证），删除内部说明文字"));
    }
    // Hidden sheet names in metadata (docProps/app.xml TitlesOfParts):
    // Excel lists every worksheet title there, including hidden and
    // veryHidden ones, so the names are readable without unhiding
    // anything. HeadingPairs says how many titles are worksheets (the
    // rest are named ranges); if that exceeds the visible sheet count,
    // hidden (or stale, deleted) sheet names are in the metadata.
    // Names themselves are never shown.
    if let (Some(wb), Some(app)) = (parts.get("xl/workbook.xml"), parts.get("docProps/app.xml")) {
        let total = count_sub(wb, "<sheet ");
        let visible = total
            .saturating_sub(count_sub(wb, "state=\"hidden\""))
            .saturating_sub(count_sub(wb, "state=\"veryHidden\""));
        let listed = app.find(">Worksheets<").and_then(|i| {
            let rest = &app[i..];
            let start = rest.find("<vt:i4>")? + "<vt:i4>".len();
            let end = rest[start..].find("</vt:i4>")? + start;
            rest[start..end].trim().parse::<usize>().ok()
        });
        if let Some(listed) = listed {
            if listed > visible {
                f.push(finding(Sev::Warn, "TITLES_OF_PARTS", listed - visible, "docProps/app.xml",
                    "worksheet title(s) in document metadata exceed the visible sheets; hidden sheet names are listed in app.xml (names not shown)".into(),
                    "文档元数据里的工作表标题数多于可见工作表；隐藏表名被列在 app.xml 里（不回显名称）".into(),
                    "delete hidden sheets you do not intend to share, then re-save so the metadata is regenerated",
                    "删除不打算分享的隐藏表后重新保存，让元数据重新生成"));
            }
        }
    }
    let custom_xml = has(&|n| n.starts_with("customXml/"));
    if custom_xml > 0 {
        f.push(finding(
            Sev::High,
            "CUSTOM_XML",
            custom_xml,
            "customXml/",
            "custom XML parts present; invisible data travels with the file".into(),
            "含自定义 XML 部件，不可见数据会随文件发出".into(),
            "inspect and remove custom XML parts you do not intend to share",
            "检查并删除不打算分享的自定义 XML 部件",
        ));
    }
    let alt_chunk = has(&|n| n.contains("afchunk"));
    if alt_chunk > 0 {
        f.push(finding(
            Sev::High,
            "ALT_CHUNK",
            alt_chunk,
            "word/",
            "altChunk import part present; external content is embedded in the document".into(),
            "含 altChunk 导入部件，外部内容被嵌入文档".into(),
            "save as a plain document without altChunk parts",
            "另存为不含 altChunk 部件的普通文档",
        ));
    }

    // ActiveX controls (word/xl/ppt activeX/): active content whose binary
    // state travels with the file and can prompt recipients to enable it.
    // Count the control definition parts; fall back to the .bin state parts
    // if a package carries only those.
    let activex_xml = has(&|n| n.contains("/activeX/") && n.ends_with(".xml"));
    let activex_bin = has(&|n| n.contains("/activeX/") && n.ends_with(".bin"));
    let activex = if activex_xml > 0 {
        activex_xml
    } else {
        activex_bin
    };
    if activex > 0 {
        f.push(finding(
            Sev::Critical,
            "ACTIVE_X",
            activex,
            "activeX/",
            "ActiveX control(s) present; active content and its stored state travel with the file, and recipients may be prompted to enable it".into(),
            "含 ActiveX 控件；活动内容及其存储状态会随文件发出，接收方可能被提示启用".into(),
            "remove ActiveX controls (replace with plain form controls or values) unless they are intended",
            "除非确需使用，否则删除 ActiveX 控件（替换为普通表单控件或数值）",
        ));
    }
    // Slicer / timeline caches keep the distinct item list from their
    // source data, including items not currently shown and values from a
    // source sheet that has since been hidden. Warn, not high: a visible
    // slicer already shows most of its items, so this is a review prompt.
    // Cached values themselves are never read into the report.
    let slicer_caches = has(&|n| {
        (n.starts_with("xl/slicerCaches/") || n.starts_with("xl/timelineCaches/"))
            && n.ends_with(".xml")
    });
    if slicer_caches > 0 {
        f.push(finding(
            Sev::Warn,
            "SLICER_CACHE",
            slicer_caches,
            "xl/slicerCaches/ + xl/timelineCaches/",
            "slicer/timeline cache(s) present; the cached item list can include values not shown, or from a hidden source (values not shown)".into(),
            "含切片器/时间线缓存；缓存的条目列表可能包含未显示的值，或来自已隐藏的源数据（不回显具体值）".into(),
            "check the slicer source data is meant to travel, or remove the slicer before sending",
            "确认切片器源数据可以随文件发出，否则发送前删除切片器",
        ));
    }
    // Word document variables (word/settings.xml <w:docVars>): invisible
    // name/value pairs set by templates, add-ins, or DLP tooling. Like
    // custom properties, both names and values can carry internal labels,
    // so only the count is reported.
    if let Some(settings) = parts.get("word/settings.xml") {
        // "<w:docVar " only; the <w:docVars> container never matches.
        let doc_vars = count_sub(settings, "<w:docVar ");
        if doc_vars > 0 {
            f.push(finding(
                Sev::Warn,
                "DOCUMENT_VARIABLES",
                doc_vars,
                "word/settings.xml",
                "document variable(s) present; invisible name/value pairs travel with the file (names and values not shown)".into(),
                "含文档变量；不可见的名称/值对会随文件发出（名称与值均不回显）".into(),
                "review document variables set by your template or add-ins and remove any that should not travel",
                "检查模板或加载项写入的文档变量，删除不应随文件发出的项",
            ));
        }
    }

    // Excel revision logs (xl/revisions/): shared-workbook change history
    // records who changed what, including the old values that were replaced
    // or deleted. Turning sharing off does not always purge the logs.
    // Count only; log contents are never read into the report.
    let revision_logs = has(&|n| n.starts_with("xl/revisions/") && n.ends_with(".xml"));
    if revision_logs > 0 {
        f.push(finding(
            Sev::High,
            "REVISION_LOG",
            revision_logs,
            "xl/revisions/",
            "Excel revision log(s) present; change history with old values and editor names travels with the file (values not shown)".into(),
            "含 Excel 修订日志；含旧值与修改者姓名的变更历史会随文件发出（不回显具体值）".into(),
            "accept/reject changes and purge the change history (or copy values into a fresh workbook) before sending",
            "发送前接受/拒绝修订并清除变更历史（或将数值复制到新工作簿）",
        ));
    }
    // Word glossary part (word/glossary/document.xml): AutoText / building
    // blocks stored in the document. They are invisible in the body, so old
    // boilerplate (pricing, clauses, names) can ride along unnoticed.
    if has(&|n| n == "word/glossary/document.xml") > 0 {
        f.push(finding(
            Sev::High,
            "GLOSSARY",
            1,
            "word/glossary/",
            "glossary/building-block part present; stored AutoText is invisible in the body but travels with the file".into(),
            "含术语表/构建基块部件；存储的自动图文集在正文中不可见，但会随文件发出".into(),
            "remove building blocks you do not intend to share, or save into a fresh document",
            "删除不打算分享的构建基块，或另存到新文档",
        ));
    }
    // Printer settings (*/printerSettings/*.bin): binary DEVMODE data that
    // carries printer names, often including network printer paths. Only
    // the count is reported; the binary is never inspected for the report.
    let printer_settings = has(&|n| n.contains("/printerSettings/") && n.ends_with(".bin"));
    if printer_settings > 0 {
        f.push(finding(
            Sev::Warn,
            "PRINTER_SETTINGS",
            printer_settings,
            "printerSettings/",
            "printer settings part(s) present; printer names (sometimes network paths) travel with the file (values not shown)".into(),
            "含打印机设置部件；打印机名称（有时含网络路径）会随文件发出（不回显具体值）".into(),
            "re-save the file on a machine without the private printer, or strip printer settings before sending",
            "在没有该私有打印机的机器上重新保存，或发送前移除打印机设置",
        ));
    }
    // Digital signatures (_xmlsignatures/): the signature parts carry the
    // signer's certificate identity. Signing is often intentional, so this
    // is a review prompt, not a block.
    let signatures = has(&|n| n.starts_with("_xmlsignatures/") && n.ends_with(".xml"));
    if signatures > 0 {
        f.push(finding(
            Sev::Warn,
            "DIGITAL_SIGNATURE",
            signatures,
            "_xmlsignatures/",
            "digital signature part(s) present; signer certificate identity travels with the file (values not shown)".into(),
            "含数字签名部件；签名者证书身份会随文件发出（不回显具体值）".into(),
            "confirm the signature is meant to travel; removing it invalidates the signature",
            "确认签名确需随文件发出；移除签名会使签名失效",
        ));
    }
    // PowerPoint custom tags (ppt/tags/*.xml): invisible name/value pairs
    // written by add-ins and templates. Names can leak as much as values,
    // so only the count is reported.
    let ppt_tags = has(&|n| n.starts_with("ppt/tags/") && n.ends_with(".xml"));
    if ppt_tags > 0 {
        f.push(finding(
            Sev::Warn,
            "CUSTOM_TAGS",
            ppt_tags,
            "ppt/tags/",
            "custom tag part(s) present; invisible name/value pairs travel with the file (names and values not shown)".into(),
            "含自定义标记部件；不可见的名称/值对会随文件发出（名称与值均不回显）".into(),
            "review tags written by add-ins or templates and remove any that should not travel",
            "检查加载项或模板写入的标记，删除不应随文件发出的项",
        ));
    }

    // Word mail-merge data source (word/settings.xml <w:mailMerge>): the
    // merge setup travels with the main document, including the data-source
    // file path, the query, and sometimes a connection string with an
    // embedded password. A mailMerge element with no source attached (just
    // a document type) is not a finding. Values are never echoed; a
    // password-looking connection string escalates to critical.
    if let Some(settings) = parts.get("word/settings.xml") {
        if let Some(start) = settings.find("<w:mailMerge") {
            let rest = &settings[start..];
            let end = rest.find("</w:mailMerge>").unwrap_or(rest.len());
            let merge = &rest[..end];
            let has_source = [
                "<w:sourceFileName",
                "<w:connectString",
                "<w:query",
                "<w:dataSource",
                "<w:odso",
            ]
            .iter()
            .any(|m| merge.contains(m));
            if has_source {
                let lower = merge.to_ascii_lowercase();
                let has_password = lower.contains("password=")
                    || lower.contains("password =")
                    || lower.contains("pwd=")
                    || lower.contains("pwd =");
                if has_password {
                    f.push(finding(
                        Sev::Critical,
                        "MAIL_MERGE_CREDENTIAL",
                        1,
                        "word/settings.xml",
                        "mail-merge data source present whose connection string appears to embed a password; the credential travels with the file (values not shown)".into(),
                        "含邮件合并数据源，连接串疑似内嵌密码，凭据会随文件发出（不回显具体值）".into(),
                        "detach the mail-merge data source (Mailings > Start Mail Merge > Normal Word Document) and rotate the exposed password",
                        "断开邮件合并数据源（邮件 > 开始邮件合并 > 普通 Word 文档），并更换已暴露的密码",
                    ));
                } else {
                    f.push(finding(
                        Sev::High,
                        "MAIL_MERGE_SOURCE",
                        1,
                        "word/settings.xml",
                        "mail-merge data source present; the source file path and query travel with the document (values not shown)".into(),
                        "含邮件合并数据源；数据源文件路径与查询会随文档发出（不回显具体值）".into(),
                        "detach the mail-merge data source before sending (Mailings > Start Mail Merge > Normal Word Document)",
                        "发送前断开邮件合并数据源（邮件 > 开始邮件合并 > 普通 Word 文档）",
                    ));
                }
            }
        }
    }
    // Chart data caches (*/charts/chart*.xml <c:numCache>/<c:strCache>):
    // every chart part carries a cached copy of its plotted values at full
    // precision, including categories hidden by filters and numbers behind
    // rounded data labels — readable even if the source sheet is deleted.
    // Warn, like slicer caches: a visible chart already shows approximate
    // values, so this is a review prompt. Cached values are never shown.
    let chart_caches = parts
        .iter()
        .filter(|(name, xml)| {
            name.contains("/charts/")
                && name.ends_with(".xml")
                && (xml.contains("numCache") || xml.contains("strCache"))
        })
        .count();
    if chart_caches > 0 {
        f.push(finding(
            Sev::Warn,
            "CHART_CACHE",
            chart_caches,
            "charts/",
            "chart data cache(s) present; exact plotted values (incl. hidden categories) travel with the file, even behind rounded labels (values not shown)".into(),
            "含图表数据缓存；绘图的精确数值（含被隐藏的类别）会随文件发出，即使标签已四舍五入（不回显具体值）".into(),
            "check the exact chart values are meant to travel, or replace the chart with a picture before sending",
            "确认图表精确数值可以随文件发出，否则发送前将图表替换为图片",
        ));
    }
    // Embedded fonts (*/fonts/*.fntdata, *.odttf): the font files themselves
    // travel with the document, which can breach a font licence and bloats
    // the file. Count only.
    let embedded_fonts =
        has(&|n| n.contains("/fonts/") && (n.ends_with(".fntdata") || n.ends_with(".odttf")));
    if embedded_fonts > 0 {
        f.push(finding(
            Sev::Warn,
            "EMBEDDED_FONTS",
            embedded_fonts,
            "fonts/",
            "embedded font part(s) present; the font files travel with the document (check the font licence allows redistribution)".into(),
            "含嵌入字体部件；字体文件会随文档发出（请确认字体许可允许再分发）".into(),
            "turn off font embedding before sending unless the licence allows it",
            "除非许可允许，否则发送前关闭字体嵌入",
        ));
    }
    // Custom UI parts (customUI/*.xml): custom ribbon / Quick Access Toolbar
    // definitions written by add-ins or templates, carrying their labels and
    // macro callback names. Count only; labels are never echoed.
    let custom_ui = has(&|n| n.starts_with("customUI/") && n.ends_with(".xml"));
    if custom_ui > 0 {
        f.push(finding(
            Sev::Warn,
            "CUSTOM_UI",
            custom_ui,
            "customUI/",
            "custom UI part(s) present; ribbon/toolbar labels and callback names from add-ins or templates travel with the file (values not shown)".into(),
            "含自定义 UI 部件；加载项或模板写入的功能区/工具栏标签与回调名会随文件发出（不回显具体值）".into(),
            "remove custom UI parts you do not intend to share",
            "删除不打算分享的自定义 UI 部件",
        ));
    }
    // Excel file-sharing identity (xl/workbook.xml <fileSharing>): who
    // reserved the workbook for shared editing, sometimes with a
    // reservation password hash. The name itself is never echoed.
    if let Some(wb) = parts.get("xl/workbook.xml") {
        if let Some(start) = wb.find("<fileSharing") {
            let rest = &wb[start..];
            let head = &rest[..rest.find('>').unwrap_or(rest.len().min(400))];
            let named = attr_values(head, "userName")
                .first()
                .is_some_and(|v| !v.trim().is_empty());
            if named || head.contains("reservationPassword") {
                f.push(finding(
                    Sev::Warn,
                    "FILE_SHARING_IDENTITY",
                    1,
                    "xl/workbook.xml",
                    "file-sharing identity present; the name of who reserved this workbook travels with the file (values not shown)".into(),
                    "含文件共享身份信息；预留此工作簿的人名会随文件发出（不回显具体值）".into(),
                    "turn off workbook sharing / write reservation before sending",
                    "发送前关闭工作簿共享/写入预留",
                ));
            }
        }
    }

    // Word field codes that pull in external content (word/*.xml
    // <w:instrText> and <w:fldSimple w:instr="...">): INCLUDETEXT /
    // INCLUDEPICTURE / LINK / DATABASE / IMPORT fetch another file when
    // fields update, and their targets live in the instruction text, not
    // in .rels — so the external-link check never sees them. DDE/DDEAUTO
    // fields talk to another application and are a classic prompt vector.
    // A plain HYPERLINK field is only flagged when it points at a local
    // path (a web hyperlink is a visible link the author placed).
    // Instructions are classified, never echoed.
    let (mut field_dde, mut field_local, mut field_ext) = (0usize, 0usize, 0usize);
    for (name, xml) in parts {
        if !name.starts_with("word/") || !name.ends_with(".xml") {
            continue;
        }
        let mut instructions: Vec<String> = Vec::new();
        let mut rest = xml.as_str();
        while let Some(i) = rest.find("<w:instrText") {
            let after = &rest[i..];
            let Some(gt) = after.find('>') else { break };
            let body = &after[gt + 1..];
            let Some(end) = body.find("</w:instrText>") else {
                break;
            };
            instructions.push(xml_unescape(&body[..end]));
            rest = &body[end..];
        }
        for v in attr_values(xml, "w:instr") {
            instructions.push(xml_unescape(v));
        }
        for instr in &instructions {
            let trimmed = instr.trim_start();
            let keyword: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect::<String>()
                .to_ascii_uppercase();
            let lower = instr.to_ascii_lowercase();
            // A drive reference (c:/ or c:\) counts as local, but the
            // "s:/" inside "https://" must not: the drive letter may not
            // be preceded by another letter.
            let bytes = lower.as_bytes();
            let drive = bytes.windows(3).enumerate().any(|(i, w)| {
                w[0].is_ascii_alphabetic()
                    && w[1] == b':'
                    && (w[2] == b'/' || w[2] == b'\\')
                    && (i == 0 || !bytes[i - 1].is_ascii_alphabetic())
            });
            let local = lower.contains("file:")
                || drive
                || lower.contains("\\\\")
                || lower.contains("/users/")
                || lower.contains("/home/");
            match keyword.as_str() {
                "DDE" | "DDEAUTO" => field_dde += 1,
                "INCLUDETEXT" | "INCLUDEPICTURE" | "INCLUDE" | "IMPORT" | "LINK" | "DATABASE" => {
                    if local {
                        field_local += 1;
                    } else {
                        field_ext += 1;
                    }
                }
                "HYPERLINK" if local => field_local += 1,
                _ => {}
            }
        }
    }
    if field_dde > 0 {
        f.push(finding(
            Sev::Critical,
            "FIELD_CODE_DDE",
            field_dde,
            "word/",
            "DDE/DDEAUTO field(s) present; they pull data from another application and can prompt recipients (targets not shown)".into(),
            "含 DDE/DDEAUTO 域；会从其他应用拉取数据，并可能向接收方弹窗（不回显目标）".into(),
            "unlink fields (select all, Ctrl+Shift+F9) or delete DDE fields before sending",
            "发送前取消域链接（全选后 Ctrl+Shift+F9）或删除 DDE 域",
        ));
    }
    if field_local > 0 {
        f.push(finding(
            Sev::Critical,
            "FIELD_CODE_LOCAL_PATH",
            field_local,
            "word/",
            "field code(s) point at a local file path (INCLUDETEXT/LINK/HYPERLINK etc.); your folder/user name can leak and content may be fetched on update (targets not shown)".into(),
            "含指向本地文件路径的域代码（INCLUDETEXT/LINK/HYPERLINK 等）；可能泄漏目录/用户名，更新域时还会拉取内容（不回显目标）".into(),
            "unlink fields (select all, Ctrl+Shift+F9) before sending, keeping only the visible result",
            "发送前取消域链接（全选后 Ctrl+Shift+F9），只保留可见结果",
        ));
    }
    if field_ext > 0 {
        f.push(finding(
            Sev::High,
            "FIELD_CODE_EXTERNAL",
            field_ext,
            "word/",
            "field code(s) fetch external content (INCLUDETEXT/INCLUDEPICTURE/LINK/DATABASE); recipients may be prompted or pull remote content on update (targets not shown)".into(),
            "含拉取外部内容的域代码（INCLUDETEXT/INCLUDEPICTURE/LINK/DATABASE）；接收方更新域时可能被弹窗或拉取远程内容（不回显目标）".into(),
            "unlink fields (select all, Ctrl+Shift+F9) before sending, keeping only the visible result",
            "发送前取消域链接（全选后 Ctrl+Shift+F9），只保留可见结果",
        ));
    }
    // Office add-ins (webextensions/): task-pane add-ins embedded in the
    // document carry their store id and source location, and can load
    // remote content when the file is opened. Count the add-in parts;
    // fall back to the taskpanes container. Values are never echoed.
    let web_ext = has(&|n| {
        n.contains("webextensions/") && n.ends_with(".xml") && !n.ends_with("taskpanes.xml")
    });
    let web_ext = if web_ext > 0 {
        web_ext
    } else {
        has(&|n| n.contains("webextensions/") && n.ends_with("taskpanes.xml"))
    };
    if web_ext > 0 {
        f.push(finding(
            Sev::Warn,
            "WEB_EXTENSION",
            web_ext,
            "webextensions/",
            "Office add-in (web extension) part(s) present; add-in identity/source travels with the file and it may load remote content on open (values not shown)".into(),
            "含 Office 加载项（web extension）部件；加载项身份/来源会随文件发出，打开时还可能加载远程内容（不回显具体值）".into(),
            "remove embedded add-ins you do not intend to share (Insert > My Add-ins)",
            "删除不打算分享的内嵌加载项（插入 > 我的加载项）",
        ));
    }
    // Protection password hashes (sheet/workbook/document/presentation
    // protection): sheet and document protection is not encryption — the
    // password hash travels with the file, legacy hashes are trivially
    // crackable, and protection can simply be stripped. Only elements
    // that actually carry a hash/password are counted; a password-free
    // protection shell is not a finding. Hashes are never echoed.
    let mut protection_hashes = 0usize;
    for (name, xml) in parts {
        let markers: &[&str] = if name == "xl/workbook.xml" {
            &["<workbookProtection"]
        } else if name.starts_with("xl/worksheets/") {
            &["<sheetProtection"]
        } else if name == "word/settings.xml" {
            &["<w:documentProtection", "<w:writeProtection"]
        } else if name == "ppt/presentation.xml" {
            &["<p:modifyVerifier"]
        } else {
            continue;
        };
        for marker in markers {
            let mut rest = xml.as_str();
            while let Some(i) = rest.find(marker) {
                let after = &rest[i..];
                let head = &after[..after.find('>').unwrap_or(after.len().min(600))];
                let lower = head.to_ascii_lowercase();
                if lower.contains("password") || lower.contains("hash") {
                    protection_hashes += 1;
                }
                rest = &after[marker.len()..];
            }
        }
    }
    if protection_hashes > 0 {
        f.push(finding(
            Sev::Warn,
            "PROTECTION_HASH",
            protection_hashes,
            "workbook/worksheets/settings/presentation",
            "protection password hash(es) present; sheet/document protection is not encryption, the hash travels with the file and can be cracked or stripped (values not shown)".into(),
            "含保护密码哈希；工作表/文档保护不是加密，哈希会随文件发出，可被破解或直接移除（不回显具体值）".into(),
            "do not rely on sheet/document protection to hide content; delete what should not travel, or encrypt the file itself",
            "不要靠工作表/文档保护藏内容；删除不应发出的内容，或对文件本身加密",
        ));
    }

    // Workbook absolute path (xl/workbook.xml <absPath url="...">, often
    // namespaced as <x15ac:absPath>): Excel records the folder the workbook
    // was last saved from. A local path leaks the user/folder name; a
    // SharePoint/intranet URL leaks the internal site path. The value
    // itself is never echoed.
    if let Some(wb) = parts.get("xl/workbook.xml") {
        let (mut abs_local, mut abs_other) = (0usize, 0usize);
        for marker in ["<absPath", ":absPath"] {
            let mut rest = wb.as_str();
            while let Some(i) = rest.find(marker) {
                let after = &rest[i..];
                let head = &after[..after.find('>').unwrap_or(after.len().min(600))];
                if let Some(url) = attr_values(head, "url").first() {
                    let u = xml_unescape(url);
                    let t = u.trim().to_ascii_lowercase();
                    if !t.is_empty() {
                        let drive = t.len() >= 2
                            && t.as_bytes()[0].is_ascii_alphabetic()
                            && t.as_bytes()[1] == b':';
                        if t.starts_with("file:")
                            || drive
                            || t.starts_with("\\\\")
                            || t.contains("/users/")
                            || t.contains("/home/")
                        {
                            abs_local += 1;
                        } else {
                            abs_other += 1;
                        }
                    }
                }
                rest = &after[marker.len()..];
            }
        }
        if abs_local > 0 {
            f.push(finding(
                Sev::High,
                "WORKBOOK_ABS_PATH",
                abs_local,
                "xl/workbook.xml",
                "workbook absolute path points at a local folder; your folder/user name can leak (value not shown)".into(),
                "工作簿绝对路径指向本地目录，可能泄漏你的目录/用户名（不回显具体值）".into(),
                "re-save a copy from a neutral location, or strip the absPath element before sending",
                "从中性位置另存副本，或发送前移除 absPath 元素",
            ));
        }
        if abs_other > 0 {
            f.push(finding(
                Sev::Warn,
                "WORKBOOK_ABS_PATH",
                abs_other,
                "xl/workbook.xml",
                "workbook absolute path present; the internal site/folder path it was saved from travels with the file (value not shown)".into(),
                "含工作簿绝对路径；保存来源的内部站点/目录路径会随文件发出（不回显具体值）".into(),
                "confirm the source path is meant to travel, or strip the absPath element before sending",
                "确认来源路径可以随文件发出，否则发送前移除 absPath 元素",
            ));
        }
    }
    // Unused shared strings (xl/sharedStrings.xml): deleting cell text does
    // not always purge the string table, so text removed from every sheet
    // can still sit in the package. A string is used only when a worksheet
    // cell (t="s") references its index. Skipped when the string table or
    // any worksheet looks truncated, so a partial read cannot invent
    // unused strings. Values are never echoed.
    if let Some(sst) = parts.get("xl/sharedStrings.xml") {
        let sheets: Vec<&String> = parts
            .iter()
            .filter(|(n, _)| n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
            .map(|(_, xml)| xml)
            .collect();
        let complete = sst.trim_end().ends_with("</sst>")
            && !sheets.is_empty()
            && sheets
                .iter()
                .all(|xml| xml.trim_end().ends_with("</worksheet>"));
        if complete {
            let mut nonempty: Vec<bool> = Vec::new();
            let mut rest = sst.as_str();
            while let Some(i) = rest.find("<si") {
                let after_name = &rest[i + 3..];
                match after_name.chars().next() {
                    Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('/') => {}
                    _ => {
                        rest = after_name;
                        continue;
                    }
                }
                let Some(gt) = after_name.find('>') else {
                    break;
                };
                if after_name[..gt].ends_with('/') {
                    nonempty.push(false);
                    rest = &after_name[gt + 1..];
                    continue;
                }
                let body = &after_name[gt + 1..];
                let Some(end) = body.find("</si>") else { break };
                // Nonempty if any <t> run carries non-whitespace text.
                let mut has_text = false;
                let mut runs = &body[..end];
                while let Some(ti) = runs.find("<t") {
                    let run = &runs[ti..];
                    let Some(tgt) = run.find('>') else { break };
                    if run[..tgt].ends_with('/') {
                        runs = &run[tgt + 1..];
                        continue;
                    }
                    let text = &run[tgt + 1..];
                    let tend = text.find("</t>").unwrap_or(text.len());
                    if !text[..tend].trim().is_empty() {
                        has_text = true;
                        break;
                    }
                    runs = &text[tend..];
                }
                nonempty.push(has_text);
                rest = &body[end + 5..];
            }
            let mut referenced = std::collections::BTreeSet::new();
            for xml in &sheets {
                for chunk in xml.split("<c ").skip(1) {
                    let head = &chunk[..chunk.find('>').unwrap_or(chunk.len().min(200))];
                    if !head.contains("t=\"s\"") {
                        continue;
                    }
                    if let Some(vi) = chunk.find("<v>") {
                        let v = &chunk[vi + 3..];
                        if let Some(vend) = v.find("</v>") {
                            if let Ok(idx) = v[..vend].trim().parse::<usize>() {
                                referenced.insert(idx);
                            }
                        }
                    }
                }
            }
            let unused = nonempty
                .iter()
                .enumerate()
                .filter(|(idx, has_text)| **has_text && !referenced.contains(idx))
                .count();
            if unused > 0 {
                f.push(finding(
                    Sev::High,
                    "UNUSED_SHARED_STRINGS",
                    unused,
                    "xl/sharedStrings.xml",
                    "unused shared string(s) present; text deleted from every sheet can still sit in the string table (values not shown)".into(),
                    "含未被引用的共享字符串；已从所有工作表删除的文字可能仍留在字符串表里（不回显具体值）".into(),
                    "copy the visible sheets into a fresh workbook before sending, so deleted text is not carried over",
                    "发送前将可见工作表复制到新工作簿，避免带上已删除文字",
                ));
            }
        }
    }
    // Orphaned content parts: a slide / worksheet / notes slide / header /
    // footer / chart part that no relationship points at is invisible in
    // the app, but its full content still travels with the package — the
    // classic "deleted slide is still in the file". Only checked when the
    // package carries .rels parts to resolve against. Part names and
    // contents are never echoed.
    if parts.keys().any(|n| n.ends_with(".rels")) {
        let mut referenced = std::collections::BTreeSet::new();
        for (name, xml) in parts {
            if !name.ends_with(".rels") {
                continue;
            }
            // "ppt/_rels/presentation.xml.rels" resolves against "ppt/";
            // "ppt/slides/_rels/slide1.xml.rels" against "ppt/slides/";
            // "_rels/.rels" against the package root.
            let base = match name.find("/_rels/") {
                Some(idx) => &name[..idx + 1],
                None => "",
            };
            for chunk in xml.split("<Relationship").skip(1) {
                if chunk.contains("TargetMode=\"External\"") {
                    continue;
                }
                let targets = attr_values(chunk, "Target");
                let Some(target) = targets.first() else {
                    continue;
                };
                let target = xml_unescape(target);
                let target = target.split('#').next().unwrap_or("").trim();
                if target.is_empty() || target.contains("://") {
                    continue;
                }
                let joined = if let Some(abs) = target.strip_prefix('/') {
                    abs.to_string()
                } else {
                    format!("{base}{target}")
                };
                let mut segs: Vec<&str> = Vec::new();
                for seg in joined.split('/') {
                    match seg {
                        "" | "." => {}
                        ".." => {
                            segs.pop();
                        }
                        s => segs.push(s),
                    }
                }
                referenced.insert(segs.join("/"));
            }
        }
        // Category guard: minimal/hand-made packages sometimes omit the
        // relationships for a whole category (e.g. worksheets listed only
        // in workbook.xml). If nothing of a category is referenced at
        // all, do not claim its parts are orphaned.
        let category = |n: &str| -> Option<&'static str> {
            if n.starts_with("ppt/slides/slide") {
                Some("slides")
            } else if n.starts_with("ppt/notesSlides/") {
                Some("notes")
            } else if n.starts_with("xl/worksheets/") {
                Some("worksheets")
            } else if n.starts_with("word/header")
                || n.starts_with("word/footer")
                || n == "word/footnotes.xml"
                || n == "word/endnotes.xml"
            {
                Some("headers")
            } else if n.contains("/charts/chart") {
                Some("charts")
            } else {
                None
            }
        };
        let referenced_categories: std::collections::BTreeSet<&str> =
            referenced.iter().filter_map(|n| category(n)).collect();
        let orphaned = names
            .iter()
            .filter(|n| {
                let n = n.as_str();
                n.ends_with(".xml")
                    && category(n).is_some_and(|c| referenced_categories.contains(c))
                    && !referenced.contains(n)
            })
            .count();
        if orphaned > 0 {
            f.push(finding(
                Sev::High,
                "ORPHANED_PARTS",
                orphaned,
                "package",
                "orphaned content part(s) present (slide/worksheet/notes/header/chart no relationship points at); deleted content can still travel with the file".into(),
                "含孤儿内容部件（无任何关系指向的幻灯片/工作表/备注/页眉页脚/图表）；已删除内容仍可能随文件发出".into(),
                "save into a fresh file (or rebuild the deck/workbook) so deleted parts are not carried over",
                "另存到新文件（或重建演示/工作簿），避免带上已删除部件",
            ));
        }
    }

    // External relationships: classify, never echo the target.
    let (mut ext_local, mut ext_other) = (0usize, 0usize);
    for (name, xml) in parts {
        if !name.ends_with(".rels") {
            continue;
        }
        for chunk in xml.split("<Relationship").skip(1) {
            if !chunk.contains("TargetMode=\"External\"") {
                continue;
            }
            let target = attr_values(chunk, "Target").first().copied().unwrap_or("");
            let t = target.to_ascii_lowercase();
            let local = t.starts_with("file:")
                || t.contains(":\\")
                || t.starts_with("\\\\")
                || t.contains("/users/")
                || t.contains("/home/")
                || t.starts_with('/');
            if local {
                ext_local += 1;
            } else {
                ext_other += 1;
            }
        }
    }
    if ext_local > 0 {
        f.push(finding(
            Sev::Critical,
            "EXTERNAL_LOCAL_PATH",
            ext_local,
            "*.rels",
            "external link(s) point at a local file path; your folder/user name can leak".into(),
            "外部链接指向本地文件路径，可能泄漏你的目录/用户名".into(),
            "break external links and paste values before sending",
            "发送前断开外部链接并粘贴为数值",
        ));
    }
    if ext_other > 0 {
        f.push(finding(Sev::High, "EXTERNAL_LINK", ext_other, "*.rels",
            "external link(s) present; recipients may see broken-link prompts or fetch remote content".into(),
            "含外部链接，接收方可能看到断链提示或拉取远程内容".into(),
            "break links you do not intend to share",
            "断开不打算分享的链接"));
    }
    let ext_link_parts = has(&|n| n.starts_with("xl/externalLinks/"));
    if ext_link_parts > 0 && ext_local == 0 && ext_other == 0 {
        f.push(finding(
            Sev::High,
            "EXTERNAL_LINK",
            ext_link_parts,
            "xl/externalLinks/",
            "external workbook link part(s) present".into(),
            "含外部工作簿链接部件".into(),
            "break external links before sending",
            "发送前断开外部链接",
        ));
    }

    // External-link cached values (xl/externalLinks/*.xml <sheetData>):
    // Excel caches the last-seen cell values from the source workbook,
    // including cells no surviving formula references. Breaking the
    // link or deleting the formulas does not purge the cache, so
    // source data can travel even in a "values only" file. Count
    // cached cells only; values are never read into the report.
    let mut ext_cache_cells = 0usize;
    for (name, xml) in parts {
        if !(name.starts_with("xl/externalLinks/") && name.ends_with(".xml")) {
            continue;
        }
        for chunk in xml.split("<cell").skip(1) {
            match chunk.chars().next() {
                Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('>') => {}
                _ => continue,
            }
            if let Some(vi) = chunk.find("<v>") {
                let v = &chunk[vi + 3..];
                let vend = v.find("</v>").unwrap_or(v.len());
                if !v[..vend].trim().is_empty() {
                    ext_cache_cells += 1;
                }
            }
        }
    }
    if ext_cache_cells > 0 {
        f.push(finding(Sev::Warn, "EXTERNAL_LINK_CACHE", ext_cache_cells, "xl/externalLinks/",
            "cached value(s) from an external workbook present; source data travels even if the link is broken or the formulas were deleted (values not shown)".into(),
            "含外部工作簿的缓存值；即使链接已断开或公式已删，源数据仍会随文件发出（不回显具体值）".into(),
            "copy the visible sheets into a fresh workbook before sending, so the external cache is not carried over",
            "发送前将可见工作表复制到新工作簿，避免带上外部链接缓存"));
    }

    // Excel formulas that reach outside the workbook (worksheet <f>
    // bodies and defined-name formulas): DDE references
    // (server|'topic'!item) talk to another application and are a
    // classic prompt vector; WEBSERVICE()/RTD() fetch remote data on
    // recalc; HYPERLINK() to a local path leaks the folder/user name.
    // None of these create a .rels entry, so the external-link check
    // never sees them. (External-workbook references like [Book]Sheet!A1
    // are not counted here — externalLinks parts already cover them.)
    // Formulas are classified, never echoed; double-quoted string
    // literals are stripped before the DDE/function scan so text that
    // merely mentions WEBSERVICE( or |' stays quiet.
    let (mut formula_dde, mut formula_ext, mut formula_local) = (0usize, 0usize, 0usize);
    let mut formulas: Vec<String> = Vec::new();
    for (name, xml) in parts {
        if name.starts_with("xl/worksheets/") && name.ends_with(".xml") {
            let mut rest = xml.as_str();
            while let Some(i) = rest.find("<f") {
                let after = &rest[i + 2..];
                match after.chars().next() {
                    Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') => {}
                    _ => {
                        rest = after;
                        continue;
                    }
                }
                let Some(gt) = after.find('>') else { break };
                if after[..gt].ends_with('/') {
                    // Shared-formula follower: no body; the master counts.
                    rest = &after[gt + 1..];
                    continue;
                }
                let body = &after[gt + 1..];
                let Some(end) = body.find("</f>") else { break };
                formulas.push(xml_unescape(&body[..end]));
                rest = &body[end + 4..];
            }
        }
    }
    if let Some(wb) = parts.get("xl/workbook.xml") {
        for chunk in wb.split("<definedName").skip(1) {
            if chunk.starts_with('s') {
                continue;
            }
            let Some(gt) = chunk.find('>') else { continue };
            let body_end = chunk.find("</definedName>").unwrap_or(chunk.len());
            formulas.push(xml_unescape(&chunk[gt + 1..body_end]));
        }
    }
    for formula in &formulas {
        // Strip "..." literals ("" is an escaped quote) for the
        // DDE / fetch-function scan.
        let mut stripped = String::with_capacity(formula.len());
        let mut chars = formula.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                while let Some(c2) = chars.next() {
                    if c2 == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                }
                stripped.push_str("\"\"");
            } else {
                stripped.push(c);
            }
        }
        let upper = stripped.to_ascii_uppercase();
        if upper.contains("|'") || upper.contains("|\"") {
            formula_dde += 1;
            continue;
        }
        let fetch_fn = ["WEBSERVICE(", "RTD("].iter().any(|func| {
            upper.match_indices(func).any(|(i, _)| {
                // A longer function name ending in WEBSERVICE/RTD is a
                // different (user-defined) function; _xlfn.WEBSERVICE
                // has a dot before the name and still counts.
                i == 0
                    || !upper.as_bytes()[i - 1].is_ascii_alphanumeric()
                        && upper.as_bytes()[i - 1] != b'_'
            })
        });
        if fetch_fn {
            formula_ext += 1;
            continue;
        }
        // HYPERLINK("local path", ...): classify the first literal.
        let lower = formula.to_ascii_lowercase();
        if let Some(i) = lower.find("hyperlink(") {
            let boundary_ok = i == 0
                || (!lower.as_bytes()[i - 1].is_ascii_alphanumeric()
                    && lower.as_bytes()[i - 1] != b'_');
            if boundary_ok {
                let arg = formula[i + "hyperlink(".len()..].trim_start();
                if let Some(lit) = arg.strip_prefix('"') {
                    let target = lit.split('"').next().unwrap_or("").to_ascii_lowercase();
                    let drive = target.len() >= 3
                        && target.as_bytes()[0].is_ascii_alphabetic()
                        && target.as_bytes()[1] == b':'
                        && (target.as_bytes()[2] == b'\\' || target.as_bytes()[2] == b'/');
                    if target.starts_with("file:")
                        || drive
                        || target.starts_with("\\\\")
                        || target.starts_with('/')
                    {
                        formula_local += 1;
                    }
                }
            }
        }
    }
    if formula_dde > 0 {
        f.push(finding(Sev::Critical, "FORMULA_DDE", formula_dde, "xl/worksheets/ + xl/workbook.xml",
            "DDE formula(s) present; they pull data from another application and can prompt recipients (targets not shown)".into(),
            "含 DDE 公式；会从其他应用拉取数据，并可能向接收方弹窗（不回显目标）".into(),
            "replace DDE formulas with values before sending",
            "发送前将 DDE 公式替换为数值"));
    }
    if formula_local > 0 {
        f.push(finding(Sev::Critical, "FORMULA_LOCAL_PATH", formula_local, "xl/worksheets/ + xl/workbook.xml",
            "HYPERLINK formula(s) point at a local file path; your folder/user name can leak (targets not shown)".into(),
            "含指向本地文件路径的 HYPERLINK 公式；可能泄漏你的目录/用户名（不回显目标）".into(),
            "replace local-path hyperlinks with plain text or a shareable link before sending",
            "发送前将本地路径超链接替换为纯文本或可分享的链接"));
    }
    if formula_ext > 0 {
        f.push(finding(Sev::High, "FORMULA_EXTERNAL", formula_ext, "xl/worksheets/ + xl/workbook.xml",
            "WEBSERVICE/RTD formula(s) present; they fetch remote data when the workbook recalculates (targets not shown)".into(),
            "含 WEBSERVICE/RTD 公式；工作簿重算时会拉取远程数据（不回显目标）".into(),
            "replace fetching formulas with values, or confirm the remote source is meant to travel",
            "将拉取远程数据的公式替换为数值，或确认远程数据源可以随文件发出"));
    }

    // External data connections (xl/connections.xml): database / web / text
    // queries. Connection strings can carry server, database and file names —
    // and sometimes credentials. Classify only; never echo any value.
    if let Some(conn) = parts.get("xl/connections.xml") {
        let (mut cred, mut local, mut plain) = (0usize, 0usize, 0usize);
        for chunk in conn.split("<connection").skip(1) {
            // Skip the <connections> container element itself.
            if chunk.starts_with('s') {
                continue;
            }
            let c = chunk.to_ascii_lowercase();
            let has_cred = c.contains("password=")
                || c.contains("password =")
                || c.contains("pwd=")
                || c.contains("pwd =");
            let has_local = c.contains("file:")
                || c.contains(":\\")
                || c.contains("/users/")
                || c.contains("/home/")
                || c.contains("\\\\");
            if has_cred {
                cred += 1;
            } else if has_local {
                local += 1;
            } else {
                plain += 1;
            }
        }
        if cred > 0 {
            f.push(finding(Sev::Critical, "DATA_CONNECTION_CREDENTIAL", cred, "xl/connections.xml",
                "external data connection(s) whose connection string appears to embed a password; the credential travels with the file".into(),
                "外部数据连接的连接串疑似内嵌密码，凭据会随文件发出".into(),
                "remove the connection (Data > Queries & Connections) and rotate the exposed password",
                "删除该连接（数据 > 查询和连接），并更换已暴露的密码"));
        }
        if local > 0 {
            f.push(finding(Sev::Critical, "DATA_CONNECTION_LOCAL_PATH", local, "xl/connections.xml",
                "external data connection(s) point at a local file path; your folder/user name can leak".into(),
                "外部数据连接指向本地文件路径，可能泄漏你的目录/用户名".into(),
                "remove the connection or repoint it at a shareable source before sending",
                "发送前删除该连接，或改指向可分享的数据源"));
        }
        if plain > 0 {
            f.push(finding(Sev::High, "DATA_CONNECTION", plain, "xl/connections.xml",
                "external data connection(s) present (database/web/text query); server and database names travel, and recipients may be prompted to refresh".into(),
                "含外部数据连接（数据库/网页/文本查询）；服务器与数据库名会随文件发出，接收方可能被提示刷新".into(),
                "remove connections you do not intend to share, keeping values only",
                "删除不打算分享的连接，只保留数值"));
        }
    }

    // Excel sheets / rows / cols
    if let Some(wb) = parts.get("xl/workbook.xml") {
        let very = count_sub(wb, "state=\"veryHidden\"");
        let hidden = count_sub(wb, "state=\"hidden\"");
        if very > 0 {
            f.push(finding(
                Sev::Critical,
                "VERY_HIDDEN_SHEET",
                very,
                "xl/workbook.xml",
                "veryHidden worksheet(s); invisible in the UI but fully readable by recipients"
                    .into(),
                "含 veryHidden 工作表；界面里看不见，但接收方完全可读".into(),
                "delete hidden sheets you do not intend to share; hiding is not redaction",
                "删除不打算分享的隐藏表；隐藏不是脱敏",
            ));
        }
        if hidden > 0 {
            f.push(finding(
                Sev::High,
                "HIDDEN_SHEET",
                hidden,
                "xl/workbook.xml",
                "hidden worksheet(s) present".into(),
                "含隐藏工作表".into(),
                "delete or unhide intentionally before sending",
                "发送前删除，或确认有意保留",
            ));
        }

        // Defined names that point at hidden sheets keep hidden data reachable
        // (and reveal it exists) even though the sheet tab is invisible.
        // Sheet/defined names themselves are never echoed.
        let mut hidden_sheet_names: Vec<String> = Vec::new();
        for chunk in wb.split("<sheet ").skip(1) {
            let head = &chunk[..chunk.find('>').unwrap_or(chunk.len().min(300))];
            if head.contains("state=\"hidden\"") || head.contains("state=\"veryHidden\"") {
                if let Some(name) = attr_values(head, "name").first() {
                    hidden_sheet_names.push(xml_unescape(name).to_ascii_lowercase());
                }
            }
        }
        let (mut dn_hidden_ref, mut dn_hidden) = (0usize, 0usize);
        for chunk in wb.split("<definedName").skip(1) {
            // Skip the <definedNames> container element itself.
            if chunk.starts_with('s') {
                continue;
            }
            let Some(gt) = chunk.find('>') else { continue };
            let head = &chunk[..gt];
            if head.contains("hidden=\"1\"") || head.contains("hidden=\"true\"") {
                dn_hidden += 1;
            }
            if hidden_sheet_names.is_empty() {
                continue;
            }
            let body_end = chunk.find("</definedName>").unwrap_or(chunk.len());
            let body = xml_unescape(&chunk[gt + 1..body_end]).to_ascii_lowercase();
            let points_hidden = hidden_sheet_names.iter().any(|name| {
                let quoted = format!("'{}'", name.replace('\'', "''"));
                if body.contains(&format!("{quoted}!"))
                    || body.contains(&format!("{quoted}:"))
                    || body.contains(&format!(":{quoted}!"))
                {
                    return true;
                }
                // Unquoted Name! reference, but not as the tail of a longer
                // sheet name (hidden "Data" must not match "MyData!A1").
                let needle = format!("{name}!");
                let mut rest = body.as_str();
                while let Some(i) = rest.find(&needle) {
                    let before_ok = rest[..i]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
                    if before_ok {
                        return true;
                    }
                    rest = &rest[i + needle.len()..];
                }
                false
            });
            if points_hidden {
                dn_hidden_ref += 1;
            }
        }
        if dn_hidden_ref > 0 {
            f.push(finding(Sev::High, "DEFINED_NAME_HIDDEN_SHEET", dn_hidden_ref, "xl/workbook.xml",
                "defined name(s) point at hidden worksheet(s); hidden data stays reachable by name".into(),
                "有定义名称指向隐藏工作表，隐藏数据仍可按名称取到".into(),
                "delete defined names for sheets you do not intend to share (Formulas > Name Manager)",
                "删除不打算分享的工作表对应的定义名称（公式 > 名称管理器）"));
        }
        if dn_hidden > 0 {
            f.push(finding(
                Sev::Warn,
                "HIDDEN_DEFINED_NAME",
                dn_hidden,
                "xl/workbook.xml",
                "hidden defined name(s) present; they do not show in Name Manager by default"
                    .into(),
                "含隐藏的定义名称，默认不在名称管理器中显示".into(),
                "review hidden defined names before sending",
                "发送前检查隐藏的定义名称",
            ));
        }
    }
    let (mut hidden_rows, mut hidden_cols) = (0usize, 0usize);
    for (name, xml) in parts {
        if name.starts_with("xl/worksheets/") {
            for chunk in xml.split("<row").skip(1) {
                let head = &chunk[..chunk.find('>').unwrap_or(chunk.len().min(200))];
                if head.contains("hidden=\"1\"") || head.contains("hidden=\"true\"") {
                    hidden_rows += 1;
                }
            }
            for chunk in xml.split("<col").skip(1) {
                let head = &chunk[..chunk.find('>').unwrap_or(chunk.len().min(200))];
                if head.contains("hidden=\"1\"") || head.contains("hidden=\"true\"") {
                    hidden_cols += 1;
                }
            }
        }
    }
    if hidden_rows + hidden_cols > 0 {
        f.push(finding(Sev::High, "HIDDEN_ROWS_COLS", hidden_rows + hidden_cols, "xl/worksheets/",
            format!("{hidden_rows} hidden row(s) and {hidden_cols} hidden column(s); values still travel"),
            format!("{hidden_rows} 行、{hidden_cols} 列被隐藏，数值仍会随文件发出"),
            "delete hidden rows/columns you do not intend to share",
            "删除不打算分享的隐藏行列"));
    }

    // Comments / revisions / hidden text.
    // Match case-insensitively: modern Excel threaded comments live in
    // xl/threadedComments/threadedComment1.xml, which a lowercase
    // "comments" test silently missed. The comment-author parts
    // (word/people.xml, xl/persons/person.xml, ppt/commentAuthors.xml)
    // carry reviewer names and account ids even after the comments
    // themselves are deleted, so they are reported separately — count
    // only, never the names.
    let comments = has(&|n| n.to_ascii_lowercase().contains("comments") && n.ends_with(".xml"));
    if comments > 0 {
        f.push(finding(
            Sev::High,
            "COMMENTS",
            comments,
            "comments",
            "comment part(s) present (incl. threaded comments); review comments travel with the file".into(),
            "含批注部件（含现代 threaded comments 线程批注），审阅批注会随文件发出".into(),
            "resolve and delete comments before sending",
            "发送前处理并删除批注",
        ));
    }
    let comment_authors = has(&|n| {
        matches!(
            n,
            "word/people.xml" | "xl/persons/person.xml" | "ppt/commentAuthors.xml"
        )
    });
    if comment_authors > 0 {
        f.push(finding(
            Sev::Warn,
            "COMMENT_AUTHORS",
            comment_authors,
            "people/persons/commentAuthors",
            "comment-author identity part(s) present; reviewer names/account ids travel even if comments were deleted (values not shown)".into(),
            "含批注作者身份部件；即使批注已删，审阅者姓名/账号标识仍会随文件发出（不回显具体值）".into(),
            "remove comments and reviewer identities (Document Inspector) before sending",
            "发送前删除批注与审阅者身份信息（如用文档检查器）",
        ));
    }
    // Revisions and hidden text live not only in the body: headers, footers,
    // footnotes, endnotes and the glossary part carry them too, and Word's
    // "accept all" in the body view is easy to mistake for the whole file.
    // styles.xml is excluded: a <w:vanish/> there defines a hidden *style*,
    // not hidden text. "<w:ins " keeps its trailing space so field
    // instructions (<w:instrText>) are never miscounted as insertions.
    let (mut rev, mut vanish) = (0usize, 0usize);
    for (name, xml) in parts {
        if !name.starts_with("word/") || !name.ends_with(".xml") || name == "word/styles.xml" {
            continue;
        }
        rev += count_sub(xml, "<w:ins ")
            + count_sub(xml, "<w:ins>")
            + count_sub(xml, "<w:del ")
            + count_sub(xml, "<w:del>")
            + count_sub(xml, "<w:moveFrom ")
            + count_sub(xml, "<w:moveTo ");
        vanish += count_sub(xml, "<w:vanish");
    }
    if rev > 0 {
        f.push(finding(
            Sev::High,
            "TRACKED_CHANGES",
            rev,
            "word/",
            "unaccepted tracked change(s) in body, headers/footers, or notes; deleted text may still be recoverable".into(),
            "正文、页眉页脚或脚注/尾注中含未接受的修订记录，被删文字可能仍可恢复".into(),
            "accept/reject all changes (including headers and footnotes), then save a clean copy",
            "接受/拒绝全部修订（包括页眉与脚注）后另存干净副本",
        ));
    }
    if vanish > 0 {
        f.push(finding(
            Sev::Warn,
            "HIDDEN_TEXT",
            vanish,
            "word/",
            "hidden-text run(s) present in body, headers/footers, or notes".into(),
            "正文、页眉页脚或脚注/尾注中含隐藏文字".into(),
            "remove hidden text or make it visible intentionally",
            "删除隐藏文字，或确认有意保留",
        ));
    }

    // PowerPoint
    let notes = has(&|n| n.starts_with("ppt/notesSlides/") && n.ends_with(".xml"));
    if notes > 0 {
        f.push(finding(
            Sev::High,
            "SPEAKER_NOTES",
            notes,
            "ppt/notesSlides/",
            "speaker notes present; your talk track travels with the deck".into(),
            "含演讲者备注，你的讲稿会随演示文件发出".into(),
            "send a notes-free copy if notes are private",
            "备注私密时发送无备注副本",
        ));
    }
    let mut hidden_slides = 0usize;
    for (name, xml) in parts {
        if name.starts_with("ppt/slides/slide") {
            let head = &xml[..xml.len().min(600)];
            if head.contains("show=\"0\"") {
                hidden_slides += 1;
            }
        }
    }
    if let Some(pres) = parts.get("ppt/presentation.xml") {
        hidden_slides += count_sub(pres, "show=\"0\"");
    }
    if hidden_slides > 0 {
        f.push(finding(
            Sev::High,
            "HIDDEN_SLIDE",
            hidden_slides,
            "ppt/slides/",
            "hidden slide(s) present".into(),
            "含隐藏幻灯片".into(),
            "delete hidden slides you do not intend to share",
            "删除不打算分享的隐藏幻灯片",
        ));
    }

    // Metadata (presence only, values never echoed)
    let mut meta: Vec<&str> = Vec::new();
    if let Some(core) = parts.get("docProps/core.xml") {
        for (tag, label) in [
            ("dc:creator", "author"),
            ("cp:lastModifiedBy", "last-modified-by"),
            ("dc:title", "title"),
            ("dc:subject", "subject"),
            ("cp:category", "category"),
            ("dc:description", "description"),
            ("cp:keywords", "keywords"),
        ] {
            if element_nonempty(core, tag) {
                meta.push(label);
            }
        }
    }
    if let Some(app) = parts.get("docProps/app.xml") {
        for (tag, label) in [
            ("Company", "company"),
            ("Manager", "manager"),
            ("Template", "template"),
            // A hyperlink base is often a local or intranet path.
            ("HyperlinkBase", "hyperlink-base"),
        ] {
            if element_nonempty(app, tag) {
                meta.push(label);
            }
        }
    }
    if !meta.is_empty() {
        let meta_zh: Vec<&str> = meta
            .iter()
            .map(|label| match *label {
                "author" => "作者",
                "last-modified-by" => "最后修改者",
                "title" => "标题",
                "subject" => "主题",
                "category" => "类别",
                "description" => "说明",
                "keywords" => "关键词",
                "company" => "公司",
                "manager" => "经理",
                "template" => "模板",
                "hyperlink-base" => "超链接基准",
                other => other,
            })
            .collect();
        f.push(finding(
            Sev::Warn,
            "METADATA",
            meta.len(),
            "docProps/",
            format!(
                "document metadata present ({}); values not shown",
                meta.join(", ")
            ),
            format!("含文档元数据（{}），不回显具体值", meta_zh.join("、")),
            "clear document properties if they should not travel",
            "如不应随文件发出，清除文档属性",
        ));
    }
    // Custom document properties (docProps/custom.xml): free-form name/value
    // pairs set by templates, SharePoint, or DLP tooling. They are invisible
    // in the document body, and both the names and the values can carry
    // internal labels — so only the count is reported, never either.
    if let Some(custom) = parts.get("docProps/custom.xml") {
        // "<property " / "<property>" only; the <Properties> container is
        // capitalised and never matches.
        let props = count_sub(custom, "<property ") + count_sub(custom, "<property>");
        if props > 0 {
            f.push(finding(
                Sev::Warn,
                "CUSTOM_PROPERTIES",
                props,
                "docProps/custom.xml",
                "custom document propert(ies) present; names and values are not shown, but both travel with the file".into(),
                "含自定义文档属性；名称与值均不回显，但都会随文件发出".into(),
                "review custom properties (File > Info > Properties) and remove any that should not travel",
                "检查自定义属性（文件 > 信息 > 属性），删除不应随文件发出的项",
            ));
        }
    }
    if has(&|n| n.starts_with("docProps/thumbnail")) > 0 {
        f.push(finding(
            Sev::Warn,
            "THUMBNAIL",
            1,
            "docProps/thumbnail",
            "preview thumbnail embedded; it may show an older first page".into(),
            "含预览缩略图，可能显示旧版首页".into(),
            "re-save the file to refresh or remove the thumbnail",
            "重新保存以刷新或移除缩略图",
        ));
    }

    f.sort_by(|a, b| b.sev.cmp(&a.sev).then(a.code.cmp(b.code)));
    Ok(Report {
        kind,
        parts: names.len(),
        findings: f,
    })
}

// ---------- output ----------

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn verdict(r: &Report) -> &'static str {
    if r.findings.iter().any(|x| x.sev >= Sev::High) {
        "do-not-send"
    } else if r.findings.iter().any(|x| x.sev == Sev::Warn) {
        "review"
    } else {
        "clean"
    }
}

fn verdict_label(r: &Report, zh: bool) -> String {
    if !zh {
        return verdict(r).to_string();
    }
    // Chinese verdict first, stable English code kept for scripts/agents
    // reading the human report.
    let word = match verdict(r) {
        "do-not-send" => "不要发送",
        "review" => "需复核",
        _ => "通过",
    };
    format!("{word}（{}）", verdict(r))
}

/// JSON report. Field names and `severity`/`verdict` values stay English
/// in both languages (stable for machines); `message`/`fix` are English
/// and `message_zh`/`fix_zh` Chinese, always both present.
fn json_report(file: &str, r: &Report) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"tool\": \"sendvet\", \"version\": \"{VERSION}\",\n"
    ));
    out.push_str(&format!(
        "  \"file\": \"{}\", \"kind\": \"{}\", \"parts\": {}, \"verdict\": \"{}\",\n",
        json_escape(file),
        r.kind,
        r.parts,
        verdict(r)
    ));
    out.push_str("  \"findings\": [\n");
    for (i, x) in r.findings.iter().enumerate() {
        let comma = if i + 1 < r.findings.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{\"severity\": \"{}\", \"code\": \"{}\", \"count\": {}, \"location\": \"{}\", \"message\": \"{}\", \"message_zh\": \"{}\", \"fix\": \"{}\", \"fix_zh\": \"{}\"}}{}\n",
            x.sev.as_str(),
            x.code,
            x.count,
            json_escape(&x.location),
            json_escape(&x.en),
            json_escape(&x.zh),
            json_escape(x.fix_en),
            json_escape(x.fix_zh),
            comma
        ));
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

fn human_report(file: &str, r: &Report, zh: bool) -> String {
    let mut out = String::new();
    if zh {
        out.push_str(&format!(
            "sendvet 体检报告 {file}（{}，{} 个部件）\n",
            r.kind, r.parts
        ));
    } else {
        out.push_str(&format!(
            "sendvet check {file} ({}, {} parts)\n",
            r.kind, r.parts
        ));
    }
    if r.findings.is_empty() {
        out.push_str(t(
            zh,
            "✓ No hidden content found. That is not a guarantee of safety — file contents themselves were not inspected.\n",
            "✓ 通过：未发现隐藏内容。这不等于绝对安全——文件内容本身没有检查，发送前仍请确认来源与收件人。\n",
        ));
        out.push_str(&format!(
            "{}: {}\n",
            t(zh, "verdict", "结论"),
            verdict_label(r, zh)
        ));
        return out;
    }
    for x in &r.findings {
        let mark = match x.sev {
            Sev::Critical => "✗",
            Sev::High => "✗",
            Sev::Warn => "!",
            Sev::Info => "·",
        };
        if zh {
            out.push_str(&format!(
                "{mark} [{}] {} ×{} — {}\n",
                x.sev.label(true),
                x.code,
                x.count,
                x.zh
            ));
            out.push_str(&format!("    修复建议：{}\n", x.fix_zh));
        } else {
            out.push_str(&format!(
                "{mark} [{}] {} ×{} — {}\n",
                x.sev.label(false),
                x.code,
                x.count,
                x.en
            ));
            out.push_str(&format!("    fix: {}\n", x.fix_en));
        }
    }
    out.push_str(&format!(
        "{}: {}\n",
        t(zh, "verdict", "结论"),
        verdict_label(r, zh)
    ));
    out
}

/// Chinese rendering of the internal (English) error strings produced by
/// the zip reader and the analyser. Unknown messages fall back to a
/// Chinese frame around the original detail, never to bare English.
fn error_zh(msg: &str) -> String {
    let exact = match msg {
        "file too small to be an OOXML (zip) package" => {
            Some("文件太小，不像是 OOXML（zip）包".to_string())
        }
        "not a zip/OOXML package (no end-of-central-directory)" => {
            Some("不是 zip/OOXML 包（找不到中央目录结尾）".to_string())
        }
        "corrupt zip" => Some("zip 包已损坏".to_string()),
        "corrupt zip (central directory out of bounds)" => {
            Some("zip 包已损坏（中央目录越界）".to_string())
        }
        "corrupt zip (bad central directory entry)" => {
            Some("zip 包已损坏（中央目录条目无效）".to_string())
        }
        "corrupt zip (name out of bounds)" => {
            Some("zip 包已损坏（文件名越界）".to_string())
        }
        "corrupt zip (part out of bounds)" => {
            Some("zip 包已损坏（部件越界）".to_string())
        }
        "unsupported: not a docx/xlsx/pptx OOXML package (PDF and legacy .doc/.xls/.ppt are not checked)" => {
            Some("不支持：不是 docx/xlsx/pptx 的 OOXML 包（PDF 与旧版 .doc/.xls/.ppt 不检查）".to_string())
        }
        _ => None,
    };
    if let Some(s) = exact {
        return s;
    }
    if let Some(rest) = msg.strip_prefix("too many parts (") {
        if let Some(n) = rest.strip_suffix("), refusing") {
            return format!("部件太多（{n} 个），拒绝检查");
        }
    }
    if let Some(name) = msg
        .strip_prefix("corrupt zip (bad local header for ")
        .and_then(|r| r.strip_suffix(')'))
    {
        return format!("zip 包已损坏（{name} 的本地文件头无效）");
    }
    if let Some(rest) = msg.strip_prefix("cannot inflate ") {
        if let Some((name, detail)) = rest.split_once(": ") {
            return format!("无法解压 {name}：{detail}");
        }
    }
    if let Some(rest) = msg.strip_prefix("unsupported compression method ") {
        if let Some((method, name)) = rest.split_once(" in ") {
            return format!("{name} 使用了不支持的压缩方法 {method}");
        }
    }
    format!("检查失败：{msg}")
}

fn error_text(msg: &str, zh: bool) -> String {
    if zh {
        error_zh(msg)
    } else {
        msg.to_string()
    }
}

/// Chinese phrase for an OS read failure (the raw OS string is kept in
/// English mode only).
fn io_error_zh(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::NotFound => "文件不存在",
        ErrorKind::PermissionDenied => "没有读取权限",
        ErrorKind::IsADirectory => "这是目录，不是文件",
        ErrorKind::NotADirectory => "路径中有不是目录的部分",
        _ => "读取失败",
    }
}

const HELP_EN: &str = "\
sendvet — before you send that Office file, check what is still hiding inside.

USAGE:
  sendvet check <file.docx|file.xlsx|file.pptx> [--json] [--fail-on warn|high|critical] [--lang en|zh]
  sendvet mcp [--lang en|zh]   MCP server over stdio (tool: check_office_file)
  sendvet --help [--lang en|zh]
  sendvet --version

Options:
  --json                    machine-readable JSON report (field names stay English;
                            findings carry both message/fix and message_zh/fix_zh)
  --fail-on warn|high|critical
                            lowest severity that exits 1 (default: high)
  --lang en|zh              interface language for help, the human report and
                            errors; may appear anywhere. Default: follow the
                            locale (LC_ALL > LC_MESSAGES > LANG; a value
                            containing zh means Chinese, otherwise English)

Checks (read-only, sensitive values are never echoed):
  veryHidden/hidden sheets, hidden rows/columns, defined names pointing at
  hidden sheets, external data connections (embedded passwords, local paths),
  tracked changes (body, headers/footers, footnotes), comments (incl. threaded),
  comment-author identities, hidden slides, speaker notes, PivotTable cache,
  external links (local paths), macros, embedded objects, custom XML, custom
  document properties, metadata, ActiveX controls, slicer/timeline caches,
  Word document variables, Excel revision logs, Word glossary/building
  blocks, printer settings, digital signatures, PowerPoint custom tags,
  Word mail-merge data sources (embedded passwords), chart data caches,
  embedded fonts, custom UI parts, Excel file-sharing identity, Word field
  codes fetching external/local content (incl. DDE), Office add-ins
  (webextensions), protection password hashes, workbook absolute path,
  unused shared strings (deleted cell text), orphaned content parts
  (deleted slides/sheets still in the package), embedded data model
  (Power Pivot), query tables, cropped images (full original still in
  the file), alternative text, data-validation prompts, hidden sheet
  names in metadata (TitlesOfParts), Excel formulas reaching outside the
  workbook (DDE, WEBSERVICE/RTD fetching, HYPERLINK to a local path),
  image metadata and comments (EXIF/GPS/XMP, JPEG/PNG/GIF text),
  hidden shapes, hyperlink tooltips, external-link cached values.

Exit codes: 0 = nothing at/above --fail-on (default high), 1 = findings block sending,
2 = usage error or unsupported file. PDF and legacy .doc/.xls/.ppt are not checked.
Not an antivirus, not a cleaner: it reports, you decide.
";

const HELP_ZH: &str = "\
sendvet — 发送 Office 文件之前，先查清里面还藏着什么。

用法：
  sendvet check <文件.docx|文件.xlsx|文件.pptx> [--json] [--fail-on warn|high|critical] [--lang en|zh]
  sendvet mcp [--lang en|zh]   stdio 上的 MCP 服务器（工具：check_office_file）
  sendvet --help [--lang en|zh]
  sendvet --version

选项：
  --json                    输出机器可读的 JSON 报告（字段名保持英文；
                            发现项同时带 message/fix 与 message_zh/fix_zh）
  --fail-on warn|high|critical
                            使退出码为 1 的最低严重程度（默认 high 高）
  --lang en|zh              界面语言（help、人类报告、错误信息），可出现在
                            任意位置。默认跟随 locale（LC_ALL > LC_MESSAGES
                            > LANG，首个非空值含 zh 为中文，否则英文）

检查项（只读，敏感值绝不回显）：
  veryHidden/隐藏工作表、隐藏行列、指向隐藏表的定义名称、
  外部数据连接（内嵌密码、本地路径）、修订（正文、页眉页脚、脚注）、
  批注（含 threaded 线程批注）、批注作者身份、隐藏幻灯片、演讲者备注、
  数据透视表缓存、外部链接（本地路径）、宏、嵌入对象、custom XML、
  自定义文档属性、元数据、ActiveX 控件、切片器/时间线缓存、
  Word 文档变量、Excel 修订日志、Word 术语表/构建基块、打印机设置、
  数字签名、PowerPoint 自定义标记、Word 邮件合并数据源（内嵌密码）、
  图表数据缓存、嵌入字体、自定义 UI 部件、Excel 文件共享身份、
  拉取外部/本地内容的 Word 域代码（含 DDE）、Office 加载项
  （webextensions）、保护密码哈希、工作簿绝对路径、
  未使用的共享字符串（已删除的单元格文字）、孤儿内容部件
  （已删除的幻灯片/工作表仍在包里）、嵌入数据模型（Power Pivot）、
  查询表、裁剪图片（完整原图仍在文件里）、替代文本、数据验证提示、
  元数据中的隐藏表名（TitlesOfParts）、伸出工作簿之外的 Excel 公式
  （DDE、WEBSERVICE/RTD 拉取、HYPERLINK 指向本地路径）、
  图片元数据与注释（EXIF/GPS/XMP、JPEG/PNG/GIF 文本）、
  隐藏形状、超链接工具提示、外部链接缓存值。

严重程度：严重 critical > 高 high > 警告 warn > 提示 info。
退出码：0 = 没有达到 --fail-on 阈值的发现（默认 high），
1 = 发现项拦截发送，2 = 用法错误或文件不受支持。
PDF 与旧版 .doc/.xls/.ppt 不检查。不是杀毒软件，也不是清理工具：
它只出报告，发不发由你决定。
";

fn help(zh: bool) -> &'static str {
    if zh {
        HELP_ZH
    } else {
        HELP_EN
    }
}

fn usage_error(msg: &str, zh: bool) -> ExitCode {
    eprintln!("sendvet: {msg}");
    eprint!("{}", help(zh));
    ExitCode::from(2)
}

/// Read and check one Office file. Shared by `check` and the MCP tool so
/// both return exactly the same report. Read-only; the error string is
/// already localised and never contains sensitive values from the file.
fn check_file(file: &str, zh: bool) -> Result<Report, String> {
    let meta = std::fs::metadata(file).map_err(|e| {
        if zh {
            format!("无法读取 {file}：{}", io_error_zh(&e))
        } else {
            format!("cannot read {file}: {e}")
        }
    })?;
    if meta.len() > MAX_FILE {
        return Err(if zh {
            format!("文件太大（{} 字节），拒绝检查", meta.len())
        } else {
            format!("file too large ({} bytes), refusing", meta.len())
        });
    }
    let data = std::fs::read(file).map_err(|e| {
        if zh {
            format!("无法读取 {file}：{}", io_error_zh(&e))
        } else {
            format!("cannot read {file}: {e}")
        }
    })?;
    let entries = parse_central(&data).map_err(|e| error_text(&e, zh))?;
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    let mut parts: BTreeMap<String, String> = BTreeMap::new();
    let mut media: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_read: u64 = 0;
    for e in &entries {
        if e.name.ends_with('/') {
            continue;
        }
        if is_image_part(&e.name) {
            // Metadata lives in the image header; a bounded head read is
            // enough and keeps huge photos cheap. An unreadable image
            // part must not block the rest of the check.
            const MAX_IMAGE_HEAD: u64 = 4 * 1024 * 1024;
            total_read += e.uncomp_size.min(MAX_IMAGE_HEAD);
            if total_read > MAX_TOTAL_READ {
                return Err(t(
                    zh,
                    "package expands too large, refusing",
                    "包解压后太大，拒绝检查",
                )
                .to_string());
            }
            if let Ok(bytes) = read_part_capped(&data, e, MAX_IMAGE_HEAD) {
                media.insert(e.name.clone(), bytes);
            }
            continue;
        }
        if !is_text_part(&e.name) {
            continue;
        }
        total_read += e.uncomp_size.min(MAX_PART_READ);
        if total_read > MAX_TOTAL_READ {
            return Err(t(
                zh,
                "package expands too large, refusing",
                "包解压后太大，拒绝检查",
            )
            .to_string());
        }
        let bytes = read_part(&data, e).map_err(|err| error_text(&err, zh))?;
        parts.insert(e.name.clone(), String::from_utf8_lossy(&bytes).into_owned());
    }
    analyze_with_media(&names, &parts, &media).map_err(|e| error_text(&e, zh))
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    // `--lang` is honoured anywhere, including next to `--help` and on
    // error paths; an invalid value is reported in the locale language.
    let (explicit, args) = match extract_lang(&raw_args) {
        Ok(pair) => pair,
        Err(()) => {
            let zh = locale_zh();
            eprintln!(
                "sendvet: {}",
                t(zh, "--lang needs en|zh", "--lang 需要 en 或 zh")
            );
            return ExitCode::from(2);
        }
    };
    let zh = explicit.unwrap_or_else(locale_zh);

    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") || args[0] == "help" {
        print!("{}", help(zh));
        return ExitCode::from(0);
    }
    if args[0] == "--version" || args[0] == "-V" {
        println!("sendvet {VERSION}");
        return ExitCode::from(0);
    }
    if args[0] == "mcp" {
        if args.len() > 1 {
            return usage_error(
                &format!(
                    "{} {}",
                    t(zh, "unexpected extra argument", "多余的参数"),
                    args[1]
                ),
                zh,
            );
        }
        return run_mcp(zh);
    }
    if args[0] != "check" {
        return usage_error(
            &format!("{} {}", t(zh, "unknown command", "未知命令"), args[0]),
            zh,
        );
    }

    let mut file: Option<String> = None;
    let mut json = false;
    let mut fail_on = Sev::High;
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--json" => json = true,
            "--fail-on" => {
                i += 1;
                match args.get(i).and_then(|s| Sev::parse(s)) {
                    Some(s) => fail_on = s,
                    None => {
                        eprintln!(
                            "sendvet: {}",
                            t(
                                zh,
                                "--fail-on needs warn|high|critical",
                                "--fail-on 需要 warn、high 或 critical"
                            )
                        );
                        return ExitCode::from(2);
                    }
                }
            }
            _ if arg.starts_with("--fail-on=") => match Sev::parse(&arg["--fail-on=".len()..]) {
                Some(s) => fail_on = s,
                None => {
                    eprintln!(
                        "sendvet: {}",
                        t(
                            zh,
                            "--fail-on needs warn|high|critical",
                            "--fail-on 需要 warn、high 或 critical"
                        )
                    );
                    return ExitCode::from(2);
                }
            },
            _ if arg.starts_with('-') && arg != "-" => {
                eprintln!("sendvet: {} {arg}", t(zh, "unknown argument", "未知参数"));
                return ExitCode::from(2);
            }
            _ => {
                if file.is_some() {
                    eprintln!(
                        "sendvet: {} {arg}",
                        t(zh, "unexpected extra argument", "多余的参数")
                    );
                    return ExitCode::from(2);
                }
                file = Some(arg.to_string());
            }
        }
        i += 1;
    }
    let file = match file {
        Some(f) => f,
        None => {
            return usage_error(t(zh, "check needs a file", "check 需要一个文件"), zh);
        }
    };

    let report = match check_file(&file, zh) {
        Ok(r) => r,
        Err(msg) => {
            eprintln!("sendvet: {msg}");
            return ExitCode::from(2);
        }
    };
    if json {
        print!("{}", json_report(&file, &report));
    } else {
        print!("{}", human_report(&file, &report, zh));
    }
    if report.findings.iter().any(|x| x.sev >= fail_on) {
        ExitCode::from(1)
    } else {
        ExitCode::from(0)
    }
}

// ---------------------------------------------------------------------------
// MCP over stdio (newline-delimited JSON-RPC 2.0)
// ---------------------------------------------------------------------------
//
// `sendvet mcp [--lang zh|en]` serves one read-only tool,
// `check_office_file`, returning exactly the `check --json` report (as
// both text content and structuredContent). Findings are a successful
// result — read `verdict` (`clean` / `review` / `do-not-send`); only a
// file that could not be checked at all is `isError`. Sensitive values
// are never echoed, same as the CLI. Nothing is written to stdout except
// protocol messages.

/// MCP protocol versions this server speaks, newest first. Negotiation:
/// echo the client's version when we know it, otherwise answer with the
/// newest we support (the client then decides whether to proceed).
const MCP_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn run_mcp(zh: bool) -> ExitCode {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle_rpc(&line, zh) {
            let _ = writeln!(stdout, "{response}");
            let _ = stdout.flush();
        }
    }
    ExitCode::SUCCESS
}

fn rpc_result(id: &json::Value, result_json: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
        id.to_string_compact(),
        result_json
    )
}

fn rpc_error(id: &json::Value, code: i64, message: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":{},\"message\":\"{}\"}}}}",
        id.to_string_compact(),
        code,
        json::escape(message)
    )
}

fn handle_rpc(line: &str, zh: bool) -> Option<String> {
    let req = match json::parse(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(rpc_error(
                &json::Value::Null,
                -32700,
                &format!("{}: {e}", t(zh, "parse error", "解析错误")),
            ));
        }
    };
    if !matches!(req, json::Value::Obj(_)) {
        return Some(rpc_error(
            &json::Value::Null,
            -32600,
            t(zh, "invalid request", "无效请求"),
        ));
    }
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = req.get("id").cloned().unwrap_or(json::Value::Null);
    let is_notification = req.get("id").is_none();
    match method {
        "initialize" => {
            let proto = match req
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(|p| p.as_str())
            {
                Some(v) if MCP_VERSIONS.contains(&v) => v,
                _ => MCP_VERSIONS[0],
            };
            Some(rpc_result(
                &id,
                &format!(
                    "{{\"protocolVersion\":\"{proto}\",\"capabilities\":{{\"tools\":{{\"listChanged\":false}}}},\"serverInfo\":{{\"name\":\"sendvet\",\"version\":\"{VERSION}\"}},\"instructions\":\"{}\"}}",
                    json::escape(t(
                        zh,
                        "Read-only pre-send leak check for docx/xlsx/pptx. Call check_office_file with a path before sending, sharing or uploading an Office file; verdict do-not-send means stop and ask the user. Sensitive values are never echoed.",
                        "发送前只读体检 docx/xlsx/pptx。发送、分享或上传 Office 文件前，先用路径调用 check_office_file；verdict 为 do-not-send 时停下并询问用户。敏感值绝不回显。",
                    ))
                ),
            ))
        }
        "ping" => Some(rpc_result(&id, "{}")),
        "tools/list" => Some(rpc_result(&id, tools_list(zh))),
        "tools/call" => Some(handle_tool_call(&id, req.get("params"), zh)),
        m if m.starts_with("notifications/") => None,
        _ => {
            if is_notification {
                None
            } else {
                Some(rpc_error(
                    &id,
                    -32601,
                    &format!("{}: {method}", t(zh, "method not found", "方法不存在")),
                ))
            }
        }
    }
}

/// Tool description: Chinese first by default (`--lang zh` or a Chinese
/// locale), English first with `--lang en`; both languages always present.
fn tools_list(zh: bool) -> &'static str {
    if zh {
        TOOLS_LIST_ZH
    } else {
        TOOLS_LIST_EN
    }
}

const TOOLS_LIST_ZH: &str = r#"{"tools":[{"name":"check_office_file","description":"发送 Office 文件（docx/xlsx/pptx）之前只读体检里面藏着什么：veryHidden/隐藏工作表、隐藏行列、未接受修订、批注与作者身份、隐藏幻灯片、演讲者备注、透视缓存、外部链接/数据连接（内嵌密码、本地路径）、宏、嵌入对象、元数据等。返回与 CLI --json 同语义的报告（verdict: clean/review/do-not-send；do-not-send 时不要发送，先问用户）。只报类型/数量/位置，敏感值绝不回显，绝不修改文件；不是杀毒软件，也不清理文件，PDF 不检查。 | Read-only pre-send leak check for an Office file (docx/xlsx/pptx): veryHidden/hidden sheets, hidden rows/columns, unaccepted revisions, comments and author identities, hidden slides, speaker notes, pivot caches, external links/data connections (embedded passwords, local paths), macros, embedded objects, metadata and more. Returns the same report as CLI --json (verdict: clean/review/do-not-send; on do-not-send, stop and ask the user). Type/count/location only — sensitive values are never echoed and the file is never modified. Not an antivirus, not a cleaner; PDFs are not checked.","inputSchema":{"type":"object","properties":{"path":{"type":"string","description":"要体检的一个 Office 文件路径（.docx/.xlsx/.pptx）| Path to one Office file to check (.docx/.xlsx/.pptx)"}},"required":["path"],"additionalProperties":false},"annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}}]}"#;

const TOOLS_LIST_EN: &str = r#"{"tools":[{"name":"check_office_file","description":"Read-only pre-send leak check for an Office file (docx/xlsx/pptx): veryHidden/hidden sheets, hidden rows/columns, unaccepted revisions, comments and author identities, hidden slides, speaker notes, pivot caches, external links/data connections (embedded passwords, local paths), macros, embedded objects, metadata and more. Returns the same report as CLI --json (verdict: clean/review/do-not-send; on do-not-send, stop and ask the user). Type/count/location only — sensitive values are never echoed and the file is never modified. Not an antivirus, not a cleaner; PDFs are not checked. | 发送 Office 文件（docx/xlsx/pptx）之前只读体检里面藏着什么：veryHidden/隐藏工作表、隐藏行列、未接受修订、批注与作者身份、隐藏幻灯片、演讲者备注、透视缓存、外部链接/数据连接（内嵌密码、本地路径）、宏、嵌入对象、元数据等。返回与 CLI --json 同语义的报告（verdict: clean/review/do-not-send；do-not-send 时不要发送，先问用户）。只报类型/数量/位置，敏感值绝不回显，绝不修改文件；不是杀毒软件，也不清理文件，PDF 不检查。","inputSchema":{"type":"object","properties":{"path":{"type":"string","description":"Path to one Office file to check (.docx/.xlsx/.pptx) | 要体检的一个 Office 文件路径（.docx/.xlsx/.pptx）"}},"required":["path"],"additionalProperties":false},"annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}}]}"#;

fn tool_error(id: &json::Value, message: &str) -> String {
    rpc_result(
        id,
        &format!(
            "{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":true}}",
            json::escape(message)
        ),
    )
}

fn handle_tool_call(id: &json::Value, params: Option<&json::Value>, zh: bool) -> String {
    // Every tools/call failure is an isError result, never a crash and
    // never a protocol error the client might mistake for a dead server.
    let params = match params {
        Some(p) => p,
        None => return tool_error(id, t(zh, "missing params", "缺少 params")),
    };
    let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
    if name != "check_office_file" {
        return tool_error(
            id,
            &format!("{}: {name}", t(zh, "unknown tool", "未知工具")),
        );
    }
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or(json::Value::Null);
    let path = match args.get("path") {
        Some(json::Value::Str(p)) if !p.is_empty() => p.clone(),
        Some(json::Value::Str(_)) | None => {
            return tool_error(
                id,
                t(
                    zh,
                    "check_office_file needs a path",
                    "check_office_file 需要 path（要体检的文件路径）",
                ),
            )
        }
        Some(_) => {
            return tool_error(
                id,
                t(
                    zh,
                    "check_office_file path must be a string",
                    "check_office_file 的 path 必须是字符串",
                ),
            )
        }
    };
    match check_file(&path, zh) {
        Ok(report) => {
            let report_json = json_report(&path, &report);
            // structuredContent must be compact: the pretty CLI report is
            // multi-line and would break newline-delimited framing.
            let compact = json::parse(&report_json)
                .map(|v| v.to_string_compact())
                .unwrap_or_else(|_| "{}".to_string());
            rpc_result(
                id,
                &format!(
                    "{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"structuredContent\":{},\"isError\":false}}",
                    json::escape(report_json.trim_end()),
                    compact
                ),
            )
        }
        Err(msg) => tool_error(id, &msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(pairs: &[(&str, &str)]) -> (Vec<String>, BTreeMap<String, String>) {
        let names = pairs.iter().map(|(n, _)| n.to_string()).collect();
        let map = pairs
            .iter()
            .map(|(n, c)| (n.to_string(), c.to_string()))
            .collect();
        (names, map)
    }

    #[test]
    fn clean_xlsx_passes() {
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><sheets><sheet name=\"S\"/></sheets></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert_eq!(verdict(&r), "clean");
    }

    #[test]
    fn very_hidden_sheet_is_critical() {
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<sheet name=\"cost\" state=\"veryHidden\"/>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(r
            .findings
            .iter()
            .any(|x| x.code == "VERY_HIDDEN_SHEET" && x.sev == Sev::Critical));
    }

    #[test]
    fn revisions_and_comments_found() {
        let (n, p) = parts(&[
            (
                "word/document.xml",
                "<w:ins w:id=\"1\"/><w:del w:id=\"2\"/>",
            ),
            ("word/comments.xml", "<w:comments/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(r
            .findings
            .iter()
            .any(|x| x.code == "TRACKED_CHANGES" && x.count == 2));
        assert!(r.findings.iter().any(|x| x.code == "COMMENTS"));
    }

    #[test]
    fn revisions_in_headers_and_footnotes_counted() {
        // Deleted text in a header or footnote is just as recoverable as in
        // the body; checking document.xml alone missed it.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document><w:body/></w:document>"),
            (
                "word/header1.xml",
                "<w:hdr><w:del w:id=\"1\"><w:r><w:delText>old price</w:delText></w:r></w:del></w:hdr>",
            ),
            (
                "word/footnotes.xml",
                "<w:footnotes><w:ins w:id=\"2\"/><w:moveFrom w:id=\"3\"/></w:footnotes>",
            ),
            ("word/footer1.xml", "<w:ftr><w:rPr><w:vanish/></w:rPr></w:ftr>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "TRACKED_CHANGES")
            .unwrap();
        assert_eq!(x.count, 3);
        assert!(!x.en.contains("old price"));
        assert!(r.findings.iter().any(|x| x.code == "HIDDEN_TEXT"));
    }

    #[test]
    fn field_instructions_and_hidden_style_not_revisions() {
        // <w:instrText> is a field instruction, not a tracked insertion;
        // <w:vanish/> in styles.xml defines a style, not hidden text.
        let (n, p) = parts(&[
            (
                "word/document.xml",
                "<w:document><w:instrText> PAGE </w:instrText></w:document>",
            ),
            (
                "word/styles.xml",
                "<w:styles><w:style><w:rPr><w:vanish/></w:rPr></w:style></w:styles>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "TRACKED_CHANGES"));
        assert!(!r.findings.iter().any(|x| x.code == "HIDDEN_TEXT"));
    }

    #[test]
    fn external_local_path_not_echoed() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/_rels/workbook.xml.rels", "<Relationship Target=\"file:///C:/Users/secret/cost.xlsx\" TargetMode=\"External\"/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "EXTERNAL_LOCAL_PATH")
            .unwrap();
        assert!(!x.en.contains("secret") && !x.zh.contains("secret"));
    }

    #[test]
    fn notes_and_hidden_slide() {
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            ("ppt/notesSlides/notesSlide1.xml", "<p:notes/>"),
            (
                "ppt/slides/slide2.xml",
                "<p:sld show=\"0\" xmlns:p=\"x\"></p:sld>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(r.findings.iter().any(|x| x.code == "SPEAKER_NOTES"));
        assert!(r.findings.iter().any(|x| x.code == "HIDDEN_SLIDE"));
    }

    #[test]
    fn metadata_presence_only() {
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "docProps/core.xml",
                "<cp:coreProperties><dc:creator>Real Name</dc:creator></cp:coreProperties>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r.findings.iter().find(|x| x.code == "METADATA").unwrap();
        assert!(!x.en.contains("Real Name"));
    }

    #[test]
    fn data_connection_credential_not_echoed() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/connections.xml", "<connections><connection id=\"1\" name=\"q\"><dbPr connection=\"Server=db01;Database=payroll;Password=hunter2\"/></connection></connections>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "DATA_CONNECTION_CREDENTIAL")
            .unwrap();
        assert_eq!(x.sev, Sev::Critical);
        assert!(!x.en.contains("hunter2") && !x.en.contains("payroll"));
    }

    #[test]
    fn data_connection_plain_and_local() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/connections.xml", "<connections><connection id=\"1\"><webPr url=\"https://example.com/feed\"/></connection><connection id=\"2\"><textPr sourceFile=\"C:\\Users\\someone\\data.csv\"/></connection></connections>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(r.findings.iter().any(|x| x.code == "DATA_CONNECTION"));
        let local = r
            .findings
            .iter()
            .find(|x| x.code == "DATA_CONNECTION_LOCAL_PATH")
            .unwrap();
        assert!(!local.en.contains("someone"));
    }

    #[test]
    fn defined_name_pointing_at_hidden_sheet() {
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><sheets><sheet name=\"Quote\" sheetId=\"1\"/><sheet name=\"Cost Data\" sheetId=\"2\" state=\"veryHidden\"/></sheets><definedNames><definedName name=\"Margin\">'Cost Data'!$A$1</definedName><definedName name=\"Total\">Quote!$B$2</definedName></definedNames></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "DEFINED_NAME_HIDDEN_SHEET")
            .unwrap();
        assert_eq!(x.count, 1);
        assert!(!x.en.contains("Cost Data") && !x.en.contains("Margin"));
    }

    #[test]
    fn defined_name_suffix_is_not_a_match() {
        // Hidden "Data" must not match a reference to visible "MyData".
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><sheets><sheet name=\"MyData\" sheetId=\"1\"/><sheet name=\"Data\" sheetId=\"2\" state=\"hidden\"/></sheets><definedNames><definedName name=\"X\">MyData!$A$1</definedName></definedNames></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r
            .findings
            .iter()
            .any(|x| x.code == "DEFINED_NAME_HIDDEN_SHEET"));
    }

    #[test]
    fn hidden_defined_name_warns() {
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><sheets><sheet name=\"S\" sheetId=\"1\"/></sheets><definedNames><definedName name=\"Secret\" hidden=\"1\">S!$A$1</definedName></definedNames></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(r
            .findings
            .iter()
            .any(|x| x.code == "HIDDEN_DEFINED_NAME" && x.sev == Sev::Warn));
    }

    #[test]
    fn custom_properties_counted_never_echoed() {
        // Names can leak as much as values (an internal codename as a
        // property name), so neither may reach the report.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            ("docProps/custom.xml", "<Properties><property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"2\" name=\"ProjectCodename\"><vt:lpwstr>falcon</vt:lpwstr></property><property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"3\" name=\"Client\"><vt:lpwstr>acme</vt:lpwstr></property></Properties>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "CUSTOM_PROPERTIES")
            .unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::Warn);
        for canary in ["ProjectCodename", "falcon", "Client", "acme"] {
            assert!(!x.en.contains(canary) && !x.zh.contains(canary));
        }
    }

    #[test]
    fn empty_custom_properties_and_metadata_fields() {
        // An empty custom.xml shell is not a finding; subject/category/
        // description and a hyperlink base are metadata labels only, and a
        // self-closing or prefix-sharing element is not a value.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("docProps/custom.xml", "<Properties/>"),
            ("docProps/core.xml", "<cp:coreProperties><dc:creator/><dc:subject>internal subject</dc:subject><cp:category>  </cp:category></cp:coreProperties>"),
            ("docProps/app.xml", "<Properties><CompanyName>not-a-company</CompanyName><HyperlinkBase>file:///C:/Users/someone/</HyperlinkBase></Properties>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "CUSTOM_PROPERTIES"));
        let x = r.findings.iter().find(|x| x.code == "METADATA").unwrap();
        assert_eq!(x.count, 2);
        assert!(x.en.contains("subject") && x.en.contains("hyperlink-base"));
        assert!(!x.en.contains("author") && !x.en.contains("company"));
        assert!(!x.en.contains("internal subject") && !x.en.contains("someone"));
    }

    #[test]
    fn threaded_comments_found() {
        // Modern Excel threaded comments use a capital-C part name
        // (xl/threadedComments/...) that a lowercase match missed.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/threadedComments/threadedComment1.xml",
                "<ThreadedComments><threadedComment><text>internal margin note</text></threadedComment></ThreadedComments>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r.findings.iter().find(|x| x.code == "COMMENTS").unwrap();
        assert_eq!(x.count, 1);
        assert_eq!(x.sev, Sev::High);
        assert!(!x.en.contains("internal margin note"));
    }

    #[test]
    fn comment_authors_counted_never_echoed() {
        // Author-identity parts survive comment deletion; names and
        // account ids in them must never reach the report.
        for (main, author_part, author_xml) in [
            (
                "word/document.xml",
                "word/people.xml",
                "<w15:people><w15:person w15:author=\"Real Reviewer\"><w15:presenceInfo w15:userId=\"reviewer@example.com\"/></w15:person></w15:people>",
            ),
            (
                "xl/workbook.xml",
                "xl/persons/person.xml",
                "<personList><person displayName=\"Real Reviewer\" userId=\"reviewer@example.com\"/></personList>",
            ),
            (
                "ppt/presentation.xml",
                "ppt/commentAuthors.xml",
                "<p:cmAuthorLst><p:cmAuthor name=\"Real Reviewer\"/></p:cmAuthorLst>",
            ),
        ] {
            let (n, p) = parts(&[(main, "<root/>"), (author_part, author_xml)]);
            let r = analyze(&n, &p).unwrap();
            let x = r
                .findings
                .iter()
                .find(|x| x.code == "COMMENT_AUTHORS")
                .unwrap();
            assert_eq!(x.count, 1);
            assert_eq!(x.sev, Sev::Warn);
            for canary in ["Real Reviewer", "reviewer@example.com"] {
                assert!(!x.en.contains(canary) && !x.zh.contains(canary));
            }
            // No comment content parts here, so no COMMENTS finding.
            assert!(!r.findings.iter().any(|x| x.code == "COMMENTS"));
        }
    }

    #[test]
    fn activex_controls_critical() {
        // Control definition + binary state count once per control; a
        // package with only the .bin state part is still caught.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/activeX/activeX1.xml", "<ax:ocx/>"),
            ("xl/activeX/activeX1.bin", ""),
            ("xl/activeX/activeX2.xml", "<ax:ocx/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r.findings.iter().find(|x| x.code == "ACTIVE_X").unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::Critical);

        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            ("word/activeX/activeX1.bin", ""),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert_eq!(
            r.findings
                .iter()
                .find(|x| x.code == "ACTIVE_X")
                .unwrap()
                .count,
            1
        );
    }

    #[test]
    fn slicer_and_timeline_caches_warn_never_echoed() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/slicerCaches/slicerCache1.xml",
                "<slicerCache><data><tabular><items><i x=\"0\"/></items></tabular></data></slicerCache>",
            ),
            ("xl/timelineCaches/timelineCache1.xml", "<timelineCache/>"),
            // The slicer definition itself is visible UI, not a cache.
            ("xl/slicers/slicer1.xml", "<slicers/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "SLICER_CACHE")
            .unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::Warn);
    }

    #[test]
    fn document_variables_counted_never_echoed() {
        // Names can leak as much as values, so neither may reach the
        // report; the <w:docVars> container itself is not a variable.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/settings.xml",
                "<w:settings><w:docVars><w:docVar w:name=\"ProjectCodename\" w:val=\"falcon\"/><w:docVar w:name=\"Client\" w:val=\"acme\"/></w:docVars></w:settings>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "DOCUMENT_VARIABLES")
            .unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::Warn);
        for canary in ["ProjectCodename", "falcon", "Client", "acme"] {
            assert!(!x.en.contains(canary) && !x.zh.contains(canary));
        }
    }

    #[test]
    fn revision_log_and_glossary_high_never_echoed() {
        // Old values and editor names live in the log; stored AutoText is
        // invisible in the body. Neither may reach the report.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/revisions/revisionHeaders.xml", "<headers/>"),
            (
                "xl/revisions/revisionLog1.xml",
                "<log><rcc userName=\"Real Editor\"><oc>old-secret-value</oc></rcc></log>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "REVISION_LOG")
            .unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::High);
        for canary in ["Real Editor", "old-secret-value"] {
            assert!(!x.en.contains(canary) && !x.zh.contains(canary));
        }

        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/glossary/document.xml",
                "<w:document><w:docPart><w:t>old price clause</w:t></w:docPart></w:document>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r.findings.iter().find(|x| x.code == "GLOSSARY").unwrap();
        assert_eq!(x.sev, Sev::High);
        assert!(!x.en.contains("old price clause"));
    }

    #[test]
    fn printer_signature_and_tags_warn() {
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            ("ppt/printerSettings/printerSettings1.bin", ""),
            ("_xmlsignatures/sig1.xml", "<Signature/>"),
            (
                "ppt/tags/tag1.xml",
                "<p:tagLst><p:tag name=\"ProjectCodename\" val=\"falcon\"/></p:tagLst>",
            ),
            ("ppt/tags/tag2.xml", "<p:tagLst/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        for (code, count) in [
            ("PRINTER_SETTINGS", 1),
            ("DIGITAL_SIGNATURE", 1),
            ("CUSTOM_TAGS", 2),
        ] {
            let x = r.findings.iter().find(|x| x.code == code).unwrap();
            assert_eq!(x.count, count, "{code}");
            assert_eq!(x.sev, Sev::Warn, "{code}");
            for canary in ["ProjectCodename", "falcon"] {
                assert!(!x.en.contains(canary) && !x.zh.contains(canary));
            }
        }
        // Warn-only findings mean "review", not "do-not-send".
        assert_eq!(verdict(&r), "review");
    }

    #[test]
    fn mail_merge_source_high_password_critical_never_echoed() {
        // The data-source path and query travel in settings.xml; neither may
        // reach the report. A password in the connection string escalates.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/settings.xml",
                "<w:settings><w:mailMerge><w:mainDocumentType w:val=\"formLetters\"/><w:sourceFileName w:val=\"C:\\\\Users\\\\secret\\\\clients.xlsx\"/><w:query w:val=\"SELECT * FROM Clients\"/></w:mailMerge></w:settings>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "MAIL_MERGE_SOURCE")
            .unwrap();
        assert_eq!(x.sev, Sev::High);
        for canary in ["secret", "clients.xlsx", "SELECT"] {
            assert!(!x.en.contains(canary) && !x.zh.contains(canary));
        }

        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/settings.xml",
                "<w:settings><w:mailMerge><w:connectString w:val=\"DSN=hr;Password=hunter2\"/></w:mailMerge></w:settings>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "MAIL_MERGE_CREDENTIAL")
            .unwrap();
        assert_eq!(x.sev, Sev::Critical);
        assert!(!x.en.contains("hunter2") && !x.zh.contains("hunter2"));

        // A mailMerge element with no source attached is not a finding.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/settings.xml",
                "<w:settings><w:mailMerge><w:mainDocumentType w:val=\"formLetters\"/></w:mailMerge></w:settings>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code.starts_with("MAIL_MERGE")));
    }

    #[test]
    fn chart_cache_warn_values_never_echoed() {
        // Exact values sit in the cache behind rounded labels; the values
        // themselves must not reach the report. A chart part without a
        // cache is not a finding.
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            (
                "ppt/charts/chart1.xml",
                "<c:chartSpace><c:numCache><c:v>123456.789</c:v></c:numCache></c:chartSpace>",
            ),
            ("ppt/charts/chart2.xml", "<c:chartSpace/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r.findings.iter().find(|x| x.code == "CHART_CACHE").unwrap();
        assert_eq!(x.count, 1);
        assert_eq!(x.sev, Sev::Warn);
        assert!(!x.en.contains("123456") && !x.zh.contains("123456"));
    }

    #[test]
    fn embedded_fonts_custom_ui_and_file_sharing_warn() {
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><fileSharing userName=\"Real Person\"/></workbook>",
            ),
            ("word/fonts/font1.odttf", ""),
            ("ppt/fonts/font1.fntdata", ""),
            (
                "customUI/customUI.xml",
                "<customUI><ribbon><tab label=\"ProjectCodename\"/></ribbon></customUI>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        for (code, count) in [
            ("EMBEDDED_FONTS", 2),
            ("CUSTOM_UI", 1),
            ("FILE_SHARING_IDENTITY", 1),
        ] {
            let x = r.findings.iter().find(|x| x.code == code).unwrap();
            assert_eq!(x.count, count, "{code}");
            assert_eq!(x.sev, Sev::Warn, "{code}");
            for canary in ["Real Person", "ProjectCodename"] {
                assert!(!x.en.contains(canary) && !x.zh.contains(canary));
            }
        }
        // An anonymous <fileSharing/> shell is not a finding.
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><fileSharing readOnlyRecommended=\"1\"/></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "FILE_SHARING_IDENTITY"));
    }

    #[test]
    fn field_codes_classified_never_echoed() {
        // Field targets live in the instruction text, not .rels. A web
        // hyperlink and a PAGE field are not findings; https must not be
        // misread as a drive path.
        let (n, p) = parts(&[
            (
                "word/document.xml",
                "<w:document>\
                 <w:instrText> INCLUDETEXT \"C:\\\\Users\\\\secret\\\\appendix.docx\" </w:instrText>\
                 <w:instrText> DDEAUTO c:\\\\secret\\\\app.exe topic </w:instrText>\
                 <w:instrText> HYPERLINK \"https://example.com/page\" </w:instrText>\
                 <w:instrText> PAGE </w:instrText>\
                 <w:fldSimple w:instr=\" INCLUDEPICTURE &quot;https://example.com/secret.png&quot; \"/>\
                 </w:document>",
            ),
            (
                "word/header1.xml",
                "<w:hdr><w:instrText> HYPERLINK \"file:///C:/Users/secret/cost.xlsx\" </w:instrText></w:hdr>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        for (code, sev, count) in [
            ("FIELD_CODE_DDE", Sev::Critical, 1),
            ("FIELD_CODE_LOCAL_PATH", Sev::Critical, 2),
            ("FIELD_CODE_EXTERNAL", Sev::High, 1),
        ] {
            let x = r.findings.iter().find(|x| x.code == code).unwrap();
            assert_eq!(x.sev, sev, "{code}");
            assert_eq!(x.count, count, "{code}");
            for canary in ["secret", "appendix.docx", "example.com"] {
                assert!(!x.en.contains(canary) && !x.zh.contains(canary), "{code}");
            }
        }
    }

    #[test]
    fn web_extensions_warn_never_echoed() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("webextensions/taskpanes.xml", "<taskpanes/>"),
            (
                "webextensions/webextension1.xml",
                "<webExtension><store>secret-store</store><sourceLocation>https://secret.example.com/app</sourceLocation></webExtension>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "WEB_EXTENSION")
            .unwrap();
        assert_eq!(x.count, 1);
        assert_eq!(x.sev, Sev::Warn);
        assert!(!x.en.contains("secret") && !x.zh.contains("secret"));

        // A lone taskpanes container still counts once.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            ("webextensions/taskpanes.xml", "<taskpanes/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert_eq!(
            r.findings
                .iter()
                .find(|x| x.code == "WEB_EXTENSION")
                .unwrap()
                .count,
            1
        );
    }

    #[test]
    fn protection_hashes_warn_never_echoed() {
        // Protection is not encryption: the hash travels and can be
        // cracked or stripped. A password-free protection shell is not
        // a finding.
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><workbookProtection workbookPassword=\"SECRETHASH1\"/></workbook>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetProtection sheet=\"1\" password=\"SECRETHASH2\"/></worksheet>",
            ),
            (
                "xl/worksheets/sheet2.xml",
                "<worksheet><sheetProtection sheet=\"1\"/></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "PROTECTION_HASH")
            .unwrap();
        assert_eq!(x.count, 2);
        assert_eq!(x.sev, Sev::Warn);
        assert!(!x.en.contains("SECRETHASH") && !x.zh.contains("SECRETHASH"));

        for (main, settings_name, settings) in [
            (
                "word/document.xml",
                "word/settings.xml",
                "<w:settings><w:documentProtection w:edit=\"readOnly\" w:hash=\"SECRETHASH3\"/></w:settings>",
            ),
            (
                "ppt/presentation.xml",
                "ppt/presentation.xml",
                "<p:presentation><p:modifyVerifier hash=\"SECRETHASH4\"/></p:presentation>",
            ),
        ] {
            let (n, p) = if main == settings_name {
                parts(&[(main, settings)])
            } else {
                parts(&[(main, "<root/>"), (settings_name, settings)])
            };
            let r = analyze(&n, &p).unwrap();
            let x = r
                .findings
                .iter()
                .find(|x| x.code == "PROTECTION_HASH")
                .unwrap();
            assert_eq!(x.count, 1);
            assert!(!x.en.contains("SECRETHASH"));
        }
    }

    #[test]
    fn workbook_abs_path_classified_never_echoed() {
        // Excel records the save-from folder in <absPath url=...>, often
        // namespaced. Local folder = high, site path = warn, empty = none.
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><x15ac:absPath url=\"C:\\Users\\secret\\payroll\\\" xmlns:x15ac=\"x\"/></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "WORKBOOK_ABS_PATH")
            .unwrap();
        assert_eq!(x.sev, Sev::High);
        for canary in ["secret", "payroll"] {
            assert!(!x.en.contains(canary) && !x.zh.contains(canary));
        }

        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><absPath url=\"https://intranet.example.com/sites/secret/\"/></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "WORKBOOK_ABS_PATH")
            .unwrap();
        assert_eq!(x.sev, Sev::Warn);
        assert!(!x.en.contains("secret") && !x.zh.contains("secret"));

        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><absPath url=\"\"/></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "WORKBOOK_ABS_PATH"));
    }

    #[test]
    fn unused_shared_strings_high_never_echoed() {
        // Index 1 was deleted from every sheet but still sits in the string
        // table; the empty <si/> at index 2 is not a finding.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/sharedStrings.xml",
                "<sst count=\"1\" uniqueCount=\"3\"><si><t>visible</t></si><si><t>deleted-secret-price</t></si><si/></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>42</v></c></row></sheetData></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "UNUSED_SHARED_STRINGS")
            .unwrap();
        assert_eq!(x.count, 1);
        assert_eq!(x.sev, Sev::High);
        assert!(!x.en.contains("deleted-secret-price") && !x.zh.contains("deleted-secret-price"));

        // All strings referenced (incl. from a second sheet) = no finding;
        // a truncated worksheet must not invent unused strings either.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/sharedStrings.xml",
                "<sst><si><t>a</t></si><si><t>b</t></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row><c r=\"A1\" t=\"s\"><v>0</v></c></row></sheetData></worksheet>",
            ),
            (
                "xl/worksheets/sheet2.xml",
                "<worksheet><sheetData><row><c r=\"A1\" t=\"s\"><v>1</v></c></row></sheetData></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "UNUSED_SHARED_STRINGS"));

        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/sharedStrings.xml", "<sst><si><t>a</t></si></sst>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><sheetData>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "UNUSED_SHARED_STRINGS"));
    }

    #[test]
    fn orphaned_parts_high_never_echoed() {
        // slide2 was deleted from the deck but its part is still in the
        // package; slide1 and its notes slide are properly referenced
        // (relative and ../ targets both resolve).
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            (
                "ppt/_rels/presentation.xml.rels",
                "<Relationships><Relationship Id=\"rId1\" Target=\"slides/slide1.xml\"/></Relationships>",
            ),
            ("ppt/slides/slide1.xml", "<p:sld/>"),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                "<Relationships><Relationship Id=\"rId1\" Target=\"../notesSlides/notesSlide1.xml\"/></Relationships>",
            ),
            ("ppt/notesSlides/notesSlide1.xml", "<p:notes/>"),
            (
                "ppt/slides/slide2.xml",
                "<p:sld><a:t>deleted-secret-slide</a:t></p:sld>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "ORPHANED_PARTS")
            .unwrap();
        assert_eq!(x.count, 1);
        assert_eq!(x.sev, Sev::High);
        assert!(!x.en.contains("deleted-secret-slide") && !x.zh.contains("deleted-secret-slide"));

        // Package-absolute target resolves too; nothing orphaned = no finding.
        let (n, p) = parts(&[
            ("word/document.xml", "<w:document/>"),
            (
                "word/_rels/document.xml.rels",
                "<Relationships><Relationship Id=\"rId1\" Target=\"/word/header1.xml\"/></Relationships>",
            ),
            ("word/header1.xml", "<w:hdr/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "ORPHANED_PARTS"));

        // Minimal packages that omit worksheet relationships entirely are
        // not claimed as orphaned (category guard).
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/_rels/workbook.xml.rels",
                "<Relationships><Relationship Id=\"rId9\" Target=\"https://example.com/x\" TargetMode=\"External\"/></Relationships>",
            ),
            ("xl/worksheets/sheet1.xml", "<worksheet/>"),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "ORPHANED_PARTS"));
    }

    #[test]
    fn data_model_and_query_table_flagged() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/model/item.data", ""),
            (
                "xl/queryTables/queryTable1.xml",
                "<queryTable name=\"secret-query\"/>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let codes: Vec<&str> = r.findings.iter().map(|x| x.code).collect();
        assert!(codes.contains(&"DATA_MODEL"), "{codes:?}");
        assert!(codes.contains(&"QUERY_TABLE"), "{codes:?}");
        assert_eq!(verdict(&r), "do-not-send");
        for x in &r.findings {
            assert!(!x.en.contains("secret-query") && !x.zh.contains("secret-query"));
        }
    }

    #[test]
    fn cropped_image_warns_uncropped_does_not() {
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            (
                "ppt/slides/slide1.xml",
                "<p:blipFill><a:srcRect l=\"25000\" t=\"0\" r=\"0\" b=\"0\"/></p:blipFill>",
            ),
            (
                "ppt/slides/slide2.xml",
                "<p:blipFill><a:srcRect/></p:blipFill><a:srcRect l=\"0\"/>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "CROPPED_IMAGE")
            .expect("cropped finding");
        assert_eq!(x.count, 1);
        assert!(!x.en.contains("25000"));
    }

    #[test]
    fn alt_text_and_validation_prompts_warn_never_echoed() {
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><sheets><sheet name=\"Quote\" sheetId=\"1\"/></sheets></workbook>",
            ),
            (
                "xl/drawings/drawing1.xml",
                "<xdr:cNvPr id=\"2\" name=\"Pic\" descr=\"secret-alt-note\"/><xdr:cNvPr id=\"3\" descr=\"\"/>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><dataValidations count=\"2\">\
                 <dataValidation type=\"decimal\" promptTitle=\"note\" prompt=\"secret-dv-prompt\" sqref=\"A1\"/>\
                 <dataValidation type=\"list\" sqref=\"B1\"><formula1>\"a,b\"</formula1></dataValidation>\
                 </dataValidations></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let alt = r
            .findings
            .iter()
            .find(|x| x.code == "ALT_TEXT")
            .expect("alt text finding");
        assert_eq!(alt.count, 1);
        let dv = r
            .findings
            .iter()
            .find(|x| x.code == "DATA_VALIDATION_PROMPT")
            .expect("data validation finding");
        assert_eq!(dv.count, 1);
        for x in &r.findings {
            assert!(!x.en.contains("secret-") && !x.zh.contains("secret-"));
        }
    }

    #[test]
    fn titles_of_parts_exposes_hidden_sheet_names() {
        let app = "<Properties><HeadingPairs><vt:vector size=\"4\">\
                   <vt:variant><vt:lpstr>Worksheets</vt:lpstr></vt:variant>\
                   <vt:variant><vt:i4>2</vt:i4></vt:variant>\
                   <vt:variant><vt:lpstr>Named Ranges</vt:lpstr></vt:variant>\
                   <vt:variant><vt:i4>1</vt:i4></vt:variant></vt:vector></HeadingPairs>\
                   <TitlesOfParts><vt:vector size=\"3\">\
                   <vt:lpstr>Quote</vt:lpstr><vt:lpstr>secret-sheet</vt:lpstr>\
                   <vt:lpstr>Margin</vt:lpstr></vt:vector></TitlesOfParts></Properties>";
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><sheets><sheet name=\"Quote\" sheetId=\"1\"/>\
                 <sheet name=\"secret-sheet\" sheetId=\"2\" state=\"veryHidden\"/></sheets></workbook>",
            ),
            ("docProps/app.xml", app),
        ]);
        let r = analyze(&n, &p).unwrap();
        let x = r
            .findings
            .iter()
            .find(|x| x.code == "TITLES_OF_PARTS")
            .expect("titles of parts finding");
        assert_eq!(x.count, 1);
        assert!(!x.en.contains("secret-sheet") && !x.zh.contains("secret-sheet"));

        // All sheets visible: worksheet titles match, named ranges do
        // not count against it.
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><sheets><sheet name=\"Quote\" sheetId=\"1\"/>\
                 <sheet name=\"Data\" sheetId=\"2\"/></sheets></workbook>",
            ),
            ("docProps/app.xml", app),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "TITLES_OF_PARTS"));
    }

    #[test]
    fn hidden_shapes_tooltips_and_ext_cache_never_echoed() {
        // pptx: one hidden shape on a slide, one visible, plus a
        // hidden shape on the slide master (template furniture,
        // must not count) and a hyperlink screen tip.
        let (n, p) = parts(&[
            ("ppt/presentation.xml", "<p:presentation/>"),
            (
                "ppt/slides/slide1.xml",
                "<p:sld><p:cNvPr id=\"2\" name=\"secret-shape\" hidden=\"1\"/>\
                 <p:cNvPr id=\"3\" name=\"Title\"/>\
                 <a:hlinkClick r:id=\"rId2\" tooltip=\"secret-tip\"/></p:sld>",
            ),
            (
                "ppt/slideMasters/slideMaster1.xml",
                "<p:sldMaster><p:cNvPr id=\"2\" hidden=\"1\"/></p:sldMaster>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let hs = r
            .findings
            .iter()
            .find(|x| x.code == "HIDDEN_SHAPE")
            .expect("hidden shape finding");
        assert_eq!(hs.count, 1);
        assert_eq!(hs.sev, Sev::High);
        let tip = r
            .findings
            .iter()
            .find(|x| x.code == "HYPERLINK_TOOLTIP")
            .expect("tooltip finding");
        assert_eq!(tip.count, 1);
        for x in &r.findings {
            assert!(!x.en.contains("secret-") && !x.zh.contains("secret-"));
        }

        // xlsx: external-link cache with two valued cells and one
        // empty cell; Word-style w:tooltip also counts.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            (
                "xl/externalLinks/externalLink1.xml",
                "<externalLink><sheetData sheetId=\"0\">\
                 <row r=\"1\"><cell r=\"A1\"><v>secret-cached</v></cell>\
                 <cell r=\"B1\" t=\"str\"><v>secret-cached-2</v></cell>\
                 <cell r=\"C1\"/></row></sheetData></externalLink>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><hyperlinks><hyperlink ref=\"A1\" tooltip=\"secret-xl-tip\"/>\
                 <hyperlink ref=\"A2\" tooltip=\"\"/></hyperlinks></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let cache = r
            .findings
            .iter()
            .find(|x| x.code == "EXTERNAL_LINK_CACHE")
            .expect("external cache finding");
        assert_eq!(cache.count, 2);
        let tip = r
            .findings
            .iter()
            .find(|x| x.code == "HYPERLINK_TOOLTIP")
            .expect("tooltip finding");
        assert_eq!(tip.count, 1);
        for x in &r.findings {
            assert!(!x.en.contains("secret-") && !x.zh.contains("secret-"));
        }
    }

    #[test]
    fn visible_shapes_and_empty_tips_do_not_flag() {
        let (n, p) = parts(&[
            (
                "word/document.xml",
                "<w:document><wp:docPr id=\"1\" name=\"Pic\" hidden=\"0\"/>\
             <w:hyperlink w:tooltip=\"\"><w:r/></w:hyperlink></w:document>",
            ),
            (
                "xl/drawings/drawing1.xml",
                "<xdr:wsDr><xdr:cNvPr id=\"2\" name=\"Box\"/></xdr:wsDr>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert!(!r.findings.iter().any(|x| x.code == "HIDDEN_SHAPE"));
        assert!(!r.findings.iter().any(|x| x.code == "HYPERLINK_TOOLTIP"));
        assert!(!r.findings.iter().any(|x| x.code == "EXTERNAL_LINK_CACHE"));
    }

    fn tiff_with_tags(tags: &[u16]) -> Vec<u8> {
        // Little-endian TIFF, IFD0 at offset 8, one 12-byte entry per tag.
        let mut v = b"II\x2a\0\x08\0\0\0".to_vec();
        v.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        for tag in tags {
            v.extend_from_slice(&tag.to_le_bytes());
            v.extend_from_slice(&[0u8; 10]);
        }
        v.extend_from_slice(&[0u8; 4]);
        v
    }

    #[test]
    fn image_gps_and_metadata_found() {
        // JPEG whose EXIF IFD0 carries the GPS pointer (0x8825) plus an
        // Artist tag; the canary string sits where a value would live.
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend(tiff_with_tags(&[0x013B, 0x8825]));
        exif.extend_from_slice(b"secret-place");
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        jpeg.extend(exif);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);

        // PNG with an eXIf chunk (Make tag only, no GPS).
        let png_exif = tiff_with_tags(&[0x010F]);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&(png_exif.len() as u32).to_be_bytes());
        png.extend_from_slice(b"eXIf");
        png.extend(png_exif);
        png.extend_from_slice(&[0u8; 4]); // CRC, not checked

        // Clean JPEG: JFIF header only, no metadata segments.
        let clean = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0,
            0, 0xFF, 0xD9,
        ];

        let (n, p) = parts(&[("ppt/presentation.xml", "<p:presentation/>")]);
        let media: BTreeMap<String, Vec<u8>> = [
            ("ppt/media/image1.jpg".to_string(), jpeg),
            ("ppt/media/image2.png".to_string(), png),
            ("ppt/media/image3.jpg".to_string(), clean),
        ]
        .into_iter()
        .collect();
        let r = analyze_with_media(&n, &p, &media).unwrap();
        let gps = r
            .findings
            .iter()
            .find(|x| x.code == "IMAGE_GPS")
            .expect("gps finding");
        assert_eq!((gps.sev, gps.count), (Sev::High, 1));
        let meta = r
            .findings
            .iter()
            .find(|x| x.code == "IMAGE_METADATA")
            .expect("metadata finding");
        assert_eq!((meta.sev, meta.count), (Sev::Warn, 1));
        for x in &r.findings {
            assert!(!x.en.contains("secret-place") && !x.zh.contains("secret-place"));
        }
    }

    #[test]
    fn bare_tiff_and_xmp_jpeg() {
        // A TIFF with only structural tags is not flagged for being TIFF.
        assert_eq!(
            image_metadata(&tiff_with_tags(&[0x0100, 0x0101])),
            (false, false)
        );
        assert_eq!(image_metadata(&tiff_with_tags(&[0x013B])), (true, false));
        // JPEG XMP packet counts as metadata, without GPS.
        let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta/>";
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((xmp.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(xmp);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(image_metadata(&jpeg), (true, false));
        // Garbage / truncated inputs never panic and never flag.
        assert_eq!(image_metadata(&[]), (false, false));
        assert_eq!(image_metadata(&[0xFF, 0xD8, 0xFF]), (false, false));
        assert_eq!(image_metadata(b"II\x2a\0\xff\xff\xff\xff"), (false, false));
    }

    fn png_with_text(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(payload);
        png.extend_from_slice(&[0u8; 4]); // CRC, not checked
        png
    }

    fn gif_with_extension(label: u8, blocks: &[&[u8]]) -> Vec<u8> {
        // Header + logical screen descriptor (no global color table),
        // one extension, trailer.
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[1, 0, 1, 0, 0, 0, 0]);
        gif.extend_from_slice(&[0x21, label]);
        for block in blocks {
            gif.push(block.len() as u8);
            gif.extend_from_slice(block);
        }
        gif.extend_from_slice(&[0, 0x3B]);
        gif
    }

    #[test]
    fn image_comments_and_text_chunks_found() {
        // JPEG COM segment and GIF comment extension, canaries inside:
        // both count as metadata and neither value reaches the report.
        let comment = b"secret-comment";
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xFE];
        jpeg.extend_from_slice(&((comment.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(comment);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        let gif = gif_with_extension(0xFE, &[b"secret-gif-note"]);
        let (n, p) = parts(&[("ppt/presentation.xml", "<p:presentation/>")]);
        let media: BTreeMap<String, Vec<u8>> = [
            ("ppt/media/image1.jpg".to_string(), jpeg),
            ("ppt/media/image2.gif".to_string(), gif),
        ]
        .into_iter()
        .collect();
        let r = analyze_with_media(&n, &p, &media).unwrap();
        let meta = r
            .findings
            .iter()
            .find(|x| x.code == "IMAGE_METADATA")
            .expect("metadata finding");
        assert_eq!((meta.sev, meta.count), (Sev::Warn, 2));
        for x in &r.findings {
            assert!(!x.en.contains("secret") && !x.zh.contains("secret"));
        }
        // PNG Author text chunk counts; the keyword alone is enough.
        assert_eq!(
            image_metadata(&png_with_text(b"tEXt", b"Author\0someone")),
            (true, false)
        );
    }

    #[test]
    fn benign_image_text_stays_quiet() {
        // A lone PNG Software chunk (editor name on chart/screenshot
        // exports), an empty Author chunk and a whitespace JPEG comment
        // are not findings.
        assert_eq!(
            image_metadata(&png_with_text(b"tEXt", b"Software\0SomeEditor 1.0")),
            (false, false)
        );
        assert_eq!(
            image_metadata(&png_with_text(b"tEXt", b"Author\0")),
            (false, false)
        );
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xFE, 0x00, 0x04, b' ', b'\n'];
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(image_metadata(&jpeg), (false, false));
        // The NETSCAPE2.0 looping extension on animated GIFs is not
        // metadata; an XMP application extension is.
        assert_eq!(
            image_metadata(&gif_with_extension(0xFF, &[b"NETSCAPE2.0", &[1, 0, 0]])),
            (false, false)
        );
        assert_eq!(
            image_metadata(&gif_with_extension(
                0xFF,
                &[b"XMP DataXMP", b"<x:xmpmeta/>"]
            )),
            (true, false)
        );
        // Truncated GIF structures never panic and never flag.
        assert_eq!(image_metadata(b"GIF89a"), (false, false));
        assert_eq!(
            image_metadata(b"GIF89a\x01\0\x01\0\0\0\0\x21\xfe\x05ab"),
            (false, false)
        );
    }

    #[test]
    fn svg_metadata_external_and_script_found_never_echoed() {
        // An Inkscape-flavoured SVG: metadata, title, generator comment
        // and the original file name never render; the image href and
        // CSS import point outside the package; script + onload run in
        // a browser. Canaries must not reach the report.
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:sodipodi=\"http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd\" \
             sodipodi:docname=\"secret-original.svg\" onload=\"secretHandler()\">\
             <!-- Generator: secret-editor 1.0 -->\
             <metadata><rdf>secret-author</rdf></metadata>\
             <title>secret-title</title>\
             <style>@import \"secret-theme.css\";</style>\
             <image href=\"file:///C:/Users/secret-name/pic.png\"/>\
             <script>secretScript()</script>\
             <rect width=\"10\" height=\"10\"/></svg>";
        let (n, p) = parts(&[("ppt/presentation.xml", "<p:presentation/>")]);
        let media: BTreeMap<String, Vec<u8>> =
            [("ppt/media/image1.svg".to_string(), svg.as_bytes().to_vec())]
                .into_iter()
                .collect();
        let r = analyze_with_media(&n, &p, &media).unwrap();
        let get = |code: &str| {
            r.findings
                .iter()
                .find(|x| x.code == code)
                .unwrap_or_else(|| panic!("missing {code}"))
        };
        // metadata + title + comment + docname.
        assert_eq!(
            (get("SVG_METADATA").sev, get("SVG_METADATA").count),
            (Sev::Warn, 4)
        );
        // file: href + @import string.
        assert_eq!(
            (get("SVG_EXTERNAL").sev, get("SVG_EXTERNAL").count),
            (Sev::High, 2)
        );
        // <script> + onload.
        assert_eq!(
            (get("SVG_SCRIPT").sev, get("SVG_SCRIPT").count),
            (Sev::High, 2)
        );
        for x in &r.findings {
            assert!(!x.en.contains("secret") && !x.zh.contains("secret"));
        }
    }

    #[test]
    fn benign_svg_stays_quiet() {
        // Internal fragment refs, data: URIs, empty title/desc and a
        // whitespace-only comment are self-contained / empty: no finding.
        // A longer element name (<titlex>) is not a <title>.
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\">\
             <!--   --><title></title><desc> </desc><titlex>note</titlex>\
             <defs><linearGradient id=\"g\"/></defs>\
             <rect fill=\"url(#g)\"/>\
             <use href=\"#shape\"/>\
             <image href=\"data:image/png;base64,iVBORw0KGgo=\"/></svg>";
        assert_eq!(svg_issues(svg), (0, 0, 0));
    }

    #[test]
    fn external_formulas_found_never_echoed() {
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<workbook><definedNames>\
                 <definedName name=\"Feed\">_xlfn.WEBSERVICE(\"https://secret-host.example/feed\")</definedName>\
                 </definedNames></workbook>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row>\
                 <c r=\"A1\"><f>cmd|' /C secret-command'!A0</f></c>\
                 <c r=\"A2\"><f>RTD(\"secret.prog\",,\"topic\")</f></c>\
                 <c r=\"A3\"><f>HYPERLINK(\"file:///C:/Users/secret-name/report.xlsx\",\"open\")</f></c>\
                 </row></sheetData></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let get = |code: &str| {
            r.findings
                .iter()
                .find(|x| x.code == code)
                .unwrap_or_else(|| panic!("missing {code}"))
        };
        assert_eq!(
            (get("FORMULA_DDE").sev, get("FORMULA_DDE").count),
            (Sev::Critical, 1)
        );
        assert_eq!(
            (
                get("FORMULA_LOCAL_PATH").sev,
                get("FORMULA_LOCAL_PATH").count
            ),
            (Sev::Critical, 1)
        );
        // WEBSERVICE defined name + RTD cell.
        assert_eq!(
            (get("FORMULA_EXTERNAL").sev, get("FORMULA_EXTERNAL").count),
            (Sev::High, 2)
        );
        for x in &r.findings {
            assert!(!x.en.contains("secret") && !x.zh.contains("secret"));
        }
    }

    #[test]
    fn benign_formulas_stay_quiet() {
        // Plain arithmetic, a web hyperlink, an internal hyperlink, and
        // string literals that merely mention the patterns are not
        // findings; neither is a user-defined MYWEBSERVICE function.
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row>\
                 <c r=\"A1\"><f>SUM(B1:B9)</f></c>\
                 <c r=\"A2\"><f>HYPERLINK(\"https://example.com\",\"site\")</f></c>\
                 <c r=\"A3\"><f>HYPERLINK(\"#Sheet2!A1\",\"jump\")</f></c>\
                 <c r=\"A4\"><f>\"call WEBSERVICE( or a|'b later\"</f></c>\
                 <c r=\"A5\"><f>MYWEBSERVICE(A1)</f></c>\
                 </row></sheetData></worksheet>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        for code in ["FORMULA_DDE", "FORMULA_LOCAL_PATH", "FORMULA_EXTERNAL"] {
            assert!(!r.findings.iter().any(|x| x.code == code), "{code}");
        }
    }

    #[test]
    fn unsupported_rejected() {
        let (n, p) = parts(&[("hello.txt", "hi")]);
        assert!(analyze(&n, &p).is_err());
    }

    fn locale_from(pairs: &[(&str, &str)]) -> bool {
        locale_zh_from(|name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        })
    }

    #[test]
    fn locale_precedence_and_zh_detection() {
        assert!(locale_from(&[("LANG", "zh_CN.UTF-8")]));
        assert!(locale_from(&[("LANG", "zh-Hans")]));
        assert!(locale_from(&[("LANG", "ZH_TW.UTF-8")]));
        assert!(locale_from(&[
            ("LC_MESSAGES", "zh_TW.UTF-8"),
            ("LANG", "en_US.UTF-8")
        ]));
        // LC_ALL beats LANG, in both directions.
        assert!(!locale_from(&[
            ("LC_ALL", "en_US.UTF-8"),
            ("LANG", "zh_CN.UTF-8")
        ]));
        assert!(locale_from(&[
            ("LC_ALL", "zh_CN.UTF-8"),
            ("LANG", "en_US.UTF-8")
        ]));
        // Empty values fall through; unset/C/POSIX mean English.
        assert!(locale_from(&[("LC_ALL", ""), ("LANG", "zh_CN.UTF-8")]));
        assert!(!locale_from(&[]));
        assert!(!locale_from(&[("LANG", "C.UTF-8")]));
        assert!(!locale_from(&[("LANG", "ja_JP.UTF-8")]));
    }

    #[test]
    fn explicit_lang_anywhere() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Before the command, after the file, and in --lang= form.
        let (lang, rest) = extract_lang(&v(&["--lang", "zh", "--help"])).unwrap();
        assert_eq!(lang, Some(true));
        assert_eq!(rest, v(&["--help"]));
        let (lang, rest) =
            extract_lang(&v(&["check", "a.xlsx", "--json", "--lang", "en"])).unwrap();
        assert_eq!(lang, Some(false));
        assert_eq!(rest, v(&["check", "a.xlsx", "--json"]));
        let (lang, _) = extract_lang(&v(&["check", "a.xlsx", "--lang=zh-CN"])).unwrap();
        assert_eq!(lang, Some(true));
        let (lang, rest) = extract_lang(&v(&["check", "a.xlsx"])).unwrap();
        assert_eq!(lang, None);
        assert_eq!(rest, v(&["check", "a.xlsx"]));
        assert!(extract_lang(&v(&["--lang"])).is_err());
        assert!(extract_lang(&v(&["--lang", "fr", "--help"])).is_err());
    }

    #[test]
    fn help_is_bilingual() {
        let zh = help(true);
        for needle in ["用法", "检查项", "退出码", "敏感值绝不回显", "严重", "警告"]
        {
            assert!(zh.contains(needle), "zh help missing {needle}");
        }
        let en = help(false);
        for needle in ["USAGE", "Checks", "Exit codes", "never echoed"] {
            assert!(en.contains(needle), "en help missing {needle}");
        }
        assert!(!en.contains("用法"));
    }

    #[test]
    fn human_report_bilingual_and_json_keys_stable() {
        let (n, p) = parts(&[
            (
                "xl/workbook.xml",
                "<sheet name=\"canary-sheet-name\" state=\"veryHidden\"/>",
            ),
            (
                "docProps/core.xml",
                "<cp:coreProperties><dc:creator>Canary Author</dc:creator></cp:coreProperties>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        let zh = human_report("报价单.xlsx", &r, true);
        for needle in [
            "体检报告",
            "[严重]",
            "[警告]",
            "修复建议",
            "结论",
            "不要发送",
        ] {
            assert!(zh.contains(needle), "zh report missing {needle}:\n{zh}");
        }
        // Metadata labels are translated too, values never echoed.
        assert!(zh.contains("作者"));
        let en = human_report("quote.xlsx", &r, false);
        for needle in ["[critical]", "[warn]", "fix:", "verdict: do-not-send"] {
            assert!(en.contains(needle), "en report missing {needle}:\n{en}");
        }
        assert!(!en.contains("修复建议"));
        // Canary sensitive values appear in neither language, nor JSON.
        let json = json_report("quote.xlsx", &r);
        for canary in ["canary-sheet-name", "Canary Author"] {
            assert!(!zh.contains(canary) && !en.contains(canary) && !json.contains(canary));
        }
        // JSON field names stay English in both languages.
        for key in [
            "\"tool\"",
            "\"version\"",
            "\"file\"",
            "\"kind\"",
            "\"parts\"",
            "\"verdict\": \"do-not-send\"",
            "\"findings\"",
            "\"severity\": \"critical\"",
            "\"code\"",
            "\"count\"",
            "\"location\"",
            "\"message\"",
            "\"message_zh\"",
            "\"fix\"",
            "\"fix_zh\"",
        ] {
            assert!(json.contains(key), "json missing {key}:\n{json}");
        }
        // Every finding carries a Chinese message and fix suggestion.
        for x in &r.findings {
            assert!(
                x.zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{} zh message has no Chinese: {}",
                x.code,
                x.zh
            );
            assert!(
                x.fix_zh
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{} fix_zh has no Chinese: {}",
                x.code,
                x.fix_zh
            );
        }
    }

    #[test]
    fn clean_report_says_pass_in_both_languages() {
        let (n, p) = parts(&[(
            "xl/workbook.xml",
            "<workbook><sheets><sheet name=\"S\"/></sheets></workbook>",
        )]);
        let r = analyze(&n, &p).unwrap();
        assert!(human_report("a.xlsx", &r, true).contains("通过"));
        assert!(human_report("a.xlsx", &r, false).contains("verdict: clean"));
    }

    #[test]
    fn errors_are_bilingual() {
        for msg in [
            "file too small to be an OOXML (zip) package",
            "not a zip/OOXML package (no end-of-central-directory)",
            "corrupt zip",
            "corrupt zip (central directory out of bounds)",
            "corrupt zip (bad central directory entry)",
            "corrupt zip (name out of bounds)",
            "corrupt zip (part out of bounds)",
            "unsupported: not a docx/xlsx/pptx OOXML package (PDF and legacy .doc/.xls/.ppt are not checked)",
            "too many parts (12345), refusing",
            "corrupt zip (bad local header for xl/workbook.xml)",
            "cannot inflate xl/workbook.xml: invalid distance",
            "unsupported compression method 9 in xl/workbook.xml",
        ] {
            let zh = error_text(msg, true);
            assert!(
                zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "zh error has no Chinese for {msg:?}: {zh}"
            );
            assert_eq!(error_text(msg, false), msg);
        }
        assert!(error_text("too many parts (12345), refusing", true).contains("12345"));
    }

    #[test]
    fn macro_and_pivot_critical() {
        let (n, p) = parts(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/vbaProject.bin", ""),
            (
                "xl/pivotCache/pivotCacheRecords1.xml",
                "<pivotCacheRecords/>",
            ),
        ]);
        let r = analyze(&n, &p).unwrap();
        assert_eq!(
            r.findings.iter().filter(|x| x.sev == Sev::Critical).count(),
            2
        );
    }

    // ---------- MCP stdio ----------

    #[test]
    fn mcp_initialize_negotiates_protocol_version() {
        let known = handle_rpc(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
            true,
        )
        .unwrap();
        assert!(
            known.contains(r#""protocolVersion":"2024-11-05""#),
            "{known}"
        );
        assert!(known.contains(r#""name":"sendvet""#));
        // Unknown/future version: answer with the newest we support.
        let unknown = handle_rpc(
            r#"{"jsonrpc":"2.0","id":"abc","method":"initialize","params":{"protocolVersion":"2999-01-01"}}"#,
            false,
        )
        .unwrap();
        assert!(
            unknown.contains(&format!(r#""protocolVersion":"{}""#, MCP_VERSIONS[0])),
            "{unknown}"
        );
        assert!(unknown.contains(r#""id":"abc""#), "string id preserved");
    }

    #[test]
    fn mcp_ping_tools_list_and_notifications() {
        let ping = handle_rpc(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#, true).unwrap();
        assert!(ping.contains(r#""result":{}"#), "{ping}");
        for zh in [true, false] {
            let list = handle_rpc(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#, zh).unwrap();
            assert!(list.contains(r#""name":"check_office_file""#), "{list}");
            assert!(list.contains(r#""required":["path"]"#), "{list}");
            assert!(list.contains("发送 Office 文件"), "zh description: {list}");
            assert!(
                list.contains("Read-only pre-send"),
                "en description: {list}"
            );
            // The list must be valid JSON end to end.
            json::parse(&list).unwrap();
        }
        // Chinese first by default, English first with --lang en.
        let zh_list = tools_list(true);
        assert!(zh_list.find("发送 Office").unwrap() < zh_list.find("Read-only").unwrap());
        let en_list = tools_list(false);
        assert!(en_list.find("Read-only").unwrap() < en_list.find("发送 Office").unwrap());
        assert!(handle_rpc(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            true
        )
        .is_none());
        let unknown = handle_rpc(r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#, true).unwrap();
        assert!(unknown.contains("-32601"), "{unknown}");
        let garbage = handle_rpc("{oops", true).unwrap();
        assert!(garbage.contains("-32700"), "{garbage}");
    }

    #[test]
    fn mcp_tool_call_errors_are_is_error_not_crashes() {
        for (req, zh) in [
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_office_file","arguments":{}}}"#,
                true,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_office_file","arguments":{"path":42}}}"#,
                true,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"other_tool","arguments":{"path":"x.xlsx"}}}"#,
                false,
            ),
            (r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#, true),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_office_file","arguments":{"path":"/nonexistent/nope.xlsx"}}}"#,
                true,
            ),
        ] {
            let out = handle_rpc(req, zh).unwrap();
            assert!(out.contains(r#""isError":true"#), "{req} -> {out}");
            json::parse(&out).unwrap();
        }
        let missing = handle_rpc(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_office_file","arguments":{"path":"/nonexistent/nope.xlsx"}}}"#,
            true,
        )
        .unwrap();
        assert!(missing.contains("文件不存在"), "{missing}");
    }

    /// Minimal stored (method 0) zip: enough for parse_central/read_part.
    fn stored_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, body) in entries {
            let offset = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&[0u8; 26]); // header fields patched below
            let n = out.len();
            out[n - 12..n - 8].copy_from_slice(&(body.len() as u32).to_le_bytes());
            out[n - 8..n - 4].copy_from_slice(&(body.len() as u32).to_le_bytes());
            out[n - 4..n - 2].copy_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(body.as_bytes());

            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&[0u8; 42]);
            let c = central.len();
            central[c - 26..c - 22].copy_from_slice(&(body.len() as u32).to_le_bytes());
            central[c - 22..c - 18].copy_from_slice(&(body.len() as u32).to_le_bytes());
            central[c - 18..c - 16].copy_from_slice(&(name.len() as u16).to_le_bytes());
            central[c - 4..c].copy_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0u8; 18]);
        let e = out.len();
        out[e - 14..e - 12].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        out[e - 12..e - 10].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        out[e - 10..e - 6].copy_from_slice(&cd_size.to_le_bytes());
        out[e - 6..e - 2].copy_from_slice(&cd_off.to_le_bytes());
        out
    }

    #[test]
    fn mcp_tool_call_report_matches_cli_json_and_never_echoes_canary() {
        let canary = "CANARY-SECRET-9f27";
        let zip = stored_zip(&[
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"S\" state=\"veryHidden\"/></sheets></workbook>"),
            (
                "xl/connections.xml",
                &format!("<connections><connection id=\"1\"><dbPr connection=\"Server=db;Password={canary}\"/></connection></connections>"),
            ),
            (
                "docProps/core.xml",
                &format!("<cp:coreProperties><dc:creator>{canary}</dc:creator></cp:coreProperties>"),
            ),
        ]);
        let path =
            std::env::temp_dir().join(format!("sendvet-mcp-test-{}.xlsx", std::process::id()));
        std::fs::write(&path, &zip).unwrap();
        let path_str = path.to_string_lossy().into_owned();

        let req = format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"check_office_file","arguments":{{"path":"{}"}}}}}}"#,
            json::escape(&path_str)
        );
        let out = handle_rpc(&req, true).unwrap();
        let _ = std::fs::remove_file(&path);

        assert!(!out.contains(canary), "canary echoed over MCP: {out}");
        assert!(
            !out.contains('\n'),
            "response must be one NDJSON line: {out}"
        );
        assert!(out.contains(r#""isError":false"#), "{out}");
        // structuredContent carries the same report as `check --json`.
        let v = json::parse(&out).unwrap();
        let structured = v
            .get("result")
            .and_then(|r| r.get("structuredContent"))
            .unwrap();
        assert_eq!(
            structured.get("verdict").and_then(|x| x.as_str()),
            Some("do-not-send")
        );
        let Some(json::Value::Arr(findings)) = structured.get("findings") else {
            panic!("findings not an array")
        };
        let codes: Vec<&str> = findings
            .iter()
            .filter_map(|f| f.get("code").and_then(|c| c.as_str()))
            .collect();
        assert!(codes.contains(&"VERY_HIDDEN_SHEET"), "{codes:?}");
        assert!(codes.contains(&"DATA_CONNECTION_CREDENTIAL"), "{codes:?}");
        assert!(codes.contains(&"METADATA"), "{codes:?}");
        // text content is the same JSON report, parseable on its own.
        let Some(json::Value::Arr(content)) = v.get("result").and_then(|r| r.get("content")) else {
            panic!("content not an array")
        };
        let text = content
            .first()
            .and_then(|c| c.get("text"))
            .and_then(|t| t.as_str())
            .unwrap();
        assert_eq!(
            json::parse(text)
                .unwrap()
                .get("verdict")
                .and_then(|x| x.as_str()),
            Some("do-not-send")
        );
    }
}
