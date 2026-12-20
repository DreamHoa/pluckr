# Third-party notices

Pluckr is licensed under the GNU General Public License v3.0 (see `LICENSE`). It includes or is built from the following third-party components, each under its own license.

## Shipped with the installer

| Component | License | License text |
|---|---|---|
| [Everything](https://www.voidtools.com) 1.4.1 by voidtools (file search engine, includes PCRE) | MIT-style | `everything/License.txt` |
| [ECDICT](https://github.com/skywind3000/ECDICT) (English–Chinese dictionary data) | MIT | `builtin-plugins/translate/dict/ECDICT-LICENSE.txt` |
| [WordNet 3.0](https://wordnet.princeton.edu) (synonyms) | WordNet 3.0 license | `builtin-plugins/translate/dict/WORDNET-LICENSE.txt` |
| [QR Code generator](https://github.com/nayuki/QR-Code-generator) by Project Nayuki | MIT | header of `builtin-plugins/phone-transfer/qrcodegen.js` |

Paths are relative to the installation folder.

## Compiled into the program

| Component | License |
|---|---|
| [Tauri](https://tauri.app) and its NSIS installer template (Tauri Programme within The Commons Conservancy) | MIT or Apache-2.0 |
| [Svelte](https://svelte.dev) | MIT |
| [CodeMirror](https://codemirror.net) and [Lezer](https://lezer.codemirror.net) | MIT |
| Rust crates listed in `src-tauri/Cargo.lock` | Mostly MIT and/or Apache-2.0; also BSD, Zlib, Unicode-3.0, MPL-2.0, BSL-1.0 |

The full license text of each Rust crate and npm package is included in its source package (crates.io / npm).
