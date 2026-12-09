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

## See Also

- `SigmaOS-dpkg` — .deb archive database and control parsing
- `SigmaOS-apt` — repository index consumption
- `SigmaOS-debootstrap` — base-system installation
