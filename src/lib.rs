#![forbid(unsafe_code)]
//! SigmaOS-dpkg-scan: build `Packages`/`Sources` index files from `.deb`
//! and `.dsc` files, Debian `dpkg-scanpackages`/`dpkg-scanbinaries`
//! inspired. Pure-Rust ar + tar + deb822 implementation; no external
//! tools required.

use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

// ---------- ar archive ----------

#[derive(Debug)]
pub struct ArMember {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum ScanError {
    NotArArchive,
    TruncatedAr,
    TarError(String),
    NoControlMember,
    NoControlFile,
    Io(std::io::Error),
    UnsupportedCompression(String),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotArArchive => write!(f, "not an ar archive"),
            Self::TruncatedAr => write!(f, "truncated ar archive"),
            Self::TarError(e) => write!(f, "tar error: {e}"),
            Self::NoControlMember => write!(f, "no control.tar member"),
            Self::NoControlFile => write!(f, "control archive has no ./control"),
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::UnsupportedCompression(c) => write!(f, "unsupported compression: {c}"),
        }
    }
}
impl std::error::Error for ScanError {}
impl From<std::io::Error> for ScanError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

fn ar_name(raw: &[u8]) -> String {
    // BSD-style long names "#1/<len>" carry the name in the data area;
    // handle the common case: trim trailing '/' and spaces.
    let s = String::from_utf8_lossy(raw)
        .trim_end_matches('/')
        .trim()
        .to_string();
    s
}

/// Parse a System V / GNU ar archive into members.
pub fn parse_ar(bytes: &[u8]) -> Result<Vec<ArMember>, ScanError> {
    if bytes.len() < 8 || &bytes[..8] != b"!<arch>\n" {
        return Err(ScanError::NotArArchive);
    }
    let mut out = Vec::new();
    let mut off = 8usize;
    while off + 60 <= bytes.len() {
        let hdr = &bytes[off..off + 60];
        if hdr.iter().all(|b| *b == b' ') || hdr.iter().all(|b| *b == 0) {
            break;
        }
        let name = ar_name(&hdr[0..16]);
        let size: usize = String::from_utf8_lossy(&hdr[48..58])
            .trim()
            .parse()
            .map_err(|_| ScanError::TruncatedAr)?;
        let data_start = off + 60;
        let data_end = data_start + size;
        if data_end > bytes.len() {
            return Err(ScanError::TruncatedAr);
        }
        out.push(ArMember {
            name,
            data: bytes[data_start..data_end].to_vec(),
        });
        // Members are 2-byte aligned.
        off = data_end + (size & 1);
    }
    Ok(out)
}

// ---------- tar reader ----------

#[derive(Debug)]
pub struct TarEntry {
    pub name: String,
    pub data: Vec<u8>,
}

fn octal(raw: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in raw {
        if b == 0 || b == b' ' {
            break;
        }
        if b.is_ascii_digit() {
            v = v.saturating_mul(8).saturating_add((b - b'0') as u64);
        } else {
            break;
        }
    }
    v
}

/// Extract regular-file entries from a ustar archive, honoring GNU
/// `L` long-name records.
pub fn parse_tar(bytes: &[u8]) -> Result<Vec<TarEntry>, ScanError> {
    let mut out = Vec::new();
    let mut off = 0usize;
    let mut pending_name: Option<String> = None;
    while off + 512 <= bytes.len() {
        let hdr = &bytes[off..off + 512];
        if hdr.iter().all(|b| *b == 0) {
            break; // end-of-archive zero blocks
        }
        let size = octal(&hdr[124..136]) as usize;
        let typeflag = hdr[156];
        let name_raw = &hdr[0..100];
        let prefix_raw = &hdr[345..500];
        let mut name = String::from_utf8_lossy(name_raw)
            .trim_end_matches('\0')
            .to_string();
        let prefix = String::from_utf8_lossy(prefix_raw)
            .trim_end_matches('\0')
            .to_string();
        if !prefix.is_empty() {
            name = format!("{prefix}/{name}");
        }
        let data_start = off + 512;
        let data_end = data_start + size;
        if data_end > bytes.len() {
            return Err(ScanError::TarError("truncated member".into()));
        }
        let data = &bytes[data_start..data_end];
        match typeflag {
            b'0' | 0 => {
                let final_name = pending_name.take().unwrap_or(name);
                out.push(TarEntry {
                    name: final_name,
                    data: data.to_vec(),
                });
            }
            b'L' => {
                pending_name = Some(
                    String::from_utf8_lossy(data)
                        .trim_end_matches('\0')
                        .to_string(),
                );
            }
            _ => {} // directories, links, pax headers: skip payload
        }
        off = data_end;
        off += (512 - (off % 512)) % 512;
    }
    Ok(out)
}

