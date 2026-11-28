#!/usr/bin/env python3
"""The keyboard in a browser, end to end: serve dist/site (./build.sh) with
the test page (test/e2e.html) beside it, open it in headless Firefox, and
report what it posts back.

    test/run-e2e.py            # FIREFOX=/usr/bin/firefox TIMEOUT=90
"""
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading

HERE = pathlib.Path(__file__).resolve().parent
SITE = HERE.parent / "dist" / "site"
RESULT: dict = {}
DONE = threading.Event()


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(SITE), **kwargs)

    def do_POST(self):
        if self.path != "/result":
            self.send_error(404)
            return
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        RESULT.update(json.loads(body))
        self.send_response(204)
        self.end_headers()
        DONE.set()

    def log_message(self, *args):
        pass


def main() -> int:
    if not (SITE / "ki-osk.js").is_file():
        print("run-e2e: no dist/site: ./build.sh first", file=sys.stderr)
        return 2
    shutil.copytree(HERE, SITE / "test", dirs_exist_ok=True, ignore=shutil.ignore_patterns("*.py", "*.test.js"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_address[1]}/test/e2e.html"
    firefox = os.environ.get("FIREFOX", "firefox")
    timeout = float(os.environ.get("TIMEOUT", "90"))
    with tempfile.TemporaryDirectory(prefix="ki-osk-firefox-") as profile:
        pathlib.Path(profile, "user.js").write_text(
            "\n".join(
                f'user_pref("{k}", {v});'
                for k, v in {
                    "browser.shell.checkDefaultBrowser": "false",
                    "browser.startup.homepage_override.mstone": '"ignore"',
                    "browser.aboutwelcome.enabled": "false",
                    "datareporting.policy.dataSubmissionEnabled": "false",
                    "toolkit.telemetry.reportingpolicy.firstRun": "false",
                }.items()
            )
            + "\n"
        )
        log = pathlib.Path(profile, "firefox.log")
        with log.open("w") as out:
            # HOME is the profile too: Firefox run as root (a CI
            # container) refuses a HOME another user owns.
            proc = subprocess.Popen(
                [firefox, "--headless", "--no-remote", "--profile", profile, url],
                stdout=out,
                stderr=subprocess.STDOUT,
                env={**os.environ, "MOZ_HEADLESS": "1", "HOME": profile},
            )
            try:
                done = DONE.wait(timeout)
            finally:
                proc.terminate()
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    proc.kill()
        server.shutdown()
        if not done:
            print(f"run-e2e: no result in {timeout:.0f} s; Firefox said:\n{log.read_text()[-3000:]}", file=sys.stderr)
            return 1
    failed = 0
    for r in RESULT.get("results", []):
        mark = "ok  " if r["ok"] else "FAIL"
        failed += not r["ok"]
        detail = "" if r["ok"] else f": got {r['got']!r}, want {r['want']!r}"
        print(f"{mark} {r['name']}{detail}")
    if RESULT.get("error"):
        print(f"FAIL the test stopped: {RESULT['error']}")
        failed += 1
    passed = len(RESULT.get("results", [])) - sum(not r["ok"] for r in RESULT.get("results", []))
    print(f"{'PASS' if failed == 0 else 'FAILED'}: {passed} checks passed, {failed} failed")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
