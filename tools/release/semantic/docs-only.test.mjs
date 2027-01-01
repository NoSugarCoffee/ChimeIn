import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { prose } from "./docs-only.mjs";

test("push and PR filters agree with the local gate", () => {
  for (const file of ["ci", "release"]) {
    const yaml = readFileSync(`.github/workflows/${file}.yml`, "utf8");
    const list = yaml.match(/^    paths-ignore: &prose\n((?:      - .+\n)+)/m)[1];
    assert.deepEqual(list.trimEnd().split("\n").map(line => line.slice(8)), [...prose]);
    for (const event of ["pull_request", "push"]) {
      assert.match(yaml, new RegExp(`^  ${event}:\\n    paths-ignore: (?:&|\\*)prose$`, "m"));
    }
    assert.match(yaml, /^  workflow_dispatch:$/m);
  }
  assert.ok(prose.size > 0 && prose.size < 300);
  for (const path of prose) assert.match(path, /^[a-zA-Z0-9./-]+\.md$/);
});

test("classify the complete diff, including both sides of renames", t => {
  const cwd = mkdtempSync(join(tmpdir(), "chimein-paths-"));
  t.after(() => rmSync(cwd, {recursive: true, force: true}));
  const env = {...process.env, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1"};
  const git = (...args) => execFileSync("git", args, {cwd, env, encoding: "utf8"}).trim();
  const commit = title => {
    git("add", "-A");
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "-qm", title);
    return git("rev-parse", "HEAD");
  };
  const write = (path, text) => {
    mkdirSync(join(cwd, dirname(path)), {recursive: true});
    writeFileSync(join(cwd, path), text);
  };
  const check = (event, base, head, exempt) => {
    const run = spawnSync(process.execPath, [join(import.meta.dirname, "docs-only.mjs"), event, base, head],
      {cwd, env, encoding: "utf8"});
    assert.equal(run.status, exempt ? 0 : 1, run.stderr);
    assert.equal(run.stdout.trim(), exempt ? "DOCS_ONLY" : "CHECKS_REQUIRED");
  };
  git("init", "-q", "-b", "main");
  write("src/lib.rs", "code");
  const base = commit("initial");
  git("switch", "-qc", "topic");
  write("README.md", "hello");
  write("README.zh-CN.md", "translation");
  const docs = commit("fix: misleading title");
  check("pr", base, docs, true);
  check("push", base, docs, true);
  check("push", docs, base, true);
  check("push", docs, docs, false);
  check("push", "0".repeat(40), docs, false);
  check("pr", "f".repeat(40), docs, false);
  check("push", base.slice(0, 8), docs, false);
  check("unknown", base, docs, false);

  const stream = Array.from({length: 1001}, (_, i) =>
    `commit refs/heads/batch\nmark :${i + 1}\ncommitter Test <test@example.invalid> ${1700000000 + i} +0000\ndata 1\nx\nfrom ${i ? ":" + i : base}\nM 100644 inline README.md\ndata 1\n${i % 2}\n\n`).join("");
  execFileSync("git", ["fast-import", "--quiet"], {cwd, env, input:stream});
  check("push", base, git("rev-parse", "batch^"), true);
  check("push", base, git("rev-parse", "batch"), false);

  git("switch", "-q", "main");
  write("main.rs", "another change");
  const advanced = commit("advance main");
  check("pr", advanced, docs, true);
  check("push", advanced, docs, false);
  git("switch", "-q", "topic");
  renameSync(join(cwd, "src/lib.rs"), join(cwd, "apps-guide.md"));
  const removed = commit("docs: move source");
  renameSync(join(cwd, "apps-guide.md"), join(cwd, "README.md"));
  const moved = commit("docs: reuse README");
  check("push", removed, moved, false);
  check("push", moved, removed, false);
  check("pr", advanced, moved, false);
  write("docs/release.md", "guide");
  const tip = commit("docs: finish");
  check("push", moved, tip, true);
  check("pr", advanced, tip, false);

  for (let i = 0; i < 3001; i++) write(`docs/${i}.md`, "prose");
  write("zzz.rs", "code");
  const large = commit("docs: lots of files");
  check("pr", tip, large, false);
  check("push", tip, large, false);
});

test("verification, versioning, packaging and unknown paths remain checked", () => {
  for (const path of ["README.md", "README.zh-CN.md", "docs/architecture.md"]) assert.ok(prose.has(path));
  for (const path of ["CHANGELOG.md", "THIRD_PARTY_NOTICES.md", "LICENSE", "docs/mac-v1-spec.md",
    "docs/mac-acceptance-register.csv", "docs/feature-map.md", ".agents/skills/verify-chimein/RUNBOOK.md",
    ".agents/skills/verify-chimein/features/README.md", "scripts/ci-macos-dmg.sh", ".github/workflows/ci.yml",
    "apps/macos/Info.plist", "Cargo.lock", "assets/brand/icon.png", "models/test.bin", "README.md\n", "docs/new.md"]) {
    assert.ok(!prose.has(path), path);
  }
});
