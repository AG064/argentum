# Third-party notices

## Optional local artifact assets

The explicitly selected local artifact package includes PDFium chromium/8100
(Windows x64, non-V8/non-XFA) from bblanchon/pdfium-binaries and Noto Sans from
Google Fonts revision 2984c575fdce412ee02b2baaba67672b9a9434d8. Exact upstream
URLs, byte bounds and SHA-256 pins are in `third-party/local-artifact-assets.json`.
PDFium's upstream license and bundled component notices are retained with the
optional package. Noto Sans is under SIL Open Font License 1.1; its exact OFL
text is included in that package as `OFL-NotoSans.txt`. Neither is needed to
start Argentum.

Argentum by AG064 (https://github.com/AG064/argentum).
First-party code is licensed under `AGPL-3.0-only` ([LICENSE](LICENSE)), with the
additional terms in [NOTICE.md](NOTICE.md). This file lists the separate terms of
third-party components.

Cargo.lock pins Rust package versions/checksums. The portable CLI package
contains `dependency-notices.json` for its selected dependency closure and full
license/notice files under `licenses/`. Build-only dependencies are included
conservatively; this does not imply they are all linked into the executable.
Dependency license policy is checked with `cargo deny` against `deny.toml`.

`eventsource-stream` 0.2.3 and `reqwest-eventsource` 0.6.0 declare
`MIT OR Apache-2.0` but omit license text in both their registry archives and
the recorded upstream revisions. Packaging explicitly selects the declared
Apache-2.0 option for these exact revisions, retains full standard terms and
their original manifest/README grant and attribution metadata, and records the
selection. `third-party/missing-license-texts.json` pins the declaration sources
and retained term identity. An unknown missing notice still fails packaging.
`profiling` 1.0.18 (`MIT OR Apache-2.0`) and `spirv` 0.4.0 (Apache-2.0), used by the
Windows voice, omit license text in the same way and are handled the same. So are the
packages of the desktop window that omit it; the file lists each one, with the license
text of its own repository where the package has only the MIT license.

## Separate source modules and optional downloads

| Component | Terms and handling |
| --- | --- |
| Lucide/selected Feather SVG assets in  `ui/assets/icons/lucide` and `crates/argentum-desktop/assets/icons` | ISC and retained MIT terms in each directory's LICENSE; retained with interface source, not in the CLI binary package |
| Company and model marks from Lobe Icons in `crates/argentum-desktop/assets/brands` | MIT, Copyright (c) 2023 LobeHub, in the directory's LICENSE, except Xiaomi's mark, which is from its own site; each mark belongs to its owner and only names that owner's models or service |
| GPUI 0.3.0 | Apache-2.0; the desktop window is made with it. `third-party/gpui_renderer_d3d11` is a changed copy of its Windows renderer, under the same license |
| Slint 1.19.1 | `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`; preserve upstream options, do not simplify to MIT. Argentum uses Slint under its `GPL-3.0-only` option, which section 13 of the AGPL-3.0 allows to be combined with this project, and keeps the `AboutSlint` widget in Settings > About. Only the Android app includes Slint |
| pokka-core 1.0.5 in `third-party/pokka-core` | Apache-2.0, with MIT and BSD-2-Clause pronunciation tables; a reduced and changed copy, linked into the Windows builds. Its license files are in that folder and in the package |
| Optional Warden Titan voice download | Pokka 1.0 8-bit speech model, Apache-2.0, with word lists under Apache-2.0 and MIT; explicit pinned download, not bundled. Its license files are downloaded with it |
| Optional Windows llama.cpp b10621 | MIT upstream runtime; explicit separately pinned download, not bundled in the CLI package |
| rmcp 3.16.0 | Apache-2.0; only in builds with the optional `extensions` feature |
| Playwright 1.64.0 in `extensions/browser` | Apache-2.0; installed separately for the optional browser adapter, not bundled in any package |
| Optional Qwen3.5-0.8B GGUF offers | Apache-2.0 model terms; source/revision/hash/size metadata is embedded in the bounded offers; no model bytes packaged |
| Android llama-cpp-2 / llama-cpp-sys-2 0.1.156 | MIT OR Apache-2.0 crates with vendored upstream source; target-specific Android module, not CLI runtime payload |
| Jetpack Compose 1.7.6, Activity 1.9.3 and the AndroidX and Kotlin libraries they need | Apache-2.0; the screens of the Android app are made with them, so they are in the APK |
| Gradle 9.1.0 wrapper | Apache-2.0; retained wrapper source/JAR and pinned distribution checksum under platforms/android; not CLI runtime payload |
| Public ring signing-test DER fixture | Deliberately public test key, never a user credential; provenance is in crates/argentum-providers/tests/fixtures/chatgpt/README.md |

Third-party notices are not rewritten as project-owned licenses. Download/install
consent is not authority to redistribute optional models/runtimes. Before another
platform package is distributed, include its actual component notices and review
its applicable upstream terms.
