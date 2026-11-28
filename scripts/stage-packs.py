#!/usr/bin/env python3
"""Stage the language packs a page serves, as the release serves them.

The keyboard fetches each pack from the page's own origin (a browser
cannot fetch GitHub's release downloads from another site), as the release
publishes it, its files in one gzipped archive (pack.<id>.tar.gz), and
checks it against the release's index, and each file in it against the
pack's manifest, before it keeps them. This copies those archives, and the
release's licence notices, from a copy of the release (a directory, what
`make release` writes in ki-osk-lang-content) or from its URL, checking
each against the index here too, and lists the packs it staged in
served.json.

    stage-packs.py --lock ../ki-osk/lang.lock --packs "en de" --out dist/site/packs \
        [--release DIR|URL]
"""
import argparse
import hashlib
import json
import pathlib
import sys
import urllib.request

UPSTREAM = "https://github.com/jjtc/ki-osk-lang-content/releases/download"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--lock", required=True, help="the release's index (ki-osk's lang.lock)")
    ap.add_argument("--packs", required=True, help="pack ids, space-separated, or all")
    ap.add_argument("--out", required=True)
    ap.add_argument("--release", default="", help="a directory or URL holding the release's assets")
    args = ap.parse_args()

    index = json.loads(pathlib.Path(args.lock).read_text())
    packs = {p["id"]: p for p in index["packs"]}
    wanted = list(packs) if args.packs.strip() == "all" else args.packs.split()
    missing = [p for p in wanted if p not in packs]
    if missing:
        print(f"stage-packs: release {index['version']} has no pack {', '.join(missing)}", file=sys.stderr)
        return 1
    assets = {}
    for pid in wanted:
        d = index["assets"][pid]
        assets[d["asset"]] = d
    assets[index["notices"]["asset"]] = index["notices"]

    release = args.release or f"{UPSTREAM}/v{index['version']}/"
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    for name, d in sorted(assets.items()):
        if release.startswith(("http://", "https://")):
            with urllib.request.urlopen(release.rstrip("/") + "/" + name) as r:
                data = r.read()
        else:
            data = (pathlib.Path(release) / name).read_bytes()
        got = hashlib.sha256(data).hexdigest()
        if len(data) != d["size"] or got != d["sha256"]:
            print(f"stage-packs: {name} is not the asset release {index['version']} names", file=sys.stderr)
            return 1
        (out / name).write_bytes(data)
    # Which packs the site serves: the try-it page offers their layouts.
    (out / "served.json").write_text(json.dumps(wanted) + "\n")
    print(f"stage-packs: {len(wanted)} packs, {len(assets)} assets, release {index['version']} -> {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