// ---------- decompression ----------

/// Decompress a `control.tar.*` member payload. Supports gz, zst, xz,
/// and raw tar; bz2 reports an honest unsupported error (legacy rare).
pub fn decompress_member(name: &str, data: &[u8]) -> Result<Vec<u8>, ScanError> {
    let ext = name.rsplit('.').next().unwrap_or("");
    match ext {
        "gz" | "tgz" => {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(data)
                .read_to_end(&mut out)
                .map_err(|e| ScanError::TarError(format!("gzip: {e}")))?;
            Ok(out)
        }
        "zst" => {
            zstd::stream::decode_all(data).map_err(|e| ScanError::TarError(format!("zstd: {e}")))
        }
        "xz" => {
            let mut out = Vec::new();
            xz2::read::XzDecoder::new(data)
                .read_to_end(&mut out)
                .map_err(|e| ScanError::TarError(format!("xz: {e}")))?;
            Ok(out)
        }
        "bz2" => Err(ScanError::UnsupportedCompression("bz2".into())),
        "tar" => Ok(data.to_vec()),
        _ => {
            // Sniff magic bytes for gz/zst/xz when extension is absent.
            if data.len() > 2 && data[0] == 0x1f && data[1] == 0x8b {
                let mut out = Vec::new();
                flate2::read::GzDecoder::new(data)
                    .read_to_end(&mut out)
                    .map_err(|e| ScanError::TarError(format!("gzip: {e}")))?;
                Ok(out)
            } else if data.len() > 4 && data[..4] == [0x28, 0xb5, 0x2f, 0xfd] {
                zstd::stream::decode_all(data)
                    .map_err(|e| ScanError::TarError(format!("zstd: {e}")))
            } else if data.len() > 6 && &data[..6] == b"\xfd7zXZ\x00" {
                let mut out = Vec::new();
                xz2::read::XzDecoder::new(data)
                    .read_to_end(&mut out)
                    .map_err(|e| ScanError::TarError(format!("xz: {e}")))?;
                Ok(out)
            } else {
                Ok(data.to_vec())
            }
        }
    }
}

// ---------- deb822 ----------

/// Ordered map preserving field order and duplicates.
pub type Deb822 = Vec<(String, String)>;

/// Parse a deb822 control file: `Field: value` paragraphs, continuation
/// lines begin with whitespace. Returns (fields, raw-paragraphs) pairs
/// flattened — callers needing paragraph boundaries use
/// [`parse_deb822_paragraphs`].
pub fn parse_deb822(text: &str) -> Deb822 {
    let mut out = Deb822::new();
    // index of the field a continuation line extends — must be the most
    // recently added entry, not a key lookup (duplicate keys exist)
    let mut last_idx: Option<usize> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            last_idx = None;
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(i) = last_idx {
                // deb822 continuation: newline + single space + text.
                out[i].1.push_str("\n ");
                out[i].1.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            out.push((key, val));
            last_idx = Some(out.len() - 1);
        }
    }
    out
}

/// Split into paragraphs first, then parse each — preserves stanza
/// boundaries for multi-paragraph control files.
pub fn parse_deb822_paragraphs(text: &str) -> Vec<Deb822> {
    let mut paras = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !cur.trim().is_empty() {
                paras.push(parse_deb822(&cur));
                cur.clear();
            }
        } else {
            cur.push_str(line);
            cur.push('\n');
        }
    }
    if !cur.trim().is_empty() {
        paras.push(parse_deb822(&cur));
    }
    paras
}

/// Case-insensitive field lookup on a parsed deb822 stanza.
pub fn get_field<'a>(fields: &'a Deb822, key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

// ---------- checksums ----------

pub fn md5_hex(data: &[u8]) -> String {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    h.update(data);
    hex_lower(&h.finalize())
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    hex_lower(&h.finalize())
}

