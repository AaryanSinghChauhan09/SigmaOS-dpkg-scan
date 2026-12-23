#![forbid(unsafe_code)]
//! SigmaOS-dpkg-scan: `.deb` control-file extraction and deb822
//! parsing for the SigmaOS dpkg toolchain. Pure-Rust ar + tar +
//! deb822 implementation; no external tools required.
//!
//! Index generation (`Packages`/`Sources`) lives in the dedicated,
//! differentially-verified components `SigmaOS-dpkg-scanpackages` and
//! `SigmaOS-dpkg-scansources`; the `sigmaos-dpkg-scan` CLI delegates
//! its `scanbinaries`/`scanpackages` subcommands to those binaries.

use std::fmt;
use std::fs;
use std::io::Read;
use std::path::Path;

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
