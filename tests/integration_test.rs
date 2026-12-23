// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::process::Command;

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH").map_or(false, |path| {
        std::env::split_paths(&path).any(|dir| {
            let cand = dir.join(tool);
            cand.is_file()
                && std::fs::metadata(&cand)
                    .map(|m| {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            m.permissions().mode() & 0o111 != 0
                        }
                        #[cfg(not(unix))]
                        {
                            true
                        }
                    })
                    .unwrap_or(false)
        })
    })
}

#[test]
fn cli_help_and_unknown_command() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_sigmaos-dpkg-scan");

    // Act
    let help = Command::new(bin).arg("--help").output().expect("help");
    let no_args = Command::new(bin).output().expect("no args");
    let unknown = Command::new(bin).arg("bogus").output().expect("unknown");

    // Assert
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("scanbinaries"));
    assert_eq!(no_args.status.code(), Some(2));
    assert!(!unknown.status.success());
}

#[test]
fn cli_scanbinaries_delegates_or_reports_missing() {
    // Arrange — empty scan dir; behavior depends on whether the
    // dedicated dpkg-scanpackages binary is installed.
    let bin = env!("CARGO_BIN_EXE_sigmaos-dpkg-scan");
    let dir = std::env::temp_dir().join(format!(
        "sigmaos-dpkg-scan-it-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    // Act
    let out = Command::new(bin)
        .args(["scanbinaries", dir.to_str().unwrap()])
        .output()
        .expect("scanbinaries");

    // Assert
    let stderr = String::from_utf8_lossy(&out.stderr);
    if on_path("dpkg-scanpackages") {
        assert!(out.status.success(), "stderr={stderr}");
        assert!(stderr.contains("Wrote 0 entries"), "stderr={stderr}");
    } else {
        assert!(!out.status.success());
        assert!(
            stderr.contains("dpkg-scanpackages not found"),
            "stderr={stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_scanpackages_delegates_or_reports_missing() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_sigmaos-dpkg-scan");
    let dir = std::env::temp_dir().join(format!(
        "sigmaos-dpkg-scan-it-src-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    // Act
    let out = Command::new(bin)
        .args(["scanpackages", dir.to_str().unwrap()])
        .output()
        .expect("scanpackages");

    // Assert
    let stderr = String::from_utf8_lossy(&out.stderr);
    if on_path("dpkg-scansources") {
        assert!(out.status.success(), "stderr={stderr}");
    } else {
        assert!(!out.status.success());
        assert!(
            stderr.contains("dpkg-scansources not found"),
            "stderr={stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
