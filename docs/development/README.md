# Development guide

Vigie has two applications in one repository:

| Edition | Folder | Interface | Target |
| --- | --- | --- | --- |
| Windows | `src-gpui/`, `crates/`, `vendor/` | GPUI, Direct3D 11 | Windows 10 22H2 and later, x64 and ARM64 |
| Linux | `linux/` | egui, OpenGL | Wayland and X11 |

The Linux edition is a Cargo workspace of its own. The other pages of this folder come from Argus: they describe the Windows application, and some name scripts (`start.bat`, `pnpm`, `scripts/dev-*.mjs`) that Vigie does not keep. Their source is in the [Argus repository](https://github.com/Ray-lea/Argus).

## Windows

Needed: Visual Studio C++ Build Tools, the Rust version in [.rust-version](../../.rust-version), the Node.js version in [.node-version](../../.node-version), and NSIS 3.13 for the installer.

```powershell
node scripts/build.mjs               # target/release/vigie.exe
node scripts/build.mjs --installer   # and target/release/bundle/nsis/
cargo test --workspace               # tests; most of them run on Windows only
node scripts/i18n.mjs                # French and English catalogs agree
```

## Linux

Needed: Rust 1.95 or later and a C compiler.

```bash
cd linux
cargo run                            # the application
cargo test
cargo run -- --help                  # command line
```

## Releases

GitHub Actions builds and tests both editions. Pushing a tag `vX.Y.Z` that matches the version in `package.json` publishes the packages with their SHA-256 checksums. The packages are not code-signed.
