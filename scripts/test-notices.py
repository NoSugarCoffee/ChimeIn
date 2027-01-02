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
    "audio_toolkit/audio/utils.rs",
    "audio_toolkit/vad/mod.rs",
    "audio_toolkit/vad/silero.rs",
    "audio_toolkit/vad/smoothed.rs",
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
        registry = (ROOT / "crates/chimein-core/src/registry.rs").read_text(encoding="utf-8")
        qwen = NOTICES["QWEN"]
        self.assertNotIn('cp -cL "$source_model"', package)
        self.assertIn(qwen.split("SHA-256: ")[1], registry)
        self.assertIn("e4e16599b900eb0cb36e524514756bb92eb092b7", registry)
        self.assertIn('bundle-notices.py "$target" "$app/Notices.txt"', package)
        self.assertIn("pinyin_simp.dict.yaml", package)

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
            self.assertEqual(len(files), 14)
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

    def test_bundled_rime_data_is_apache_and_mit_only(self) -> None:
        data_dir = ROOT / "crates/chimein-rime/data"
        actual_files = sorted(p.name for p in data_dir.iterdir() if p.is_file())
        self.assertEqual(
            actual_files,
            ["chimein_pinyin.schema.yaml", "default.yaml", "pinyin_simp.dict.yaml"],
        )
        dict_sha = hashlib.sha256((data_dir / "pinyin_simp.dict.yaml").read_bytes()).hexdigest()
        self.assertEqual(
            dict_sha,
            "e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b",
        )
        for name in ("default.yaml", "chimein_pinyin.schema.yaml"):
            text = (data_dir / name).read_text(encoding="utf-8")
            for forbidden in ("rime_ice", "rime-ice", "essay", "stroke", "luna_pinyin", "symbols", "GPL", "LGPL"):
                self.assertNotIn(forbidden, text, f"Forbidden copyleft/preset ref `{forbidden}` in {name}")

        prepare = (ROOT / "scripts/prepare-librime.sh").read_text(encoding="utf-8")
        self.assertIn("5d31e4a2f9d93410e0a63e6f5787104446b08225c08693e2c66ec93e78a64bd4", prepare)
        self.assertNotIn("rime-plugins", prepare)

        notices = (ROOT / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
        self.assertIn("Copyright (c) 2014, RIME Developers", notices)
        self.assertIn(dict_sha, notices)
        expected_licenses = {
            "librime-BSD-3-Clause.txt": "f67d27a6d2d586fcfed4b4c886a83747095396a39b6641e18e855086be2ec400",
            "leveldb-BSD-3-Clause.txt": "ccc19f1da0798ed666609b65a5b44dd8b3abe6fc08b9c0592eb76e82e174db19",
            "yaml-cpp-MIT.txt": "aa6fcc27be034e41e21dd832f9175bfe694a48491d9e14ff0fa278e19ad14f1b",
            "marisa-trie-BSD-2-Clause.txt": "c1711e4778aa88e0d2a61b080b9006c99e58982a2a7de5ea7fae84f3d1388d2a",
            "boost-BSL-1.0.txt": "c9bff75738922193e67fa726fa225535870d2aa1059f91452c411736284ad566",
            "darts-clone-BSD-3-Clause.txt": "6ebbe0c347d1d2c1bbd4bac84dac7264075b34aad46df7d2b8116d10f83315db",
            "rapidjson-MIT.txt": "06f77c8ef1b02f3072ff1e49dc902c53c3c332cc0a6bfc7014a84b9a97333963",
            "tclap-MIT.txt": "7630372474310d73de499b4953faa50cad9eb71b21a346d9dd92ee157a675615",
            "x11-keysym-MIT.txt": "6bbf351a5d24daecee82f85e7cd6db377e43d6f309b259e1feb6cb8aeee3c529",
            "Apache-2.0.txt": "a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2",
        }
        rime_notices = dict(NOTICES["RIME_NOTICES"])
        self.assertEqual(len(rime_notices), len(expected_licenses))
        for lic, expected_sha in expected_licenses.items():
            path = ROOT / "docs/upstream/licenses" / lic
            self.assertTrue(path.is_file(), f"Missing license file: {lic}")
            self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), expected_sha, lic)
            self.assertIn(path, rime_notices.values(), f"Unreferenced license in RIME_NOTICES: {lic}")

    def test_developer_dictionary_notice_is_permissive_only(self) -> None:
        lic = ROOT / "docs/upstream/licenses/cspell-software-terms-MIT.txt"
        self.assertTrue(lic.is_file(), "Missing MIT license file for @cspell/dict-software-terms")
        self.assertEqual(
            hashlib.sha256(lic.read_bytes()).hexdigest(),
            "6245ecd81789d113a600fa0e4f5f503e6d1b4f425860f6047dc945560dfcf13c",
        )
        dict_notices = dict(NOTICES["DICTIONARY_NOTICES"])
        approved = {
            "@cspell/dict-software-terms 5.4.16 (MIT, commit 00bbcc0b9370bfca6fbacf899ab7e8bc4ab18e9f)": lic,
        }
        self.assertEqual(dict_notices, approved)
        self.assertEqual(set(dict_notices.values()), {lic})
        license_text = lic.read_text(encoding="utf-8")
        self.assertIn("The MIT License (MIT)", license_text)
        for forbidden in ("GPL", "LGPL", "CC-BY-NC", "NonCommercial"):
            self.assertNotIn(forbidden, license_text)

        notices = (ROOT / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
        self.assertIn("Copyright (c) 2017-2025 Street Side Software", notices)
        self.assertIn("00bbcc0b9370bfca6fbacf899ab7e8bc4ab18e9f", notices)
        self.assertIn("cspell-software-terms-MIT.txt", notices)

        tsv = (ROOT / "crates/chimein-core/src/dictionary/developer.tsv").read_text(encoding="utf-8")
        for forbidden in ("qwerty-learner", "GPL", "LGPL", "CC-BY-NC"):
            self.assertNotIn(forbidden, tsv)


if __name__ == "__main__":
    unittest.main()
