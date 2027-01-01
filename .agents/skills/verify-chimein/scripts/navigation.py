"""Guest-only English navigation smoke. Never type, start capture or authorize."""
import argparse
import json
import os
import subprocess
import time
from pathlib import Path

HELPER = Path(__file__).with_name("verify-chimein.sh")
DRIVER = os.getenv("CUA_DRIVER_BIN", "/Applications/CuaDriver.app/Contents/MacOS/cua-driver")
ROUTE = [
    ("U003", "Writing", "Add Connection"),
    ("U004", "Dictionary", "Add Term"),
    ("U005", "Models", "Use Model"),
    ("U006", "Privacy", "Recheck Permissions"),
    ("U002", "Dictation", "Start Dictation"),
    ("U007", "Privacy and Cloud Consent", "Clear Drafts"),
]


def button(state, name):
    matches = [e for e in state["elements"] if e.get("role") == "AXButton"
               and (e.get("label") or e.get("title")) == name]
    if len(matches) != 1 or matches[0].get("enabled") is False:
        raise ValueError(f"expected one enabled AXButton {name!r}, got {len(matches)}")
    return matches[0]["element_token"]


def drive(call, target, out, capture):
    def observe(name):
        state = call("get_window_state", dict(**target, tree_format="elements",
                                              max_elements=300, include_screenshot=False))
        (folder / f"{name}.ax.json").write_text(json.dumps(state, ensure_ascii=False))
        return state

    for key, name, expected in ROUTE:
        folder = out / key
        folder.mkdir()
        capture(folder / "before.png")
        state = observe("before")
        token = button(state, name)
        if any((e.get("label") or e.get("title")) == expected for e in state["elements"]):
            raise ValueError(f"{key}: destination already visible")
        request = {"target": dict(kind="window", **target), "element_token": token}
        (folder / "action.json").write_text(json.dumps(request))
        call("click", request)
        for i in range(10):
            time.sleep(0.2)
            try:
                button(observe("after"), expected)
                break
            except ValueError:
                if i == 9:
                    raise
        capture(folder / "after.png")
        print(f"{key} AX transition to {expected} observed. Inspect screenshots and case assertions.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--disposable-guest", required=True, action="store_true")
    run = parser.parse_args().run.resolve()
    if not run.name.startswith("chimein-verify-") or run.parent != Path("/tmp").resolve():
        parser.error("expected /tmp/chimein-verify-*")
    status = subprocess.check_output([HELPER, "doctor", run], text=True)
    info = dict(line.split("=", 1) for line in status.splitlines() if "=" in line)
    target = {"pid": int(info["PID"]), "window_id": int(info["WINDOW_ID"])}

    def call(tool, args):
        raw = subprocess.check_output([DRIVER, "call", tool, json.dumps(dict(args, session=info["SESSION"]))])
        response = json.loads(raw)
        if response.get("error") or response.get("isError"):
            raise RuntimeError(f"{tool} failed")
        return response.get("result", response)

    def capture(path):
        subprocess.run([HELPER, "capture", run, info["WINDOW_ID"], path], check=True)

    drive(call, target, run / "artifacts", capture)


if __name__ == "__main__":
    main()
