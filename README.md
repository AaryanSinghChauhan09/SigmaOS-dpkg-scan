# SigmaOS-dpkg-scan

`.deb` control-file extraction and deb822 parsing for the SigmaOS dpkg
toolchain, plus a dispatcher for repository index generation. Pure
Rust: ar + ustar tar + deb822 + gzip/zstd/xz decompression — no
external tools required for `control`.

Index generation is delegated to the dedicated, differentially-verified
components `SigmaOS-dpkg-scanpackages` (`dpkg-scanpackages`) and
`SigmaOS-dpkg-scansources` (`dpkg-scansources`), so `Packages`/`Sources`
output always matches the reference `dpkg` 1.22.x behavior — including
override files, `--multiversion`, checksums, and warning semantics.

## Usage

```sh
sigmaos-dpkg-scan scanbinaries [options] <binary-path> [override-file [path-prefix]]
sigmaos-dpkg-scan scanpackages [options] <source-path> [override-file [path-prefix]]
sigmaos-dpkg-scan control <file.deb>
```

`scanbinaries` and `scanpackages` forward their arguments verbatim to
`dpkg-scanpackages` / `dpkg-scansources` on `PATH` (the binaries built
by `SigmaOS-dpkg-scanpackages` / `SigmaOS-dpkg-scansources`) and
propagate their exit status. `control` prints the `control` stanza of
a `.deb` natively.

## Packaging

`scripts/build-deb.sh` builds the binary with cargo and packs it as
`sigmaos-dpkg-scan_<ver>_<arch>.deb` via `dpkg-deb` for the SigmaOS Debian overlay
(`SigmaOS-pkgs-deb`, suite `trixie-sigmaos`). The binary
installs as `/usr/bin/sigmaos-dpkg-scan` — never the upstream archive name — so
it cannot collide with the corresponding Debian package.
`tests/build-deb.sh` verifies the package. Flags: `--debug`,
`--output=DIR`, `--version=VER` (default `0.1.0-1` from `Cargo.toml`).

## What's next

- Index generation parity is owned by `SigmaOS-dpkg-scanpackages` and
  `SigmaOS-dpkg-scansources` (differential-verified vs dpkg 1.22.x);
  this repo intentionally delegates rather than duplicating that work.
- Wire `sigmaos-dpkg-scan` into the ISO image / dependent suites
  alongside the dedicated scan components.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- `SigmaOS-dpkg` — .deb archive database and control parsing
- `SigmaOS-apt` — repository index consumption
- `SigmaOS-debootstrap` — base-system installation