pub fn sha1_hex(data: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(data);
    hex_lower(&h.finalize())
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------- .deb scanning ----------

/// Extract the `control` file's text from a `.deb` archive.
pub fn deb_control(deb_path: &Path) -> Result<Deb822, ScanError> {
    let bytes = fs::read(deb_path)?;
    let members = parse_ar(&bytes)?;
    let ctrl_member = members
        .iter()
        .find(|m| m.name.starts_with("control.tar"))
        .ok_or(ScanError::NoControlMember)?;
    let tar_bytes = decompress_member(&ctrl_member.name, &ctrl_member.data)?;
    let entries = parse_tar(&tar_bytes)?;
    let ctrl = entries
        .iter()
        .find(|e| {
            let n = e.name.trim_start_matches("./");
            n == "control" || n.ends_with("/control")
        })
        .ok_or(ScanError::NoControlFile)?;
    let text = String::from_utf8_lossy(&ctrl.data).to_string();
    let paras = parse_deb822_paragraphs(&text);
    Ok(paras.into_iter().next().unwrap_or_default())
}

/// One row of a `Packages` index.
#[derive(Debug, Clone)]
pub struct PackageEntry {
    pub fields: Deb822,
    pub filename: String,
    pub size: u64,
    pub md5sum: String,
    pub sha1: String,
    pub sha256: String,
}

/// Canonical field order for `Packages` index stanzas, matching real
/// `dpkg-scanpackages` output (verified against dpkg 1.22.6): the index
/// fields (Filename..SHA256) sit between the dependency group and
/// Section; fields outside this table are emitted after Description in
/// alphabetical order.
const FIELD_ORDER: &[(&str, &str)] = &[
    ("package", "Package"),
    ("source", "Source"),
    ("version", "Version"),
    ("architecture", "Architecture"),
    ("essential", "Essential"),
    ("bugs", "Bugs"),
    ("maintainer", "Maintainer"),
    ("installed-size", "Installed-Size"),
    ("pre-depends", "Pre-Depends"),
    ("depends", "Depends"),
    ("recommends", "Recommends"),
    ("suggests", "Suggests"),
    ("enhances", "Enhances"),
    ("conflicts", "Conflicts"),
    ("breaks", "Breaks"),
    ("replaces", "Replaces"),
    ("provides", "Provides"),
    ("built-using", "Built-Using"),
    ("filename", "Filename"),
    ("size", "Size"),
    ("md5sum", "MD5sum"),
    ("sha1", "SHA1"),
    ("sha256", "SHA256"),
    ("section", "Section"),
    ("priority", "Priority"),
    ("multi-arch", "Multi-Arch"),
    ("homepage", "Homepage"),
    ("description", "Description"),
];

fn field_rank(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    FIELD_ORDER.iter().position(|(k, _)| *k == n)
}

/// Canonical display name for fields outside FIELD_ORDER: lowercase,
/// then capitalize the first char of each `-`-separated word
/// (`AA-Test` -> `Aa-Test`, matching real dpkg-scanpackages).
fn canon_unknown_name(name: &str) -> String {
    name.split('-')
        .map(|part| {
            let lower = part.to_lowercase();
            let mut c = lower.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

impl PackageEntry {
    /// Render as a deb822 paragraph with index fields added and all
    /// fields emitted in real dpkg-scanpackages canonical order.
    pub fn render(&self) -> String {
        // Collect control fields plus index fields not already present.
        let mut items: Vec<(String, String)> = self.fields.clone();
        for (k, v) in [
            ("Filename", self.filename.clone()),
            ("Size", self.size.to_string()),
            ("MD5sum", self.md5sum.clone()),
            ("SHA1", self.sha1.clone()),
            ("SHA256", self.sha256.clone()),
        ] {
            if !items.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
                items.push((k.to_string(), v));
            }
        }
        // Partition: canonical-ordered known fields vs unknown (sorted
        // alphabetically, appended after Description).
        let mut known: Vec<(usize, String, String)> = Vec::new();
        let mut unknown: Vec<(String, String, String)> = Vec::new();
        for (k, v) in items {
            match field_rank(&k) {
                Some(r) => {
                    let canon = FIELD_ORDER[r].1.to_string();
                    known.push((r, canon, v));
                }
                None => unknown.push((k.to_ascii_lowercase(), k, v)),
            }
        }
        known.sort_by_key(|(r, _, _)| *r);
        unknown.sort_by(|a, b| a.0.cmp(&b.0));
        let mut s = String::new();
        for (_, k, v) in known {
            s.push_str(&k);
            s.push_str(": ");
            s.push_str(&v);
            s.push('\n');
        }
        for (_, k, v) in unknown {
            s.push_str(&canon_unknown_name(&k));
            s.push_str(": ");
            s.push_str(&v);
            s.push('\n');
        }
        s.push('\n');
        s
    }
}

/// Recursively collect `.deb` files under `dir`, returning paths sorted
/// for deterministic index output.
fn collect_debs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ScanError> {
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() {
            collect_debs(&p, out)?;
        } else if p.extension().map(|x| x == "deb").unwrap_or(false) {
            out.push(p);
        }
    }
    Ok(())
}

/// Scan a directory tree of `.deb` files → `Packages` index entries.
/// `path_prefix` is the repository-relative prefix written into
/// `Filename:` (e.g. `./dists/stable/main/binary-amd64` or an override);
/// subdirectory structure below `dir` is preserved in the filename so
/// pool-style layouts (`pool/a/apt/apt_*.deb`) index correctly.
pub fn scan_binaries(dir: &Path, path_prefix: &str) -> Result<Vec<PackageEntry>, ScanError> {
    let mut debs = Vec::new();
    collect_debs(dir, &mut debs)?;
    debs.sort();
    let mut out = Vec::new();
    for deb in debs {
        // repo-relative path: prefix + path of deb relative to scan root
        let rel = deb.strip_prefix(dir).unwrap_or(&deb);
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        let bytes = fs::read(&deb)?;
        let fields = deb_control(&deb)?;
        out.push(PackageEntry {
            filename: format!("{}/{}", path_prefix.trim_end_matches('/'), rel_s),
            size: bytes.len() as u64,
            md5sum: md5_hex(&bytes),
            sha1: sha1_hex(&bytes),
            sha256: sha256_hex(&bytes),
            fields,
        });
    }
    Ok(out)
}

/// Render entries as a complete `Packages` index file. Real
/// dpkg-scanpackages emits no header comment — stanzas only.
pub fn render_index(entries: &[PackageEntry]) -> String {
    let mut s = String::new();
    for e in entries {
        s.push_str(&e.render());
    }
    s
}

/// Verify a `.dsc`'s `Files:` checksum entries against sibling files.
/// Returns Ok(()) when every listed file exists with matching size+md5;
/// Err describes the first mismatch (real dpkg-scanpackages skips the
/// stanza with a warning in that case).
pub fn verify_dsc_files(dsc_path: &Path) -> Result<(), String> {
    let text = fs::read_to_string(dsc_path).map_err(|e| e.to_string())?;
    let fields = parse_deb822(&text);
    let files_field = fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("files"))
        .map(|(_, v)| v.clone())
        // Format 1.0 .dsc files carry no Files: stanza — accept them.
        .unwrap_or_default();
    let dir = dsc_path.parent().unwrap_or(Path::new("."));
    for line in files_field.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // Format: "<md5> <size> <filename>"
        let mut it = line.split_whitespace();
        let (Some(md5), Some(size_s), Some(name)) = (it.next(), it.next(), it.next()) else {
            return Err(format!("malformed Files entry: {line}"));
        };
        let fpath = dir.join(name);
        let data = fs::read(&fpath).map_err(|_| format!("missing file for checksum: {name}"))?;
        if data.len() as u64 != size_s.parse::<u64>().unwrap_or(u64::MAX) {
            return Err(format!("size mismatch: {name}"));
        }
        if md5_hex(&data) != md5 {
            return Err(format!("md5 mismatch: {name}"));
        }
    }
    Ok(())
}

