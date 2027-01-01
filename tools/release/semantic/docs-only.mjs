import { execFileSync } from "node:child_process";

export const prose = new Set([
  "README.md",
  "README.zh-CN.md",
  "apps/ios/README.md",
  "apps/macos/README.md",
  "docs/architecture.md",
  "docs/comparable.md",
  "docs/linux-ci.md",
  "docs/mac-settings-study.md",
  "docs/product-brief.md",
  "docs/release.md",
  "docs/adr/0001-native-macos-shell-over-electron-and-tauri.md",
  "docs/adr/0002-handy-worker-isolation-with-transcribe-cpp.md",
  "docs/adr/0003-verified-single-write-no-clipboard-fallback.md",
  "docs/adr/0004-contracts-first-no-premature-cross-platform-sdk.md",
]);

function git(...args) {
  return execFileSync("git", ["--no-replace-objects", ...args], {
    encoding: "utf8", maxBuffer: 16 * 1024 * 1024,
  });
}

export function docsOnly(event, base, head) {
  const sha = value => /^[0-9a-f]{40}$/.test(value) && !/^0+$/.test(value);
  if (!sha(base) || !sha(head) || !["pr", "push"].includes(event)) return false;
  if (git("rev-parse", "--is-shallow-repository").trim() !== "false") return false;
  if (event === "pr") {
    base = git("merge-base", "--all", base, head).trim();
    if (!sha(base)) return false;
  }
  if (Number(git("rev-list", "--count", "--max-count=1001", `${base}..${head}`)) > 1000) return false;
  const names = git("diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--ignore-submodules=none",
    "--name-only", "-z", base, head, "--");
  return names.endsWith("\0") && names.slice(0, -1).split("\0").every(name => prose.has(name));
}

if (import.meta.main) {
  let exempt = false;
  try {
    exempt = process.argv.length === 5 && docsOnly(...process.argv.slice(2));
  } catch {
    // An incomplete diff cannot authorize an exemption.
  }
  console.log(exempt ? "DOCS_ONLY" : "CHECKS_REQUIRED");
  process.exitCode = exempt ? 0 : 1;
}
