# Changelog

## Unreleased

### Added

- ship changelog.Debian.gz in .deb payload (2026-12-20, `5f83ea5`)
- add .deb packaging for the SigmaOS Debian overlay (2026-12-20, `32edcad`)

### Fixed

- strip ELF payload and repair changelog test (2026-12-20, `7e9483e`)
- reference common-licenses/GPL-3 in copyright (2026-12-20, `c275f3f`)
- add --help support, SPDX, and replace dummy test with AAA CLI tests (2026-12-19, `dd56704`)

### Changed

- Match real dpkg-scanpackages/scansources output byte-for-byte (2026-12-09, `a7e27e8`)
- use div_ceil in test tar sizing (2026-12-09, `2412634`)
- dpkg-scan: Debian fidelity — recursive pool scan + deb822 continuation fix (2026-12-09, `c05b94a`)
- SigmaOS-dpkg-scan: dpkg-scanpackages/scanbinaries index generator (2026-12-09, `b8b9a6c`)