/// One checksum-bearing field extracted from a `.dsc` for re-emission.
struct ChecksumField {
    /// Original display name.
    display: String,
    /// Continuation lines (each "hash size name").
    entries: Vec<String>,
}

/// Render one `.dsc` into a `Sources` index stanza, matching real
/// `dpkg-scansources` (dpkg-dev 1.22.x):
/// - `Source:` is renamed to `Package:`; `Format:` kept.
/// - `Binary:` must be present and non-empty.
/// - `Directory:` appended when absent.
/// - `Checksums-Sha1`, `Checksums-Sha256` and `Files:` are always
///   emitted; the `.dsc` itself is prepended to each. Entries already
///   in the `.dsc` are preserved verbatim — real dpkg-scansources does
///   NOT verify checksums against sibling files.
/// - Other `Checksums-*` fields are preserved after `Files:`.
fn render_sources_stanza(dsc_path: &Path, directory: &str) -> Result<String, String> {
    let bytes = fs::read(dsc_path).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let fields = parse_deb822(&text);
    if fields.is_empty() {
        return Err("empty .dsc".into());
    }
    // Binary: is mandatory in a .dsc.
    let binary = fields
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case("binary") && !v.trim().is_empty());
    if binary.is_none() {
        return Err(format!(
            "no binary packages specified in {}",
            dsc_path.display()
        ));
    }

    let dsc_name = dsc_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let dsc_size = bytes.len().to_string();
    let dsc_md5 = md5_hex(&bytes);
    let dsc_sha1 = sha1_hex(&bytes);
    let dsc_sha256 = sha256_hex(&bytes);

    // Partition fields: plain fields keep order; checksum-ish fields
    // (Files + Checksums-*) are pulled out for canonical re-emission.
    let mut plain: Vec<(String, String)> = Vec::new();
    let mut sha1_entries: Vec<String> = Vec::new();
    let mut sha256_entries: Vec<String> = Vec::new();
    let mut files_entries: Vec<String> = Vec::new();
    let mut other_checksums: Vec<ChecksumField> = Vec::new();
    let mut has_directory = false;

    for (k, v) in &fields {
        let kl = k.to_ascii_lowercase();
        if kl == "source" {
            // Real Sources index uses Package: — rename in place.
            plain.push(("Package".to_string(), v.clone()));
        } else if kl == "files" || kl == "checksums-sha1" || kl == "checksums-sha256" {
            let entries: Vec<String> = v
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            match kl.as_str() {
                "files" => files_entries = entries,
                "checksums-sha1" => sha1_entries = entries,
                _ => sha256_entries = entries,
            }
        } else if let Some(rest) = kl.strip_prefix("checksums-") {
            let _ = rest;
            let entries: Vec<String> = v
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            other_checksums.push(ChecksumField {
                display: k.clone(),
                entries,
            });
        } else {
            if kl == "directory" {
                has_directory = true;
            }
            plain.push((k.clone(), v.clone()));
        }
    }

    // Directory goes after the last plain field when absent.
    if !has_directory {
        plain.push(("Directory".to_string(), directory.to_string()));
    }

    let mut out = String::new();
    for (k, v) in &plain {
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        out.push('\n');
    }
    // Canonical checksum block: Sha1, Sha256, Files — .dsc first.
    out.push_str("Checksums-Sha1:\n");
    out.push_str(&format!(" {dsc_sha1} {dsc_size} {dsc_name}\n"));
    for e in &sha1_entries {
        out.push(' ');
        out.push_str(e);
        out.push('\n');
    }
    out.push_str("Checksums-Sha256:\n");
    out.push_str(&format!(" {dsc_sha256} {dsc_size} {dsc_name}\n"));
    for e in &sha256_entries {
        out.push(' ');
        out.push_str(e);
        out.push('\n');
    }
    out.push_str("Files:\n");
    out.push_str(&format!(" {dsc_md5} {dsc_size} {dsc_name}\n"));
    for e in &files_entries {
        out.push(' ');
        out.push_str(e);
        out.push('\n');
    }
    for cf in &other_checksums {
        out.push_str(&cf.display);
        out.push_str(":\n");
        for e in &cf.entries {
            out.push(' ');
            out.push_str(e);
            out.push('\n');
        }
    }
    out.push('\n');
    Ok(out)
}

