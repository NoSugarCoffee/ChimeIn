import { execFileSync } from "node:child_process";
import { analyzeCommits } from "@semantic-release/commit-analyzer";
import semver from "semver";
import { docsOnly } from "./docs-only.mjs";

const repo = "NoSugarCoffee/ChimeIn";
const remote = `https://github.com/${repo}.git`;
const exec = (command, args, input) => execFileSync(command, args, {
  encoding: "utf8", input, maxBuffer: 16 * 1024 * 1024,
}).trimEnd();
const git = (...args) => exec("git", args);
const gh = (...args) => exec("gh", args);
const api = path => JSON.parse(gh("api", `repos/${repo}/${path}`));
const release = (args, input) => exec("cargo", ["run", "--locked", "--quiet", "-p", "chimein-release", "--", ...args], input);

function wait(reason) {
  console.log("WAIT", reason);
  process.exit(2);
}

function checkMain(head) {
  if (api("git/ref/heads/main").object.sha !== head) wait("refresh main");
  let sha = head;
  for (;;) {
    const { workflow_runs: runs, total_count: count } = api(`actions/runs?event=push&branch=main&head_sha=${sha}`);
    if (!Array.isArray(runs) || runs.length !== count) wait(`incomplete run list on ${sha}`);
    if (runs.length === 0) {
      const parents = git("show", "--no-notes", "-s", "--format=%P", sha);
      if (docsOnly("push", parents, sha)) {
        if (process.env.CHIMEIN_ALLOW_DOCS_CI_BASE !== "1") wait(`documentation-only ${sha} has no exact push checks`);
        sha = parents;
        continue;
      }
    }
    for (const path of [".github/workflows/ci.yml", ".github/workflows/release.yml"]) {
      const matches = runs.filter(r => r.path === path && r.head_sha === sha && r.event === "push" && r.head_branch === "main");
      if (matches.length !== 1 || matches[0].status !== "completed") wait(`verify ${path} on ${sha}`);
      const [run] = matches;
      if (run.conclusion !== "success") throw new Error(`Check ${run.html_url}: ${run.conclusion}`);
    }
    if (sha !== head) console.log(`CI_BASE ${sha} for ${head}`);
    return;
  }
}

function openVersionPR() {
  const pulls = JSON.parse(gh("pr", "list", "--repo", repo, "--base", "main", "--state", "open",
    "--limit", "1000", "--json", "headRefName,isCrossRepository,url"));
  const existing = pulls.find(p => !p.isCrossRepository && p.headRefName.startsWith("automation/macos-build-"));
  if (existing) wait(existing.url);
}

async function plan(through, head) {
  git("merge-base", "--is-ancestor", through, head);
  const log = git("log", "--first-parent", "--format=%H%x00%B", "-z", `${through}..${head}`);
  const fields = log.split("\0");
  const commits = [];
  for (let i = 0; i + 1 < fields.length; i += 2) {
    const message = fields[i + 1];
    if (!message.startsWith("chore(release): bump macOS to ")) commits.push({hash: fields[i], message});
  }
  const analyze = commits => analyzeCommits({preset: "conventionalcommits"}, {
    cwd: process.cwd(), commits, logger: { log() {} },
  });
  const level = await analyze(commits);
  const notes = [];
  for (const commit of commits) {
    if (await analyze([commit])) notes.push(`- ${commit.message.split("\n")[0]}`);
  }
  return {level, notes: notes.join("\n")};
}

async function main() {
  const head = git("rev-parse", "HEAD");
  checkMain(head);
  openVersionPR();
  const [version, build, through] = release(["state"]).split(" ");
  const {level, notes} = await plan(through, head);
  if (!level) return console.log("NO_CHANGE", head);
  if (semver.prerelease(version)) wait("manual prerelease promotion required");
  const next = semver.inc(version, level);
  if (!next) throw new Error(`Cannot increment ${version}`);
  const branch = `automation/macos-build-${Number(build) + 1}`;
  const title = `chore(release): bump macOS to ${next}`;
  release(["auto-set", next], notes);
  release(["check", head]);
  git("add", "--", "apps/macos/Cargo.toml", "apps/macos/Cargo.lock", "apps/macos/Info.plist",
    "apps/macos/InlineInfo.plist", "CHANGELOG.md");
  git("commit", "-qm", title);

  checkMain(head);
  openVersionPR();
  const ref = `refs/heads/${branch}`;
  const auth = ["-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential"];
  if (git(...auth, "ls-remote", "--heads", remote, ref)) {
    git(...auth, "fetch", "--no-tags", remote, ref);
    if (git("rev-parse", "FETCH_HEAD^") !== head || git("rev-parse", "FETCH_HEAD^{tree}") !== git("rev-parse", "HEAD^{tree}")) {
      throw new Error(`Inspect existing ${branch} before retrying`);
    }
  } else {
    git(...auth, "push", "--no-follow-tags", remote, `HEAD:${ref}`);
  }
  const url = gh("pr", "create", "--repo", repo, "--base", "main", "--head", branch, "--title", title,
    "--body", `Apply a ${level} bump from ${version} through https://github.com/${repo}/commit/${head}. This changes package metadata and notes only. No distribution is requested.`);
  console.log("CREATED", url);
}

main().catch(error => {
  console.error("ERROR", error.message);
  process.exitCode = 1;
});
