import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { validTitle } from "./title.mjs";

test("squash titles", () => {
  for (const title of ["fix: repair", "perf(asr)!: change", "feat!: migrate", "chore(release): bump macOS to 0.2.1"]) {
    assert.ok(validTitle(title));
  }
  for (const title of ["Feature: change", "fix()!: empty", "fix: ", "fix:no space", "docs: hi\nfeat: bad"]) {
    assert.ok(!validTitle(title));
  }
});

test("version PRs from a tagless baseline with concurrent merges", t => {
  const tmp = mkdtempSync(join(tmpdir(), "chimein-semver-"));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  const cwd = join(tmp, "checkout");
  const remote = join(tmp, "remote.git");
  mkdirSync(cwd);
  const env = {
    ...process.env, PATH: `${tmp}:${process.env.PATH}`, GITHUB_ACTIONS: "", GH_TOKEN: "", GITHUB_TOKEN: "",
    GIT_CONFIG_GLOBAL: join(tmp, "gitconfig"), GIT_CONFIG_NOSYSTEM: "1", GIT_ALLOW_PROTOCOL: "file",
    CARGO_TARGET_DIR: resolve("target"), NPM_CONFIG_OFFLINE: "true", FIXTURE: tmp,
  };
  const git = (...args) => execFileSync("git", args, {cwd, env, encoding: "utf8"}).trim();
  git("init", "-q", "-b", "main");
  git("init", "-q", "--bare", remote);
  git("config", "--global", "user.name", "Fixture");
  git("config", "--global", "user.email", "fixture@example.invalid");
  git("config", "--global", `url.${remote}.insteadOf`, "https://github.com/NoSugarCoffee/ChimeIn.git");
  for (const path of ["Cargo.toml", "Cargo.lock", "crates/chimein-core", "tools/release", "scripts/auto-version.sh"]) {
    cpSync(path, join(cwd, path), {recursive: true, filter: f => !f.endsWith("node_modules")});
  }
  const commit = message => git("commit", "-qm", message, "--allow-empty");
  commit("feat!: old history must not count");
  const manifest = join(cwd, "apps/macos/Cargo.toml");
  mkdirSync(join(cwd, "apps/macos"), {recursive: true});
  const pkg = 'name = "chimein-macos"\nversion = "0.2.0"';
  writeFileSync(manifest, `[package]
${pkg}
[package.metadata.chimein]
build = 2
through = "${git("rev-parse", "HEAD")}"
`);
  writeFileSync(join(cwd, "apps/macos/Cargo.lock"), `[[package]]\n${pkg}\n`);
  writeFileSync(join(cwd, "CHANGELOG.md"), "# Test\n\n## Unreleased\n\n## 0.2.0\n\n- Initial\n");
  for (const [file, id] of [["Info", "com.chimein.macos"], ["InlineInfo", "com.chimein.inputmethod.Inline"]]) {
    writeFileSync(join(cwd, "apps/macos", file + ".plist"), `<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>${id}</string>
<key>CFBundleShortVersionString</key><string>0.2.0</string>
<key>CFBundleVersion</key><string>2</string>
</dict></plist>`);
  }
  git("add", ".");
  commit("build(release): establish baseline");
  writeFileSync(join(tmp, "gh"), `#!/bin/sh
set -eu
case "$1 $2" in
  'api repos/NoSugarCoffee/ChimeIn/git/ref/heads/main') echo '{"object":{"sha":"'$REMOTE_HEAD'"}}' ;;
  'api repos/NoSugarCoffee/ChimeIn/actions/runs?'*)
    printf '{"workflow_runs":['
    for name in ci release; do
      printf '{"path":".github/workflows/%s.yml","head_sha":"%s","event":"push","head_branch":"main","status":"completed","conclusion":"%s"}' "$name" "$REMOTE_HEAD" "$RESULT"
      if [ "$name" = ci ]; then printf ','; fi
    done
    echo ']}' ;;
  'pr list') if [ -f "$FIXTURE/pr" ]; then cat "$FIXTURE/pr"; else echo '[]'; fi ;;
  'pr create')
    [ "$6" = main ] && [ "$7" = --head ] || exit 1
    echo '[{"headRefName":"'"$8"'","isCrossRepository":false,"url":"fixture"}]' > "$FIXTURE/pr"
    echo fixture ;;
  *) exit 1 ;;
esac
`, {mode: 0o755});
  function run(expected, extra = {}) {
    const output = spawnSync("./scripts/auto-version.sh", [], {
      cwd, env: {...env, RESULT: "success", REMOTE_HEAD: git("rev-parse", "HEAD"), ...extra}, encoding: "utf8",
    });
    assert.equal(output.status, {WAIT: 2, ERROR: 1}[expected] ?? 0, output.stderr);
    assert.ok((output.stdout + output.stderr).includes(expected), output.stderr);
    assert.equal(git("status", "--porcelain"), "");
  }
  function merge(version, build) {
    const branch = `automation/macos-build-${build}`;
    git("fetch", "-q", remote, branch);
    git("merge", "--squash", "--quiet", "FETCH_HEAD");
    commit(`chore(release): bump macOS to ${version} (#20)`);
    rmSync(join(tmp, "pr"));
    const text = readFileSync(manifest, "utf8");
    assert.ok(text.includes(`build = ${build}`) && text.includes(`version = "${version}"`));
    assert.ok(readFileSync(join(cwd, "CHANGELOG.md"), "utf8").includes(`## ${version}\n`));
  }
  run("NO_CHANGE");
  commit("docs: clarify terms");
  commit("chore: clean up");
  run("NO_CHANGE");
  commit("fix(app): repair (#7)");
  run("WAIT", {REMOTE_HEAD: "old"});
  run("ERROR", {RESULT: "failure"});
  run("CREATED");
  run("WAIT");
  commit("feat: support new device (#8)");
  run("WAIT");
  merge("0.2.1", 3);
  run("CREATED");
  merge("0.3.0", 4);
  run("NO_CHANGE");
  commit("perf: reduce latency");
  run("CREATED");
  merge("0.3.1", 5);
  commit("feat: new capability");
  commit("fix: minor fix");
  commit("refactor(core)!: incompatible format (#9)");
  run("CREATED");
  merge("1.0.0", 6);
  commit("docs: rename\n\nBREAKING CHANGE: previous integration removed");
  run("CREATED");
  merge("2.0.0", 7);
  run("NO_CHANGE");
  assert.equal(git("tag", "--list"), "");
  assert.equal(git("ls-remote", remote, "refs/heads/main", "refs/tags/*"), "");
});
