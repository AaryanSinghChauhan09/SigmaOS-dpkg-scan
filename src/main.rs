// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! sigmaos-dpkg-scan — `.deb` control reader and index-scan dispatcher.
//!
//! `control` is implemented natively. `scanbinaries`/`scanpackages`
//! delegate to the dedicated, differentially-verified `dpkg-scanpackages`
//! / `dpkg-scansources` binaries (SigmaOS-dpkg-scanpackages /
//! SigmaOS-dpkg-scansources) so index generation always matches the
//! reference behavior.

use sigmaos_dpkg_scan as scan;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!(
        "  sigmaos-dpkg-scan scanbinaries [options] <binary-path> [override-file [path-prefix]]"
    );
    eprintln!("       (delegates to dpkg-scanpackages)");
    eprintln!(
        "  sigmaos-dpkg-scan scanpackages [options] <source-path> [override-file [path-prefix]]"
    );
    eprintln!("       (delegates to dpkg-scansources)");
    eprintln!("  sigmaos-dpkg-scan control <file.deb>");
    std::process::exit(2);
}

fn find_on_path(tool: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(tool);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if cand
                    .metadata()
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
                {
                    return Some(cand);
                }
            }
            #[cfg(not(unix))]
            return Some(cand);
        }
    }
    None
}

fn delegate(tool: &str, component: &str, args: &[String]) -> ExitCode {
    let Some(exe) = find_on_path(tool) else {
        eprintln!(
            "sigmaos-dpkg-scan: {tool} not found on PATH — install the {component} component"
        );
        return ExitCode::FAILURE;
    };
    match std::process::Command::new(exe).args(args).status() {
        Ok(st) => ExitCode::from(st.code().unwrap_or(1).clamp(0, 255) as u8),
        Err(e) => {
            eprintln!("sigmaos-dpkg-scan: failed to run {tool}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    if args[0] == "--help" || args[0] == "-h" {
        println!("usage:");
        println!("  sigmaos-dpkg-scan scanbinaries [options] <binary-path> [override-file [path-prefix]]");
        println!("       (delegates to dpkg-scanpackages)");
        println!("  sigmaos-dpkg-scan scanpackages [options] <source-path> [override-file [path-prefix]]");
        println!("       (delegates to dpkg-scansources)");
        println!("  sigmaos-dpkg-scan control <file.deb>");
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "scanbinaries" => delegate("dpkg-scanpackages", "SigmaOS-dpkg-scanpackages", &args[1..]),
        "scanpackages" => delegate("dpkg-scansources", "SigmaOS-dpkg-scansources", &args[1..]),
        "control" => {
            let Some(path) = args.get(1) else {
                eprintln!("error: control needs <file.deb>");
                return ExitCode::FAILURE;
            };
            match scan::deb_control(Path::new(path)) {
                Ok(fields) => {
                    for (k, v) in &fields {
                        println!("{k}: {v}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {}: {e}", Path::new(path).display());
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("error: unknown command: {other}");
            usage();
        }
    }
}
