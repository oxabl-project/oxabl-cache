# Fonts

The app serves its four faces itself (`font-src 'self'`). Each file is a Latin woff2 subset, copied unchanged from the npm package named here. Every face is distributed under the SIL Open Font License 1.1; the `LICENSE-*.txt` files here carry the license and the upstream attribution.

| File | Face | Source package |
| --- | --- | --- |
| `ibm-plex-sans-latin-wght-normal.woff2` | IBM Plex Sans, variable weight | `@fontsource-variable/ibm-plex-sans@5.3.0` |
| `michroma-latin-400-normal.woff2` | Michroma | `@fontsource/michroma@5.3.0` |
| `ibm-plex-mono-latin-400-normal.woff2` | IBM Plex Mono | `@fontsource/ibm-plex-mono@5.2.7` |
| `martian-mono-chrome.woff2` | Martian Mono, chrome subset | see below |

## Martian Mono chrome subset

`martian-mono-chrome.woff2` is derived from Martian Mono v6 as packaged by `@fontsource-variable/martian-mono@5.3.0`. It contains only ASCII uppercase, digits, space, and punctuation (`U+0020–0040`, `U+0041–005A`, `U+005B–0060`, `U+007B–007E`). HarfBuzz performed the glyph subset and WOFF2 encoded the result. The license and the upstream attribution are in the source package.

## Fallback faces

`css/app.css` scales a system face to each web face, so a page set in the stand-in lays out like the page set in the real face. `scripts/measure-fallback-faces.ts` measures the numbers. Run `pnpm run fonts:measure` again when a file here changes.
