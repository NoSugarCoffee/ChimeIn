import hashlib
import re
import runpy
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = Path("apps/macos/src")
NOTICES = runpy.run_path(str(ROOT / "scripts/bundle-notices.py"))
ADAPTED = {
    "engine_supervisor/supervisor.rs",
    "audio_toolkit/audio/sink.rs",
    "audio_toolkit/audio/sink/tests.rs",
    "audio_toolkit/vad/silero.rs",
}


class Notices(unittest.TestCase):
    def test_mac_crate_uses_plain_apache_terms_without_nsh_copyright(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (license_file,) = NOTICES["licenses"]("mac", "0.1.1", Path(tmp))
            self.assertEqual(hashlib.sha256(license_file.read_bytes()).hexdigest(),
                             "a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2")

    def test_unlicensed_archive_stops_packaging(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(ValueError, "No license files for example"):
                NOTICES["licenses"]("example", "1.0.0", Path(tmp))

    def test_ios_notice_matches_bundled_weights(self) -> None:
        package = (ROOT / "apps/ios/package.sh").read_text()
        qwen = NOTICES["QWEN"]
        self.assertIn(qwen.split()[0], package)
        self.assertIn(qwen.split("/tree/")[1].splitlines()[0], package)
        self.assertIn(qwen.split("SHA-256: ")[1], package)
        self.assertIn('bundle-notices.py "$target" "$app/Notices.txt"', package)

    def test_macos_catalog_notices_cover_all_five_curated_models(self) -> None:
        registry = (ROOT / "crates/chimein-core/src/registry.rs").read_text(encoding="utf-8")
        notices_md = (ROOT / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")

        catalog_match = re.search(
            r"pub const V1_CATALOG:\s*&\[ModelDescriptor\]\s*=\s*&\[(?P<body>.*?)\n\];",
            registry,
            re.DOTALL,
        )
        self.assertIsNotNone(catalog_match, "Could not locate V1_CATALOG in registry.rs")
        blocks = re.findall(
            r"ModelDescriptor\s*\{(.*?)\n    \},",
            catalog_match.group("body"),
            re.DOTALL,
        )
        self.assertEqual(len(blocks), 5)

        def field(block: str, name: str) -> str:
            m = re.search(rf'\b{name}:\s*"([^"]+)"', block)
            self.assertIsNotNone(m, f"Missing {name} in ModelDescriptor block")
            return m.group(1)

        registry_tuples = {
            (
                field(block, "repository"),
                field(block, "revision"),
                field(block, "filename"),
                field(block, "sha256"),
            )
            for block in blocks
        }
        self.assertEqual(len(registry_tuples), 5)

        mac_models = NOTICES["MAC_MODELS"]
        self.assertEqual(len(mac_models), 5)
        notice_tuples = set()
        for label, license_path in mac_models:
            filename = label.split()[0]
            url_match = re.search(r"https://huggingface\.co/([^/\s]+/[^/\s]+)/tree/([0-9a-f]+)", label)
            self.assertIsNotNone(url_match, f"Missing HuggingFace tree URL in notice: {label}")
            repository, revision = url_match.group(1), url_match.group(2)
            digest_match = re.search(r"SHA-256:\s*([0-9a-f]{64})", label)
            self.assertIsNotNone(digest_match, f"Missing SHA-256 in notice: {label}")
            digest = digest_match.group(1)
            notice_tuples.add((repository, revision, filename, digest))
            self.assertIn(f"https://huggingface.co/{repository}/tree/{revision}", notices_md)
            self.assertTrue(license_path.is_file(), f"Missing license file {license_path}")
            self.assertTrue(license_path.read_text(encoding="utf-8").strip())

        self.assertEqual(notice_tuples, registry_tuples)
        self.assertIn("SenseVoiceSmall by FunAudioLLM / FunASR, Alibaba Group", notices_md)
        self.assertIn("FunASR Model Open Source License Agreement v1.1", notices_md)
        self.assertIn("Parakeet TDT 0.6B v2", notices_md)
        self.assertIn("CC-BY-4.0", notices_md)
        self.assertIn("Qwen3-ASR 1.7B", notices_md)
        self.assertIn("OpenMDW-1.1", notices_md)

    def test_resync_keeps_attribution_and_local_changes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            script = root / "scripts/sync-handy-upstream.sh"
            script.parent.mkdir()
            shutil.copy(ROOT / "scripts" / script.name, script)
            notices = root / "THIRD_PARTY_NOTICES.md"
            shutil.copy(ROOT / notices.name, notices)
            upstream = root / "Handy/src-tauri/src"
            upstream.mkdir(parents=True)
            (root / "Handy/LICENSE").write_text(notices.read_text().split("```text\n")[1].split("```")[0])
            shutil.copytree(ROOT / SRC, root / SRC)
            files = ["memory.rs", "audio_toolkit/constants.rs", "audio_toolkit/cpu_engine.rs",
                     "audio_toolkit/audio/utils.rs", "audio_toolkit/audio/visualizer.rs",
                     "audio_toolkit/audio/sink.rs", "audio_toolkit/audio/sink/tests.rs"]
            for folder in ["engine_supervisor", "audio_toolkit/vad"]:
                files.extend(str(f.relative_to(root / SRC)) for f in (root / SRC / folder).glob("*.rs"))
            self.assertEqual(len(files), 15)
            for name in files:
                (upstream / name).parent.mkdir(parents=True, exist_ok=True)
                (upstream / name).write_text("// upstream body\n")
            local = {name: (root / SRC / name).read_bytes() for name in ADAPTED}
            for _ in range(2):
                subprocess.run(["bash", script, root / "Handy"], check=True)
                for name in files:
                    action = "Adapted" if name in ADAPTED else "Imported"
                    header = (f"// {action} from cjpais/Handy: src-tauri/src/{name}\n"
                              "// Copyright (c) 2025 CJ Pais\n// SPDX-License-Identifier: MIT\n\n")
                    self.assertTrue((ROOT / SRC / name).read_text().startswith(header), name)
                    expected = local.get(name, (header + "// upstream body\n").encode())
                    self.assertEqual((root / SRC / name).read_bytes(), expected, name)
            (root / "Handy/LICENSE").write_text("Changed upstream terms\n")
            result = subprocess.run(["bash", script, root / "Handy"], capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"Handy license differs", result.stderr)


if __name__ == "__main__":
    unittest.main()
