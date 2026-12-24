# SigmaOS-dpkg-scan — Current Working & Connection Status

## Component

- **Name:** SigmaOS-dpkg-scan
- **Description:** .deb control extraction and deb822 parsing; delegates Packages/Sources index generation to dpkg-scanpackages/dpkg-scansources
- **Manifest:** `COMPONENT.toml`
- **Agent rules:** `AGENTS.md`

## Working status

- Implementation: Rust crate (`src/lib.rs` + `src/main.rs`), real working code — no stubs.
- Scope: `.deb` `control` extraction + deb822 parsing (library, used by
  `SigmaOS-dpkg-name` and `SigmaOS-dpkg-vendor`). `scanbinaries`/
  `scanpackages` subcommands delegate to the `dpkg-scanpackages`/
  `dpkg-scansources` binaries on `PATH`.
- Rationale: `SigmaOS-dpkg-scanpackages` and `SigmaOS-dpkg-scansources`
  are differential-verified byte-identical ports of dpkg 1.22.x; this
  component previously carried a divergent reimplementation of the same
  index generation, which was removed in favor of delegation.
- Verification gates: `cargo build`, `cargo test`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo fmt --all -- --check`.

## Contract

- Provides:  `sigmaos-dpkg-scan`
- Depends on:  
- Interconnect hook: `tools-sigmaos.sh`

## Connection status

- Part of the SigmaOS multi-repository component ecosystem; single `main` branch per repository.
- Cross-component wiring is declared in `COMPONENT.toml` ([contract] provides/depends_on) and exercised through `tools-sigmaos.sh`.
- Gaps and next milestones are tracked in `COMPONENT.toml` ([maturity]) and the project wiki.

## Debian-track readiness (agent guide)

This component ships as a `sigmaos-*` `.deb` in the `trixie-sigmaos` apt
overlay: `scripts/build-deb.sh` builds it, `tests/build-deb.sh` verifies
control fields/payload, and the `deb-lintian` CI job gates on lintian
errors. Open release gates before it is "ready to use" on installed
systems:

1. **Signed publish** — the `.deb` must be ingested into the
   `trixie-sigmaos` reprepro suite by `SigmaOS-pkgs-deb`
   (`publish-deb.sh`) with a maintainer-held GPG signing key
   (`SIGMAOS_DEB_SIGN_KEY` from CI secrets, never committed).
2. **Repo hosting** — the suite must be served over HTTPS and referenced
   via `SIGMAOS_DEB_REPO_URL` when building the Debian live image.
3. **Installed-system verification** — `apt install sigmaos-*` on a
   clean trixie system; `piuparts` install/upgrade and `autopkgtest`
   smoke (`--help`, exit codes) are still TODO in CI.
4. **Parity upkeep** — keep differential tests vs the reference tool
   current as Debian point releases land; bump `COMPONENT.toml`
   `next_milestone` when a gate flips.

## AI agent rules for future development

See `AGENTS.md` — it is the authoritative rule set (build/test gates, no-unsafe, AAA tests,
GPL-3.0-or-later, SigmaOS identity, no upstream references, fail-fast, secure defaults).

<!-- sigmaos-whats-next:begin -->

## What's next

- **Declared maturity:** `Implemented`
- **Next milestone:** xz/zstd control.tar members, Sources .dsc checksum verification
- **Test evidence:** cargo test; tests/build-deb.sh PASS
- Declared next milestone: xz/zstd control.tar members, Sources .dsc checksum verification
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

<!-- sigmaos-whats-next:end -->
