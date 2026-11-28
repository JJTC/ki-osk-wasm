#!/usr/bin/env bash
# Build ki-osk for the browser into dist/: the module (the engine built
# for wasm32, its JavaScript side written by wasm-bindgen), the keyboard
# component a web page embeds, the try-it page, the ChromeOS input method,
# and the language packs they serve, as the release lang.lock pins them.
#
#   ./build.sh            # dist/site: the component and the try-it page
#                         # dist/chromeos: the extension, unpacked
#
# Env:
#   KI_OSK_DIR        the ki-osk checkout (../ki-osk): its engine, and its
#                     pin of the language data (lang.lock)
#   LANG_RELEASE      where that release's assets are: a directory (what
#                     `make release` writes in ki-osk-lang-content) or a URL;
#                     GitHub's release by default
#   PACKS             the packs the site serves (the try-it page's: "en de
#                     fr es pt th zh-Hans ja ko emoji rules")
#   IME_PACKS         the packs the ChromeOS extension carries ("en
#                     zh-Hans yue ja ko rules")
#   CARGO_TARGET_DIR  where cargo builds (target)
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
KI_OSK_DIR=${KI_OSK_DIR:-$HERE/../ki-osk}
PACKS=${PACKS:-en de fr es pt th hi hi-Latn zh-Hans ja ko emoji rules}
IME_PACKS=${IME_PACKS:-en hi zh-Hans yue ja ko rules}
TARGET=${CARGO_TARGET_DIR:-$HERE/target}
DIST=$HERE/dist
# The wasm-bindgen crate's version (Cargo.toml), which its CLI must match.
BINDGEN=0.2.125

log() { printf '\033[1;34m[wasm]\033[0m %s\n' "$*"; }
fail() { printf '\033[1;31m[wasm]\033[0m %s\n' "$*" >&2; exit 1; }

command -v wasm-bindgen >/dev/null ||
	fail "no wasm-bindgen: cargo install wasm-bindgen-cli --version $BINDGEN"
have=$(wasm-bindgen --version | awk '{print $2}')
[ "$have" = "$BINDGEN" ] ||
	fail "wasm-bindgen $have, the crate's is $BINDGEN: cargo install wasm-bindgen-cli --version $BINDGEN"
[ -f "$KI_OSK_DIR/lang.lock" ] || fail "no lang.lock in $KI_OSK_DIR"

# 1. The module.
log "module: cargo build --target wasm32-unknown-unknown"
(cd "$HERE" && cargo build --quiet --release --target wasm32-unknown-unknown)
rm -rf "${DIST:?}"
mkdir -p "$DIST/pkg"
wasm-bindgen --target web --no-typescript --out-dir "$DIST/pkg" \
	"$TARGET/wasm32-unknown-unknown/release/ki_osk_wasm.wasm"
if command -v wasm-opt >/dev/null; then
	wasm-opt -Os --enable-bulk-memory --enable-nontrapping-float-to-int \
		-o "$DIST/pkg/ki_osk_wasm_bg.wasm" "$DIST/pkg/ki_osk_wasm_bg.wasm"
fi
log "module: $(du -h "$DIST/pkg/ki_osk_wasm_bg.wasm" | cut -f1)"

# 2. The site: the component, the try-it page, the packs it serves.
mkdir -p "$DIST/site"
cp -r "$DIST/pkg" "$DIST/site/pkg"
cp "$HERE"/web/ki-osk.js "$HERE"/web/ki-osk.css "$DIST/site/"
cp "$HERE"/site/* "$DIST/site/"
cp "$KI_OSK_DIR/lang.lock" "$DIST/site/release.json"
python3 -I "$HERE/scripts/stage-packs.py" --lock "$KI_OSK_DIR/lang.lock" \
	--release "${LANG_RELEASE:-}" --packs "$PACKS" --out "$DIST/site/packs"

# 3. The ChromeOS input method: the extension, with the module, the
# component's engine glue and its packs inside it.
mkdir -p "$DIST/chromeos"
cp -r "$DIST/pkg" "$DIST/chromeos/pkg"
cp "$HERE"/chromeos/* "$DIST/chromeos/"
cp "$KI_OSK_DIR/lang.lock" "$DIST/chromeos/release.json"
python3 -I "$HERE/scripts/stage-packs.py" --lock "$KI_OSK_DIR/lang.lock" \
	--release "${LANG_RELEASE:-}" --packs "$IME_PACKS" --out "$DIST/chromeos/packs"
rm -rf "${DIST:?}/pkg"

log "built: $DIST/site (serve it: python3 -m http.server -d dist/site), $DIST/chromeos"
