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
FUNASR = EXTRA / "FunASR-Model-License-v1.1.md"
CC_BY_4 = EXTRA / "CC-BY-4.0.txt"
OPENMDW = EXTRA / "OpenMDW-1.1.txt"
MAC = "aarch64-apple-darwin"
HANDY_SHA256 = "3564e8ec14055ed54f896e8660a62627ea4fc3a1b64f72b798593df00e1f4edc"
QWEN = """Qwen3-ASR-0.6B-Q8_0.gguf — Apache-2.0 (terms below)
Qwen/Qwen3-ASR-0.6B, quantized by handy-computer
https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7
SHA-256: f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8"""
MAC_MODELS: list[tuple[str, Path]] = [
    (
        QWEN,
        APACHE,
    ),
    (
        """Qwen3-ASR-1.7B-Q8_0.gguf — Apache-2.0 (terms below)
Qwen/Qwen3-ASR-1.7B, quantized by handy-computer
https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/tree/92282af1610a2db19d66f2bef1e260f5deca782d
SHA-256: 9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7""",
        APACHE,
    ),
    (
        """SenseVoiceSmall-Q8_0.gguf — FunASR Model Open Source License Agreement v1.1 (terms below)
SenseVoiceSmall by FunAudioLLM / FunASR, Alibaba Group (https://huggingface.co/FunAudioLLM/SenseVoiceSmall), quantized by handy-computer
https://huggingface.co/handy-computer/SenseVoiceSmall-gguf/tree/4a08b8e900b38a977e32eb08d5d0697d6e72ba04
SHA-256: 6c759ee4c9748c9b3f7a5a60ca74f0f7e685fb9d45d1378fce7cfd62f59adf29""",
        FUNASR,
    ),
    (
        """parakeet-tdt-0.6b-v2-Q8_0.gguf — CC-BY-4.0 (terms below)
nvidia/parakeet-tdt-0.6b-v2 by NVIDIA Corporation (https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2), quantized to Q8_0 GGUF by handy-computer
https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/tree/07cee0616125a08ef619729bb47f40ef747e4bc4
SHA-256: f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa""",
        CC_BY_4,
    ),
    (
        """nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf — OpenMDW-1.1 (terms below)
nvidia/nemotron-3.5-asr-streaming-0.6b by NVIDIA Corporation (https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b), quantized by handy-computer
https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/tree/6d44e540bc31b0de1dbe174a3cea87f53a7f22fb
SHA-256: b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c""",
        OPENMDW,
    ),
]
RIME_NOTICES: list[tuple[str, Path]] = [
    ("librime 1.19.2 (BSD-3-Clause)", EXTRA / "librime-BSD-3-Clause.txt"),
    ("leveldb (BSD-3-Clause, statically linked in librime)", EXTRA / "leveldb-BSD-3-Clause.txt"),
    ("yaml-cpp (MIT, statically linked in librime)", EXTRA / "yaml-cpp-MIT.txt"),
    ("marisa-trie (BSD-2-Clause, statically linked in librime)", EXTRA / "marisa-trie-BSD-2-Clause.txt"),
    ("Boost 1.92.0 & utf8cpp (BSL-1.0, used in librime)", EXTRA / "boost-BSL-1.0.txt"),
    ("darts-clone (BSD-3-Clause, used in librime & OpenCC)", EXTRA / "darts-clone-BSD-3-Clause.txt"),
    ("rapidjson (MIT, used in OpenCC inside librime)", EXTRA / "rapidjson-MIT.txt"),
    ("tclap (MIT, used in OpenCC inside librime)", EXTRA / "tclap-MIT.txt"),
    ("X11 keysym headers (MIT/X11, vendored in librime)", EXTRA / "x11-keysym-MIT.txt"),
    ("rime-pinyin-simp 615f87326eb3a03bc529c1e0c63b2f6bd30fa456 & OpenCC (Apache-2.0)", APACHE),
]
DICTIONARY_NOTICES: list[tuple[str, Path]] = [
    (
        "@cspell/dict-software-terms 5.4.16 (MIT, commit 00bbcc0b9370bfca6fbacf899ab7e8bc4ab18e9f)",
        EXTRA / "cspell-software-terms-MIT.txt",
    ),
]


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
        for label, license_path in (*MAC_MODELS, *RIME_NOTICES, *DICTIONARY_NOTICES):
            texts[license_path.read_text(encoding="utf-8")].append(label)
    else:
        texts[APACHE.read_text(encoding="utf-8")].append(QWEN)
        texts[
            "SHA-256: e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b"
        ].append("pinyin_simp.dict.yaml (Apache-2.0)")
        for label, license_path in (*RIME_NOTICES, *DICTIONARY_NOTICES):
            texts[license_path.read_text(encoding="utf-8")].append(label)
    for name, version in sorted(dependencies):
        if name in {"chimein-core", "chimein-ios", "chimein-macos", "chimein-rime"}:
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
        required.extend([
            "Silero VAD v6.2",
            "handy-recorder ",
            "earshot ",
            "hound ",
            "rustfft ",
            "Copyright (c) 2014, RIME Developers",
            "e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b",
        ])
        for label, license_path in (*MAC_MODELS, *RIME_NOTICES, *DICTIONARY_NOTICES):
            required.append(label)
            required.append(license_path.read_text(encoding="utf-8"))
    else:
        required.append(QWEN)
        required.append("Copyright (c) 2014, RIME Developers")
        required.append("e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b")
        for label, license_path in (*RIME_NOTICES, *DICTIONARY_NOTICES):
            required.append(label)
            required.append(license_path.read_text(encoding="utf-8"))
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
