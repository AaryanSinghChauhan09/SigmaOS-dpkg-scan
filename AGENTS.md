# AGENTS.md — SigmaOS-dpkg-scan

SigmaOS component. Automated agents must:
- Maintain `#![forbid(unsafe_code)]`.
- Keep code/docs SigmaOS-native.
- Run `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt` before committing.
- Keep `COMPONENT.toml`, `README.md`, `tools-sigmaos.sh` up to date.

## Rules
- Single `main` branch; GPL-3.0-or-later; no hardcoded secrets.
- No stubs — real working code only.

## Component notes

- Scope: `.deb` `control` extraction + deb822/ar/tar parsing
  (`deb_control`, `get_field`, `parse_deb822`, `parse_deb822_paragraphs`,
  `parse_ar`, `parse_tar`, `decompress_member`). Library consumers:
  `SigmaOS-dpkg-name`, `SigmaOS-dpkg-vendor`.
- `scanbinaries`/`scanpackages` CLI subcommands delegate to the
  `dpkg-scanpackages`/`dpkg-scansources` binaries on `PATH` — the
  differential-verified ports in `SigmaOS-dpkg-scanpackages` and
  `SigmaOS-dpkg-scansources`. Do NOT reimplement index generation here;
  parity work belongs in those repos.

## Repository Skill

- Read `.agents/skills/sigmaos-dpkg-scan-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
