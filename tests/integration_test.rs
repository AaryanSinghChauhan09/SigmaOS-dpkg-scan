// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::process::Command;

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
fn cli_scanbinaries_on_empty_dir_reports_zero() {
    // Arrange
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
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("scanned 0 package(s)"), "stderr={stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
