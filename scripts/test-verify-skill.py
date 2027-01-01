"""No GUI, permissions, installed driver or network required."""
import csv
import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SKILL = ROOT / ".agents/skills/verify-chimein"
sys.path.insert(0, str(SKILL / "scripts"))
from cases import FIELDS, check_data, load_cases
from navigation import ROUTE, button, drive


class Cases(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="chimein-verify-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        shutil.copytree(SKILL / "features", self.root / "features")
        shutil.copy(SKILL / "RUNBOOK.md", self.root)
        with (SKILL / "cases.csv").open(newline="") as f:
            self.rows = list(csv.DictReader(f))
        with (ROOT / "docs/mac-acceptance-register.csv").open(newline="") as f:
            self.gates = {r["ID"] for r in csv.DictReader(f)}

    def rejected(self, rows, reason):
        with (self.root / "cases.csv").open("w", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=FIELDS)
            writer.writeheader()
            writer.writerows(rows)
        with self.assertRaisesRegex(ValueError, reason):
            load_cases(self.root, self.gates)

    def test_missing_case_even_if_count_is_unchanged(self):
        self.rejected([dict(r, id="U999") if r["id"] == "U043" else r
                       for r in self.rows], "missing cases.*U043")

    def test_duplicate_case(self):
        self.rejected(self.rows + self.rows[:1], "duplicate case")

    def test_missing_action_or_expectation(self):
        for field in ("action", "expect"):
            for invalid in ("  ", "TODO later"):
                self.rejected([dict(self.rows[0], **{field: invalid})] + self.rows[1:], "missing " + field)

    def test_dangling_links(self):
        for field in ("gate", "feature", "fixture"):
            self.rejected([dict(self.rows[0], **{field: "missing"})] + self.rows[1:], "unknown " + field)

    def test_orphan_feature(self):
        path = self.root / "features/window-and-menubar.md"
        path.write_text(path.read_text().replace("## Sub-features", "## Sub-features\n- `missing` absent"))
        self.rejected(self.rows, "without cases.*missing")

    def test_pack_never_materializes_presets_in_personal_entries(self):
        data = self.root / "data"
        data.mkdir()
        row = dict(preferred="Cedar", aliases=[])
        for entries, valid in [([row], True), ([row, dict(preferred="GitHub", aliases=[])], False)]:
            (data / "dictionary.json").write_text(json.dumps(dict(developer_enabled=True, entries=entries)))
            self.assertEqual(check_data("D002", self.root), valid)

    def test_data_rejects_extra_grant_and_wrong_destination(self):
        data = self.root / "data"
        data.mkdir()
        profile = dict(id="a", kind="open_ai_compatible", base_url="http://cedar.test/", model="cedar-1")
        (data / "connections.json").write_text(json.dumps(dict(active_connection_id="a", connections=[profile])))
        grant = dict(allow_organize=True, allow_proofread_en=False, allow_translate=False,
                     authorized_connection_id="a",
                     authorized_destination_fingerprint="OpenAiCompatible|http://cedar.test|cedar-1")
        for change, valid in [({}, True), ({"allow_translate": True}, False),
                              ({"authorized_destination_fingerprint": "old"}, False)]:
            (data / "preferences.json").write_text(json.dumps(
                dict(writing={}, privacy_consent=dict(grant, **change))))
            self.assertEqual(check_data("U196", self.root), valid)

    @patch("builtins.print")
    @patch("navigation.time.sleep")
    def test_fresh_tokens_and_destination_assertions(self, _sleep, _print):
        labels = [label for _, label, _ in ROUTE]
        clicked = []

        def call(tool, args):
            i = len(clicked)
            if tool == "click":
                self.assertEqual(args["element_token"], f"s{i}:{i}")
                clicked.append(i)
                return {}
            current = labels + ([ROUTE[i - 1][2]] if i else [])
            return {"elements": [dict(role="AXButton", label=label, element_token=f"s{i}:{j}")
                                 for j, label in enumerate(current)]}

        drive(call, {"pid": 123, "window_id": 9}, self.root, lambda _: None)
        self.assertEqual(len(clicked), len(ROUTE))
        with self.assertRaises(ValueError):
            button({"elements": [dict(role="AXButton", label="Off")] * 2}, "Off")
        with self.assertRaises(ValueError):
            button({"elements": []}, "Recheck")


if __name__ == "__main__":
    unittest.main()
