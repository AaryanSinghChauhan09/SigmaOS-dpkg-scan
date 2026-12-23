# SigmaOS-dpkg-scan

`dpkg-scanpackages` / `dpkg-scanbinaries` compatible index generator —
builds Debian `Packages` and `Sources` repository indices from `.deb`
and `.dsc` files. Pure Rust: ar + ustar tar + deb822 + gzip/zstd/xz
decompression, MD5/SHA-256 checksums. No external tools required.

## Usage

```sh
sigmaos-dpkg-scan scanbinaries <dir-of-.deb> [path-prefix]
sigmaos-dpkg-scan scanpackages <dir-of-.dsc> <directory>
sigmaos-dpkg-scan control <file.deb>
```

`scanbinaries` emits a `Packages` index (control fields + `Filename`,
`Size`, `MD5sum`, `SHA256`). `scanpackages` emits `Sources` stanzas,
verifying each `.dsc`'s `Files:` md5/size checksums against sibling
files — stanzas that fail verification are skipped with a warning,
matching real `dpkg-scanpackages` behavior.

## Packaging

`scripts/build-deb.sh` builds the binary with cargo and packs it as
`sigmaos-dpkg-scan_<ver>_<arch>.deb` via `dpkg-deb` for the SigmaOS Debian overlay
(`SigmaOS-pkgs-deb`, suite `trixie-sigmaos`). The binary
installs as `/usr/bin/sigmaos-dpkg-scan` — never the upstream archive name — so
it cannot collide with the corresponding Debian package.
`tests/build-deb.sh` verifies the package. Flags: `--debug`,
`--output=DIR`, `--version=VER` (default `0.1.0-1` from `Cargo.toml`).

## What's next

- Declared next milestone: xz/zstd control.tar members, Sources .dsc checksum verification
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- `SigmaOS-dpkg` — .deb archive database and control parsing
- `SigmaOS-apt` — repository index consumption
- `SigmaOS-debootstrap` — base-system installation
