#!/usr/bin/env python3
"""CI structural check for .agents/skills/verify-chimein and docs/mac-acceptance-register.csv."""

import csv
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SKILL_DIR = ROOT / ".agents/skills/verify-chimein"
CLAUDE_LINK = ROOT / ".claude/skills/verify-chimein"
ERRORS: list[str] = []


def require(cond: bool, msg: str) -> None:
    if not cond:
        ERRORS.append(msg)


def check_skill() -> None:
    skill_md = SKILL_DIR / "SKILL.md"
    require(skill_md.is_file(), f"Missing {skill_md}")
    if skill_md.is_file():
        text = skill_md.read_text(encoding="utf-8")
        require(text.startswith("---\n"), "SKILL.md must begin with YAML frontmatter")
        require("name: verify-chimein" in text, "SKILL.md frontmatter missing `name: verify-chimein`")
        require("description:" in text, "SKILL.md frontmatter missing `description:`")
        for heading in ["## Launch", "## Doctor", "## Drive", "## Evidence", "## Cleanup", "## Helpers"]:
            require(heading in text, f"SKILL.md missing required section `{heading}`")

    helper = SKILL_DIR / "scripts/verify-chimein.sh"
    require(helper.is_file(), f"Missing helper script {helper}")
    if helper.is_file():
        require(os.access(helper, os.X_OK), f"Helper script is not executable: {helper}")

    require(CLAUDE_LINK.is_symlink(), f"Missing Claude Code relative symlink: {CLAUDE_LINK}")
    if CLAUDE_LINK.is_symlink():
        require(
            CLAUDE_LINK.resolve() == SKILL_DIR.resolve(),
            f"{CLAUDE_LINK} resolves to {CLAUDE_LINK.resolve()}, expected {SKILL_DIR.resolve()}",
        )


def check_feature_map() -> None:
    features_dir = SKILL_DIR / "features"
    readme = features_dir / "README.md"
    require(readme.is_file(), f"Missing {readme}")
    if not readme.is_file():
        return

    readme_text = readme.read_text(encoding="utf-8")
    feature_files = sorted(p for p in features_dir.glob("*.md") if p.name != "README.md")
    require(len(feature_files) >= 3, f"Expected at least 3 feature files, found {len(feature_files)}")

    linked = set(re.findall(r"\(\./([a-z0-9-]+\.md)\)", readme_text))
    actual = {p.name for p in feature_files}
    require(linked == actual, f"features/README.md links {sorted(linked)} != files {sorted(actual)}")

    for path in feature_files:
        text = path.read_text(encoding="utf-8")
        h2s = [line.strip() for line in text.splitlines() if line.startswith("## ")]
        require(
            len(h2s) == 4
            and h2s[0] == "## Sub-features"
            and h2s[1] == "## How to get to it (user POV)"
            and h2s[2].startswith("## Driving it with ")
            and h2s[3] == "## Gotchas",
            f"{path.name} H2 headings {h2s} do not match pstack 4-H2 contract",
        )
        require("Preconditions:" in text, f"{path.name} missing `Preconditions:` in Driving section")


def check_acceptance_register() -> None:
    csv_path = ROOT / "docs/mac-acceptance-register.csv"
    require(csv_path.is_file(), f"Missing {csv_path}")
    if csv_path.is_file():
        with csv_path.open(encoding="utf-8", newline="") as fh:
            rows = list(csv.reader(fh))
        require(len(rows) > 100, f"Unexpectedly few rows in {csv_path}: {len(rows)}")
        header_len = len(rows[0])
        for idx, row in enumerate(rows[1:], start=2):
            require(len(row) == header_len, f"{csv_path}:{idx} has {len(row)} columns, expected {header_len}")


def main() -> int:
    check_skill()
    check_feature_map()
    check_acceptance_register()
    if ERRORS:
        for err in ERRORS:
            print(f"FAIL: {err}", file=sys.stderr)
        return 1
    print("PASS: verify-chimein skill, 6-feature map, Claude symlink, and acceptance register")
    return 0


if __name__ == "__main__":
    sys.exit(main())
