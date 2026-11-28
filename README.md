# ki-osk-wasm

The keyboard engine of [ki-osk](https://github.com/jjtc/ki-osk)
(`osk-engine`) built to WebAssembly, for:

- **a keyboard for web kiosks**: an on-screen keyboard a page embeds
  (`web/ki-osk.js`), drawn as HTML at the engine's key rects, typing into
  the page's `<input>`, `<textarea>` and contenteditable fields;
- **a ChromeOS input method** (`chromeos/`): the composers (Pinyin,
  Jyutping, kana-kanji, Hangul, Hindi from Latin letters) and English
  word suggestions, through `chrome.input.ime`;
- **a page to try it on** (`site/index.html`).

It learns nothing and keeps nothing; nothing typed leaves the page.

## How it works

- `src/`: the module. `tree.rs` keeps the packs' files in memory, each
  checked against the release's index; `host.rs` answers the engine from
  them; `session.rs` turns the engine's actions into what a page does;
  `frame.rs` says what to draw; `lib.rs` is what JavaScript sees (`Data`,
  `Keyboard`).
- `web/`: the component, `ki-osk.js` and `ki-osk.css`.
- The packs are ki-osk-lang-content's, of the release ki-osk's `lang.lock`
  pins (`release.json` beside the page). A browser cannot fetch GitHub's
  release downloads from another site, so `build.sh` stages the packs a
  page serves beside it (`packs/`, as `pack.<id>.tar.gz`); the component
  keeps a pack only once its archive and each file match the index.

## Embedding

```html
<link rel="stylesheet" href="ki-osk/ki-osk.css">
<script type="module">
  import { createKeyboard } from "./ki-osk/ki-osk.js";
  const osk = await createKeyboard({ layouts: ["us", "de"], hideOnBlur: true });
</script>
```

| Option | |
|---|---|
| `layouts`, `layout` | the layouts the globe key goes through, and the first |
| `packs` | default: those of the layouts, the text rules and the emoji picker |
| `languages` | typed besides each layout's own |
| `autocorrect`, `autoCapitalize`, `glide` | |
| `caretSlide`, `deleteSlide` | sliding along the space bar moves the caret; sliding left from Backspace deletes words |
| `clipboardHistory`, `pinnedClips` | what the page copies, offered on the strip and in the clipboard panel (a long press on the emoji key) |
| `editingPanel` | a long press on the emoji key: select all, copy, cut, paste, undo, redo, arrows, Home, End (on unless false) |
| `emojiOnStrip`, `numberRow`, `splitKeys` | off unless true |
| `doubleSpaceFullStop` | on unless false |
| `longPressMs` | 100 to 2000 (400) |
| `rowHeight`, `root`, `fields`, `suppressSystemKeyboard`, `hideOnBlur`, `base` | where and how it is drawn, and which fields it serves |

Copy `dist/site`'s `ki-osk.js`, `ki-osk.css`, `pkg/`, `packs/` and
`release.json` beside the page.

## Build

It builds against a ki-osk checkout beside it, `../ki-osk` (or
`KI_OSK_DIR`): its engine by path, and its `lang.lock`. It needs the
toolchain `rust-toolchain.toml` names, `wasm-bindgen-cli` at the crate's
version (`cargo install wasm-bindgen-cli --version 0.2.125`), `wasm-opt`
if there is one, and python3.

```sh
./build.sh   # dist/site: the component and the try-it page; dist/chromeos
python3 -m http.server -d dist/site
```

`LANG_RELEASE` names where the release's assets are: a directory (what
`make release` writes in ki-osk-lang-content) or a URL (default: GitHub's
release). `PACKS` names the packs the site serves, `IME_PACKS` the
extension's.

## ChromeOS

In developer mode: `chrome://extensions`, "Load unpacked",
`dist/chromeos`; then the input methods "ki-osk: Pinyin" and the others
in the keyboard settings. A key types what the layout's key in its place
types, fed to its composer; the composition and candidates are
ChromeOS's own. "ki-osk: English with suggestions" offers words for the
app's text. Zhuyin is not offered: its layout is in bopomofo order, not
the Dachen arrangement a physical keyboard needs. The input method is
tested against a stand-in for `chrome.input.ime`, not on a Chromebook.

## Test

```sh
cargo test                        # the module, on the host
bun test test/ime.test.js         # the input method (after build.sh)
test/run-e2e.py                   # the component in headless Firefox (after build.sh)
```

## Licence

MIT (`LICENSE`). The language packs keep their own licences: the
release's `NOTICES.md` is staged with them and shown on the try-it page.
