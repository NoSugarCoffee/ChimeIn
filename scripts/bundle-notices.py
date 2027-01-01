"""Assemble offline notices from the locked Cargo build, before code signing."""

import argparse
import hashlib
import json
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXTRA = ROOT / "docs/upstream/licenses"
APACHE = EXTRA / "Apache-2.0.txt"
MAC = "aarch64-apple-darwin"
HANDY_SHA256 = "3564e8ec14055ed54f896e8660a62627ea4fc3a1b64f72b798593df00e1f4edc"
QWEN = """Qwen3-ASR-0.6B-Q8_0.gguf — Apache-2.0 (terms below)
Qwen/Qwen3-ASR-0.6B, quantized by handy-computer
https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7
SHA-256: f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8"""


def cargo(*args: str) -> str:
    return subprocess.check_output(["cargo", *args, "--offline", "--locked"], text=True)


def licenses(name: str, version: str, directory: Path) -> list[Path]:
    # These registry archives omit the workspace license. Sources and pins:
    # docs/upstream/HANDY_LEDGER.md.
    if name.startswith("nsh-"):
        return [Path("vendor/nsh/LICENSE-APACHE")]
    if (name, version) == ("mac", "0.1.1"):
        return [APACHE]
    if name in {"rust-i18n-support", "rust-i18n-macro"}:
        return [directory.parent / f"rust-i18n-{version}/LICENSE"]
    if name in {"block2", "dispatch2", "objc2"} or name.startswith("objc2-"):
        return [EXTRA / "objc2-LICENSE.md", EXTRA / "objc2-MIT.txt"]
    if (EXTRA / f"{name}-{version}.txt").is_file():
        return [EXTRA / f"{name}-{version}.txt"]

    prefixes = ("license", "unlicense", "copying", "copyright", "notice")
    files = [f for f in directory.iterdir() if f.is_file() and f.name.lower().startswith(prefixes)]
    if name == "visibility":
        files.remove(directory / "LICENSE")  # Placeholder; the three LICENSE-* files contain the terms.
    if name == "granit-parser":
        files.extend((directory / ".licenses").iterdir())
    if name == "transcribe-cpp-sys":
        files.append(directory / "THIRD-PARTY-LICENSES.md")
    if not files:
        raise ValueError(f"No license files for {name} {version}; review its upstream license")
    return sorted(files)


def assemble(target: str) -> str:
    # Metadata locates the sources; tree excludes dev/build-only and other-platform crates.
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    tree = cargo("tree", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}")
    dependencies = {(name, version[1:]) for name, version, *_ in map(str.split, tree.splitlines())}
    texts: dict[str, list[str]] = defaultdict(list)
    sections: list[str] = []
    if target == MAC:
        sections.append((ROOT / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8"))
    else:
        texts[APACHE.read_text(encoding="utf-8")].append(QWEN)
    for name, version in sorted(dependencies):
        if name in {"chimein-core", "chimein-ios", "chimein-macos"}:
            continue
        package = packages[name, version]
        directory = Path(package["manifest_path"]).parent
        label = f"{name} {version} ({package['license']})"
        if (name, version) == ("mac", "0.1.1"):
            label += " — Jonathan Reem"
        for path in licenses(name, version, directory):
            text = path.read_text(encoding="utf-8")
            if not text.strip():
                raise ValueError(f"Empty license for {label}: {path.name}")
            texts[text].append(f"{label}: {path.name}")
    for text, labels in texts.items():
        sections.append("\n".join(labels) + "\n\n" + text)
    return "\n\n---\n\n".join(sections) + "\n"


def verify(text: str, target: str) -> None:
    # Downloaded DMGs can be checked without a Cargo registry or NSH checkout.
    required = ["Copyright 2026 Longbridge", APACHE.read_text(encoding="utf-8"),
                "Copyright (c) 2026 The transcribe.cpp authors", "## ggml", "## miniz",
                "Copyright (c) 2020-present Silero Team", "Copyright 2026 Mads Marquart"]
    if target == MAC:
        handy = text.partition("```text\n")[2].partition("```")[0]
        if hashlib.sha256(handy.encode()).hexdigest() != HANDY_SHA256:
            raise ValueError("Missing or changed Handy MIT license")
        required.extend(["Silero VAD v6.2", "handy-recorder ", "earshot ", "hound ", "rustfft "])
    else:
        required.append(QWEN)
    for marker in required:
        if marker not in text:
            raise ValueError(f"Missing third-party notice: {marker.splitlines()[0].strip()}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=[MAC, "aarch64-apple-ios", "aarch64-apple-ios-sim"])
    parser.add_argument("path", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if not args.check:
        args.path.write_text(assemble(args.target), encoding="utf-8")
    verify(args.path.read_text(encoding="utf-8"), args.target)
    print(f"Verified third-party notices: {args.path}")