/// Scan `.dsc` files → `Sources` index entries, matching real
/// `dpkg-scansources`: `Source:`→`Package:`, mandatory `Binary:`,
/// injected `Directory:` and `.dsc` checksum entries. A `.dsc` without
/// a `Binary:` field aborts the scan with an error (real behavior).
pub fn scan_sources(dir: &Path, directory: &str) -> Result<Vec<(String, String)>, ScanError> {
    let mut dscs: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "dsc").unwrap_or(false))
        .collect();
    dscs.sort();
    let mut out = Vec::new();
    for dsc in dscs {
        let rendered = render_sources_stanza(&dsc, directory)
            .map_err(|e| ScanError::TarError(format!("{}: {e}", dsc.display())))?;
        out.push((
            dsc.file_name().unwrap().to_string_lossy().to_string(),
            rendered,
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrange_ar_minimal_act_parse_assert_member() {
        // Build a tiny ar archive in-memory.
        let name = b"foo.txt/        ";
        let payload = b"hello";
        let size = payload.len();
        let mut ar = b"!<arch>\n".to_vec();
        let mut hdr = [b' '; 60];
        hdr[0..16].copy_from_slice(name);
        hdr[16..28].copy_from_slice(b"0           ");
        hdr[28..34].copy_from_slice(b"0     ");
        hdr[34..40].copy_from_slice(b"0     ");
        hdr[40..48].copy_from_slice(b"100644  ");
        let sz = format!("{size:<10}");
        hdr[48..58].copy_from_slice(sz.as_bytes());
        hdr[58..60].copy_from_slice(b"`\n");
        ar.extend_from_slice(&hdr);
        ar.extend_from_slice(payload);
        if size & 1 == 1 {
            ar.push(b'\n');
        }
        let members = parse_ar(&ar).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].data, b"hello");
    }

    #[test]
    fn arrange_deb822_act_parse_assert_fields() {
        let text = "Package: hello\nVersion: 1.0-1\nDepends: libc6\n multiarch\n\nDescription: test\n pkg\n";
        let paras = parse_deb822_paragraphs(text);
        assert_eq!(paras.len(), 2);
        assert_eq!(get_field(&paras[0], "Package"), Some("hello"));
        assert_eq!(get_field(&paras[0], "Depends"), Some("libc6\n multiarch"));
        assert_eq!(get_field(&paras[1], "Description"), Some("test\n pkg"));
    }

    #[test]
    fn arrange_checksum_act_assert_hex() {
        let h = md5_hex(b"abc");
        assert_eq!(h, "900150983cd24fb0d6963f7d28e17f72");
        let s = sha256_hex(b"abc");
        assert_eq!(s.len(), 64);
    }

    #[test]
    fn arrange_deb822_dup_key_act_continuation_assert_last_field() {
        // Arrange — duplicate key: continuation must extend the LAST
        // occurrence, not the first
        let text = "Depends: liba\nDepends: libb\n continued\n";
        // Act
        let fields = parse_deb822(text);
        // Assert — continuation extends the second Depends, not the first
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].1, "liba");
        assert_eq!(fields[1].1, "libb\n continued");
    }

    #[test]
    fn arrange_nested_debs_act_scan_assert_relative_filename() {
        // Arrange — pool-style layout: scanroot/a/pkg/pkg.deb
        let dir = std::env::temp_dir().join(format!("dscan-nest-{}", std::process::id()));
        let sub = dir.join("a/pkg");
        fs::create_dir_all(&sub).unwrap();
        // minimal valid .deb: ar archive with control.tar (uncompressed tar)
        let control = b"Package: pkg\nVersion: 1.0\n";
        let mut tar = vec![0u8; 512];
        tar[0..7].copy_from_slice(b"control");
        tar[100..108].copy_from_slice(b"0000644\0");
        tar[108..116].copy_from_slice(b"0000000\0");
        tar[116..124].copy_from_slice(b"0000000\0");
        let sz = format!("{:011o}\0", control.len());
        tar[124..136].copy_from_slice(sz.as_bytes());
        tar[156] = b'0';
        tar.extend_from_slice(control);
        tar.resize(512 + control.len().div_ceil(512) * 512, 0);
        // wrap tar in ar as control.tar
        let mut ar = b"!<arch>\n".to_vec();
        let mut hdr = [b' '; 60];
        hdr[0..16].copy_from_slice(b"control.tar/    ");
        hdr[16..28].copy_from_slice(b"0           ");
        hdr[28..34].copy_from_slice(b"0     ");
        hdr[34..40].copy_from_slice(b"0     ");
        hdr[40..48].copy_from_slice(b"100644  ");
        let szs = format!("{:<10}", tar.len());
        hdr[48..58].copy_from_slice(szs.as_bytes());
        hdr[58..60].copy_from_slice(b"`\n");
        ar.extend_from_slice(&hdr);
        ar.extend_from_slice(&tar);
        if tar.len() & 1 == 1 {
            ar.push(b'\n');
        }
        fs::write(sub.join("pkg.deb"), &ar).unwrap();
        // Act
        let entries = scan_binaries(&dir, "pool").unwrap();
        // Assert — Filename preserves subdirectory relative path
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].filename, "pool/a/pkg/pkg.deb");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn arrange_bad_deb_act_control_assert_err() {
        let dir = std::env::temp_dir().join(format!("dscan-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("bad.deb");
        fs::write(&p, b"not an ar archive").unwrap();
        match deb_control(&p) {
            Err(ScanError::NotArArchive) => {}
            other => panic!("expected NotArArchive, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
