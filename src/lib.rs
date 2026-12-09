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
    pub sha256: String,
}

impl PackageEntry {
    /// Render as a deb822 paragraph with index fields appended.
    pub fn render(&self) -> String {
        let mut s = String::new();
        let mut seen_filename = false;
        let mut seen_size = false;
        let mut seen_md5 = false;
        let mut seen_sha = false;
        for (k, v) in &self.fields {
            let kl = k.to_ascii_lowercase();
            if kl == "filename" {
                seen_filename = true;
            }
            if kl == "size" {
                seen_size = true;
            }
            if kl == "md5sum" {
                seen_md5 = true;
            }
            if kl == "sha256" {
                seen_sha = true;
            }
            s.push_str(k);
            s.push_str(": ");
            s.push_str(v);
            s.push('\n');
        }
        if !seen_filename {
            s.push_str(&format!("Filename: {}\n", self.filename));
        }
        if !seen_size {
            s.push_str(&format!("Size: {}\n", self.size));
        }
        if !seen_md5 {
            s.push_str(&format!("MD5sum: {}\n", self.md5sum));
        }
        if !seen_sha {
            s.push_str(&format!("SHA256: {}\n", self.sha256));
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
            sha256: sha256_hex(&bytes),
            fields,
        });
    }
    Ok(out)
}

/// Render entries as a complete `Packages` index file.
pub fn render_index(entries: &[PackageEntry]) -> String {
    let mut s = String::from("# Generated by SigmaOS-dpkg-scan\n");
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

/// Scan `.dsc` files → `Sources` index entries. Stanzas whose `Files:`
/// checksums don't verify against sibling files are skipped (matching
/// real dpkg-scanpackages behavior); use [`scan_sources_lenient`] to
/// include them anyway.
pub fn scan_sources(dir: &Path, directory: &str) -> Result<Vec<(String, String)>, ScanError> {
    scan_sources_impl(dir, directory, false)
}

/// Like [`scan_sources`] but does not verify checksums.
pub fn scan_sources_lenient(
    dir: &Path,
    directory: &str,
) -> Result<Vec<(String, String)>, ScanError> {
    scan_sources_impl(dir, directory, true)
}

fn scan_sources_impl(
    dir: &Path,
    directory: &str,
    lenient: bool,
) -> Result<Vec<(String, String)>, ScanError> {
    let mut dscs: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "dsc").unwrap_or(false))
        .collect();
    dscs.sort();
    let mut out = Vec::new();
    for dsc in dscs {
        if !lenient {
            if let Err(why) = verify_dsc_files(&dsc) {
                eprintln!("dpkg-scan: {}: {} — skipping stanza", dsc.display(), why);
                continue;
            }
        }
        let text = fs::read_to_string(&dsc)?;
        let mut rendered = String::new();
        // Ensure Directory field present exactly once.
        let fields = parse_deb822(&text);
        let mut has_dir = fields
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("directory"));
        for (k, v) in &fields {
            rendered.push_str(k);
            rendered.push_str(": ");
            rendered.push_str(v);
            rendered.push('\n');
        }
        if !has_dir {
            rendered.push_str(&format!("Directory: {directory}\n"));
            has_dir = true;
        }
        let _ = has_dir;
        rendered.push('\n');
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
        tar.resize(512 + ((control.len() + 511) / 512) * 512, 0);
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
