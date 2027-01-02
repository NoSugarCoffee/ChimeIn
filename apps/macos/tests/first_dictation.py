"""Run against a freshly packaged ChimeIn with Qwen cached and cua-driver ready."""

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[3]
VERIFY = ROOT / ".agents/skills/verify-chimein/scripts/verify-chimein.sh"


def verify(command, run, *args):
    return subprocess.check_output(
        [VERIFY, command, run, *args], text=True, env={**os.environ, "CHIMEIN_LANG": "en"}
    )


def main():
    run = Path(tempfile.mkdtemp(prefix="chimein-verify-first-", dir="/tmp"))
    print(run, flush=True)
    try:
        verify("launch", run)
        info = dict(
            line.split("=", 1)
            for line in verify("doctor", run).splitlines()
            if "=" in line
        )
        target = {"pid": int(info["PID"]), "window_id": int(info["WINDOW_ID"])}
        prefs = run / "data/preferences.json"

        def call(tool, **args):
            payload = json.dumps({"session": info["SESSION"], **args})
            result = json.loads(subprocess.check_output(["cua-driver", "call", tool, payload]))
            return result.get("result", result)

        def wait_for(label, timeout=5):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                state = call("get_window_state", **target, include_screenshot=False, max_elements=150)
                if label in state["tree_markdown"]:
                    return state
                time.sleep(0.2)
            raise AssertionError(f"Missing {label} in {state['tree_markdown']}")

        def press(prefix):
            label = f"AXButton ({prefix}"
            state = wait_for(label)
            line = next(line for line in state["tree_markdown"].splitlines() if label in line)
            index = re.search(r"\[(\d+)\]", line)[1]
            token = f"{state['snapshot_id']}:{index}"
            result = call(
                "run_steps",
                steps=[{"tool": "click", "args": {**target, "element_token": token}}],
                observe={**target, "include_screenshot": False},
            )
            assert result["executed"] == 1 and result.get("failed_step") is None, result

        home = wait_for('AXComboBox = "Qwen3-ASR 0.6B" (Speech model)')["tree_markdown"]
        assert 'AXStaticText = "Ready"' in home
        version = verify("cli", run, "--version").strip().removeprefix("ChimeIn ")
        assert home.count(f'AXStaticText = "v{version}"') == 1
        assert "Privacy and Cloud Consent" not in home
        assert "Milestone" not in home
        assert "Writing tools" not in home and "Smart Organization Off" not in home and "Sample transcript" not in home
        assert "Shortcuts & Microphone" in home and "Speech Recognition" in home and "Test & Cross-App" in home
        assert home.index("Push to talk:") < home.index("Hands-free dictation:") < home.index("(Microphone)")
        assert home.index("(Microphone)") < home.index("(Speech model)") < home.index("AXCheckBox (Live Preview)")
        assert "AXCheckBox (Live Preview)" in home
        assert "AXButton (Start Dictation)" not in home
        assert home.index("AXCheckBox (Live Preview)") < home.index("Test & Cross-App") < home.index("Try dictation")
        assert home.index("Try dictation") < home.index("AXButton (Start)") < home.index("AXButton (Cross-App Setup)")
        assert home.index("AXButton (Start)") < home.index("AXButton (Play Sample)")
        assert "AXButton (Practice)" in home and "AXButton (Finish Setup)" in home
        assert "Tidy up (optional)" not in home and "API key" not in home
        initial = json.loads(prefs.read_text())
        assert initial["onboarding_in_progress"] and not initial["onboarding_completed"]
        assert initial["qwen_live_preview"] is True
        assert initial["live_preview"] is False
        assert not any(initial["privacy_consent"].values())
        assert not any(v for v in initial["writing"].values() if isinstance(v, bool))
        press("Smart Organization)")
        writing = wait_for("Text Engine")["tree_markdown"]
        assert "Local example" not in writing and "Dictionary still applies" not in writing
        assert "Local rules only" in writing and "AXButton (Add Text Model →)" in writing
        assert "Formatting & Translation" in writing
        assert "AXCheckBox (Smart Organization)" in writing
        assert "AXCheckBox (English Proofreading)" in writing
        assert "AXCheckBox (Translate on request)" in writing
        assert 'AXComboBox = "English" (Target language)' in writing
        assert "AXButton (Configure text model for English Proofreading)" in writing
        assert "AXButton (Configure text model for Translate on request)" in writing
        assert "Cloud text consent · Off by default" not in writing
        assert "AXCheckBox (Cloud consent:" not in writing
        assert "Audio always stays on this Mac." in writing
        assert "AXButton (Add Connection)" not in writing
        press("Add Text Model →)")
        models_tree = wait_for("Speech Models · On this Mac")["tree_markdown"]
        assert "Speech Models · Available to download" in models_tree
        assert "Text Models · Cloud BYOK" in models_tree
        assert "Ollama" not in models_tree
        assert "AXButton (Add Connection)" in models_tree
        for needle in (
            "Qwen3-ASR 0.6B",
            "Qwen3-ASR 1.7B",
            "SenseVoice Small",
            "Parakeet TDT 0.6B v2",
            "Nemotron 3.5 Streaming 0.6B",
            "850 MB",
            "2.19 GB",
            "253 MB",
            "730 MB",
            "751 MB",
            "Quality",
            "Speed",
            "Live Preview",
        ):
            assert needle in models_tree, f"Missing {needle!r} in Models tab:\n{models_tree}"
        assert "No Live Preview" not in models_tree
        press("Voice Input)")
        wait_for("Play Sample")
        press("Dictionary)")
        wait_for("Add Term")
        press("Permissions & Privacy)")
        privacy = wait_for("Recheck Permissions")["tree_markdown"]
        assert privacy.index("System permissions") < privacy.index("Recheck Permissions")
        assert "Local-first boundary" in privacy and "Audio stays on this Mac" in privacy
        assert "Your personal dictionary stays local" in privacy
        assert "Cloud text authorization overview" in privacy
        assert "AXButton (Open Smart Organization)" in privacy
        assert "AXButton (Revoke All Cloud Authorizations)" in privacy
        assert "Temporary content" not in privacy and "Clear Drafts" not in privacy
        press("Voice Input)")
        press("Play Sample)")
        result = wait_for("Sample transcript (60 s)", 30)["tree_markdown"]
        assert "Lisa" in result and "API" in result
        assert "AXButton (Copy)" in result and "AXButton (Dismiss)" in result
        assert json.loads(prefs.read_text()) == initial
        assert not (run / "data/connections.json").exists()
        (run / "artifacts/first-dictation.ax.txt").write_text(result)
        press("Finish Setup)")
        daily = wait_for("AXButton (Show Help)")["tree_markdown"]
        assert "Try dictation" in daily and daily.count("AXButton (Start)") == 1
        assert "AXButton (Practice)" not in daily and "AXButton (Play Sample)" not in daily
        completed = dict(initial, onboarding_completed=True)
        del completed["onboarding_in_progress"]
        assert json.loads(prefs.read_text()) == completed
        press("Show Help)")
        help_view = wait_for("AXButton (Practice)")["tree_markdown"]
        assert help_view.count("AXButton (Practice)") == 1
        press("Hide Help)")
        assert "AXButton (Practice)" not in wait_for("AXButton (Show Help)")["tree_markdown"]
        assert json.loads(prefs.read_text()) == completed
        (run / "artifacts/daily-dictation.ax.txt").write_text(daily)
        print("First dictation and setup completion passed")
    finally:
        verify("cleanup", run)


if __name__ == "__main__":
    main()
