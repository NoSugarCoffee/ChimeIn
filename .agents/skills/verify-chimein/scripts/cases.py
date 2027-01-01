"""Look up a drive script or check an isolated post-action data file."""
import argparse
import csv
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIELDS = ["id", "feature", "gate", "fixture", "action", "expect"]
BASELINE = {f"{series}{n:03}" for series, count in
            (("U", 218), ("R", 72), ("C", 8), ("N", 38), ("D", 16)) for n in range(1, count + 1)}


def load_cases(root, gates):
    fixtures = {}
    for line in (root / "RUNBOOK.md").read_text().splitlines():
        if line.startswith("| ") and not line.startswith("| Fixture "):
            name, driver, setup, cleanup = map(str.strip, line.strip("|").split("|"))
            if name in fixtures or driver not in {"agent", "human", "cli", "test"} or not setup or not cleanup:
                raise ValueError(f"invalid fixture: {name}")
            fixtures[name] = (driver, setup, cleanup)

    features = {}
    for path in (root / "features").glob("*.md"):
        if path.stem == "README":
            continue
        text = path.read_text()
        if "(../cases.csv)" not in text or "(../RUNBOOK.md)" not in text:
            raise ValueError(f"missing case or fixture link in {path.name}")
        section = text.partition("## Sub-features\n")[2].partition("\n## ")[0]
        if not section.strip():
            raise ValueError(f"empty sub-features in {path.name}")
        for line in section.splitlines():
            if not line.strip():
                continue
            match = re.fullmatch(r"- `([a-z0-9-]+)` .+", line)
            if not match or match[1] in features:
                raise ValueError(f"invalid or duplicate feature in {path.name}: {line}")
            features[match[1]] = path.stem

    cases = {}
    actions = set()
    with (root / "cases.csv").open(newline="") as fh:
        reader = csv.DictReader(fh, strict=True)
        if reader.fieldnames != FIELDS:
            raise ValueError("invalid case columns")
        for row in reader:
            key = row["id"]
            if None in row or not re.fullmatch(r"[A-Z][0-9]{3}", key) or key in cases:
                raise ValueError(f"invalid or duplicate case: {key}")
            for field, known in (("gate", gates), ("feature", features), ("fixture", fixtures)):
                if row[field] not in known:
                    raise ValueError(f"{key}: unknown {field} {row[field]}")
            for field in ("action", "expect"):
                value = (row[field] or "").strip()
                if len(value.split()) < 2 or re.search(r"\b(TODO|TBD|FIXME)\b", value, re.I):
                    raise ValueError(f"{key}: missing {field}")
            action = (row["fixture"], row["action"].strip().casefold())
            if action in actions or row["action"] == row["expect"]:
                raise ValueError(f"{key}: repeated action or assertion")
            actions.add(action)
            cases[key] = row
    missing = BASELINE - cases.keys()
    if missing:
        raise ValueError(f"missing cases: {sorted(missing)}")
    orphan = features.keys() - {row["feature"] for row in cases.values()}
    if orphan:
        raise ValueError(f"features without cases: {sorted(orphan)}")
    return features, fixtures, cases


def check_data(key, run):
    data = run.resolve() / "data"
    if not data.parent.name.startswith("chimein-verify-") or data.is_symlink():
        raise ValueError("expected an isolated chimein-verify-* run")

    def read(name):
        path = data / (name + ".json")
        if path.is_symlink():
            raise ValueError("refusing symlink")
        return json.loads(path.read_text())

    if key in {"D002", "D003", "D009"}:
        dictionary = read("dictionary")
        entries = dictionary["entries"]
        preferred, aliases = ("One", ["First"]) if key == "D009" else ("Cedar", [])
        return (dictionary["developer_enabled"] is (key == "D002")
                and len(entries) == 1 and entries[0]["preferred"] == preferred
                and entries[0]["aliases"] == aliases)
    if key in {"U172", "U178"}:
        entries = read("dictionary")["entries"]
        return entries == [] if key == "U178" else (
            len(entries) == 1 and entries[0]["preferred"] == "Lisa"
            and entries[0]["aliases"] == ["Lysa"] and bool(entries[0]["id"])
        )
    prefs = read("preferences")
    writing = prefs["writing"]
    switches = ["smart_organization", "english_proofread", "explicit_translation"]
    if key in {f"U{i}" for i in range(125, 131)}:
        index = int(key[1:]) - 125
        return all(writing[name] is (index == 2 * i) for i, name in enumerate(switches))
    targets = {"U131": "Simplified Chinese", "U132": "Japanese", "U133": "English"}
    if key in targets:
        return writing["translation_target"] == targets[key]
    consent = prefs["privacy_consent"]
    flags = ["allow_organize", "allow_proofread_en", "allow_translate"]
    if key in {"U137", "U138", "U144", "U161", "U162", "U163", "U206", "U207"}:
        return (all(consent[k] is False for k in flags)
                and consent["authorized_connection_id"] is None
                and consent["authorized_destination_fingerprint"] is None)
    grants = {"U196": 0, "U200": 1, "U204": 2}
    if key in grants:
        store = read("connections")
        active = store["active_connection_id"]
        profiles = [c for c in store["connections"] if c["id"] == active]
        if not active or len(profiles) != 1:
            return False
        profile = profiles[0]
        fingerprint = f"OpenAiCompatible|{profile['base_url'].strip().rstrip('/')}|{profile['model'].strip()}"
        return (profile["kind"] == "open_ai_compatible"
                and consent["authorized_connection_id"] == active
                and consent["authorized_destination_fingerprint"] == fingerprint
                and all(consent[k] is (i == grants[key]) for i, k in enumerate(flags)))
    raise ValueError(f"{key}: no automated file assertion")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("selector", help="case ID, sub-feature ID or feature file stem")
    parser.add_argument("--check-data", type=Path)
    args = parser.parse_args()
    with (ROOT.parents[2] / "docs/mac-acceptance-register.csv").open(newline="") as fh:
        gates = {row["ID"] for row in csv.DictReader(fh)}
    features, fixtures, cases = load_cases(ROOT, gates)
    if args.check_data:
        if args.selector not in cases or not check_data(args.selector, args.check_data):
            parser.error("persisted state mismatch or unknown case")
        print(f"{args.selector} file assertion passed. UI evidence still required.")
        return
    found = False
    for key, row in cases.items():
        feature = row["feature"]
        if args.selector in (key, feature, features[feature]):
            found = True
            driver, setup, cleanup = fixtures[row["fixture"]]
            print(f"{key}  {feature}  {row['gate']}  [{driver}]")
            print(f"Setup    {row['fixture']} — {setup}\nAction   {row['action']}")
            print(f"Expect   {row['expect']}\nCleanup  {cleanup}")
            print(f"Proof    $RUN_DIR/artifacts/{key}/ (see RUNBOOK.md)\n")
    if not found:
        parser.error("unknown selector")


if __name__ == "__main__":
    main()
