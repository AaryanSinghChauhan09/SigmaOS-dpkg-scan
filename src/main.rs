// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! sigmaos-dpkg-scan — archive index scanner CLI.

use sigmaos_dpkg_scan as scan;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  sigmaos-dpkg-scan scanbinaries <dir> [path-prefix]");
    eprintln!("  sigmaos-dpkg-scan scanpackages <dir> <directory>");
    eprintln!("  sigmaos-dpkg-scan control <file.deb>");
    std::process::exit(2);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    if args[0] == "--help" || args[0] == "-h" {
        println!("usage:");
        println!("  sigmaos-dpkg-scan scanbinaries <dir> [path-prefix]");
        println!("  sigmaos-dpkg-scan scanpackages <dir> <directory>");
        println!("  sigmaos-dpkg-scan control <file.deb>");
        return ExitCode::SUCCESS;
    }
    let r: Result<(), String> = (|| match args[0].as_str() {
        "scanbinaries" => {
            let dir = PathBuf::from(args.get(1).ok_or("scanbinaries needs <dir>")?);
            let prefix = args.get(2).map(String::as_str).unwrap_or(".");
            let entries = scan::scan_binaries(&dir, prefix).map_err(|e| e.to_string())?;
            print!("{}", scan::render_index(&entries));
            eprintln!("# scanned {} package(s)", entries.len());
            Ok(())
        }
        "scanpackages" => {
            let dir = PathBuf::from(args.get(1).ok_or("scanpackages needs <dir>")?);
            let directory = args.get(2).map(String::as_str).unwrap_or(".");
            let entries = scan::scan_sources(&dir, directory).map_err(|e| e.to_string())?;
            for (_, stanza) in &entries {
                print!("{stanza}");
            }
            eprintln!("# scanned {} source package(s)", entries.len());
            Ok(())
        }
        "control" => {
            let path = PathBuf::from(args.get(1).ok_or("control needs <file.deb>")?);
            let fields = scan::deb_control(&path).map_err(|e| e.to_string())?;
            for (k, v) in &fields {
                println!("{k}: {v}");
            }
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
