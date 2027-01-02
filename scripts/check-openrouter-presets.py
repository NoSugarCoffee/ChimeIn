#!/usr/bin/env python3
"""Verify curated OpenRouter preset model IDs against the live OpenRouter catalog.

Manual/developer verification script (not run in offline CI):
    python3 scripts/check-openrouter-presets.py

Optionally validate against a local `/api/v1/models` JSON snapshot:
    python3 scripts/check-openrouter-presets.py --catalog-file /path/to/models.json
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
CONNECTIONS_RS = ROOT / "crates" / "chimein-core" / "src" / "connections.rs"
OPENROUTER_MODELS_URL = "https://openrouter.ai/api/v1/models"


def extract_openrouter_models(source: str) -> tuple[str, list[str]]:
    default_fn = re.search(
        r"pub fn default_model\(self\) -> &'static str \{(?P<body>.*?)\n    \}",
        source,
        re.DOTALL,
    )
    if not default_fn:
        raise ValueError("Could not find ProviderPreset::default_model in connections.rs")
    default_match = re.search(
        r'Self::OpenRouter\s*=>\s*"([^"]+)"',
        default_fn.group("body"),
    )
    if not default_match:
        raise ValueError("Could not find Self::OpenRouter default model in connections.rs")
    default_model = default_match.group(1)

    rec_fn = re.search(
        r"pub fn recommended_models\(self\) -> &'static \[&'static str\] \{(?P<body>.*?)\n    \}",
        source,
        re.DOTALL,
    )
    if not rec_fn:
        raise ValueError("Could not find ProviderPreset::recommended_models in connections.rs")
    rec_match = re.search(
        r"Self::OpenRouter\s*=>\s*&\[(?P<items>.*?)\]",
        rec_fn.group("body"),
        re.DOTALL,
    )
    if not rec_match:
        raise ValueError("Could not find Self::OpenRouter recommended_models in connections.rs")
    recommended = re.findall(r'"([^"]+)"', rec_match.group("items"))
    if not recommended:
        raise ValueError("OpenRouter recommended_models list is empty")
    return default_model, recommended


def load_catalog(catalog_file: str | None) -> dict[str, dict]:
    if catalog_file:
        payload = json.loads(pathlib.Path(catalog_file).read_text(encoding="utf-8"))
    else:
        req = urllib.request.Request(
            OPENROUTER_MODELS_URL,
            headers={"User-Agent": "ChimeIn-Preset-Check/1.0"},
        )
        with urllib.request.urlopen(req, timeout=20) as resp:
            payload = json.load(resp)
    models = payload.get("data")
    if not isinstance(models, list):
        raise ValueError("Unexpected OpenRouter catalog response: missing 'data' list")
    return {
        entry["id"]: entry
        for entry in models
        if isinstance(entry, dict) and isinstance(entry.get("id"), str)
    }


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Verify OpenRouter preset model IDs in connections.rs against OpenRouter's live catalog."
    )
    parser.add_argument(
        "--catalog-file",
        help="Optional local JSON file matching https://openrouter.ai/api/v1/models for offline checks.",
    )
    args = parser.parse_args()

    source = CONNECTIONS_RS.read_text(encoding="utf-8")
    default_model, recommended = extract_openrouter_models(source)

    errors: list[str] = []
    if default_model not in recommended:
        errors.append(
            f"default_model {default_model!r} is not listed in recommended_models {recommended!r}"
        )

    catalog = load_catalog(args.catalog_file)
    all_models = list(dict.fromkeys([default_model, *recommended]))

    for model_id in all_models:
        entry = catalog.get(model_id)
        if entry is None:
            errors.append(f"MISSING from OpenRouter catalog: {model_id}")
            continue
        supported = entry.get("supported_parameters")
        if isinstance(supported, list) and "temperature" not in supported:
            errors.append(
                f"UNSUPPORTED parameter 'temperature' on OpenRouter model: {model_id}"
            )
        else:
            print(f"OK   {model_id}")

    if errors:
        for err in errors:
            print(f"FAIL {err}", file=sys.stderr)
        return 1

    print(
        f"PASS: all {len(all_models)} OpenRouter preset models are live and compatible "
        f"(default: {default_model})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
