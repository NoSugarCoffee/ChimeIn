# Repository CI on the Mac mini

[CI](../.github/workflows/ci.yml) runs Core and verification hygiene on Linux. [Release checks](../.github/workflows/release.yml) run version validation there too. The native checks, IMK initialization, Rust app tests and release build run on macOS. Manual candidate preparation remains on GitHub-hosted macOS.

## Documentation-only changes

Both workflows use the same finite list of exact paths in [ci.yml](../.github/workflows/ci.yml) and [release.yml](../.github/workflows/release.yml). If all changed paths are on the list, GitHub skips the push or PR workflow before allocating runners or packaging. Manual dispatch is unchanged. Keep the list and the [local classifier](../tools/release/semantic/docs-only.mjs) in sync. Unknown files, assets, behavior specs, verification inputs, notices, changelogs and build inputs retain checks.

GitHub [compares the cumulative PR diff and the push range](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#git-diff-comparisons) separately. A documentation-only follow-up push can still require PR checks for earlier code. Literal paths keep the ignored set smaller than GitHub's file window. GitHub can still run checks on timeout or pushes over 1,000 commits. If checks start, require their actual results.

A skipped workflow supplies no success evidence. A required check can remain pending. Keep the strict merge gate unless the owner separately authorizes a documentation-only exception. For that exception, use Node 26.13+ in a clean, full, trusted main checkout containing the exact base and head objects. Never run the classifier or title validator from an untrusted PR.

```bash
node tools/release/semantic/docs-only.mjs pr "$BASE_SHA" "$HEAD_SHA"
PR_TITLE="$PR_TITLE" node tools/release/semantic/title.mjs
```

Require exit zero and `DOCS_ONLY` for the first command and exit zero for the second. The classifier compares both sides of renames, requires a unique merge base and rejects empty, incomplete and oversized comparisons. Recheck the PR title, head, base, review state and required checks immediately before merging. For an existing branch push, use `push` and the exact before and after SHAs. Unknown inputs or any discrepancy require checks. Never infer eligibility from the title or a missing run.

## Routing and trust

The private ChimeIn repository uses the following routes for owner-triggered branch pushes and owner-authored, same-repository pull requests targeting main. Other events use GitHub-hosted runners. The normal path requires no authorization variable or manual registration per job.

| Jobs | Label | Capacity |
| --- | --- | --- |
| Core and version | `chimein-linux-arm64` | One Linux container |
| Verification hygiene | `chimein-hygiene-arm64` | One 256 MiB Linux container |
| Native and app | `chimein-macos-arm64` | Two independent macOS runners |

A label routes work. It cannot prevent someone with workflow write access from requesting the machine. Keep this repository private, allow only the owner to push, and keep fork workflows disabled. Stop the runner before changing those conditions. Review all code and dependencies before pushing under the owner identity. Each runner checks the event, repository, actor, sender, job and pull request origin again before checkout. The repository token has read-only contents access and checkout does not persist credentials.

## Linux on Colima

The [repository runners](https://github.com/NoSugarCoffee/ChimeIn/settings/actions/runners) are `chimein-colima-arm64` and `chimein-colima-hygiene`. The second container only accepts the verification job. It has a separate identity volume, network and temporary storage. This lets the shell and Python checks start during a Rust build without scheduling two memory-intensive builds in the same VM. The same name and runner ID should appear on consecutive Linux jobs and remain online while idle. The registration is persistent. The listener handles one job per process, then Docker restarts the container with fresh temporary storage. A private Docker volume holds the runner identity. The worker can read OAuth client metadata, but Landlock denies access to the signing key.

The runtime uses a non-root user, a read-only root filesystem and identity volume, no Linux capabilities, and no host bind mounts or Docker socket. Workspace, home, diagnostic files and tool caches are in memory. The image supplies Rust, rustfmt and Clippy. Each container handles one job at a time.

## Native macOS

The `chimein-ciworker-macos` and `chimein-ciworker-macos-b` runners share a dedicated standard account with a logged-in graphical session. Each has its own LaunchAgent, registration, working directory, job home and toolchain. Each agent restarts its listener after a job. The account must stay signed in for AppKit and IMK. Fast user switching keeps the session available. Do not sign into personal services or use an administrator account for jobs.

Each repository needs its own registration, signing key, work directory and service label. Use separate accounts or machines across trust boundaries. For this runner, the worker sandbox permits writes to the job workspace, diagnostic directory and the CI user's system temporary directory. Apple's icon tools create intermediate files under the system temporary directory even if TMPDIR points into the checkout. The signing key and other user profiles are outside the worker's allowed paths.

## Check and recover

From the authorized management machine, inspect the registration and the jobs for the relevant run.

```sh
gh api repos/NoSugarCoffee/ChimeIn/actions/runners --jq '.runners[] | [.id,.name,.status,.busy]'
gh api "repos/NoSugarCoffee/ChimeIn/actions/runs/$RUN_ID/jobs" --jq '.jobs[] | [.name,.runner_id,.conclusion]'
```

For Linux on the paired Mac mini, use only the default Colima Docker context. Check for active jobs before a restart. Substitute `chimein-colima-hygiene` to operate on the verification runner.

```sh
docker --context colima inspect chimein-colima-arm64 --format '{{.State.Status}} {{.HostConfig.RestartPolicy.Name}}'
docker --context colima restart chimein-colima-arm64
```

The restart policy is `unless-stopped`. Docker resumes the container when the default Colima engine returns unless it was explicitly stopped. This does not start Colima itself. Use `docker --context colima start chimein-colima-arm64` after a deliberate stop. Verify that GitHub shows the original ID online. Never delete the identity volume during a routine restart.

Automatic runner updates are disabled for the read-only image. Follow [GitHub's runner update requirements](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#runner-software-updates). Rebuild with a verified official Linux ARM64 release, check support for the one-job listener option and the worker isolation test, then replace the idle container using the same identity volume. If the isolation test fails, keep the runner stopped until fixed.


For the second macOS runner, use the service suffix `.b`. For macOS, verify the standard account has a graphical login and the repository LaunchAgent is loaded. From that account only, while idle, check or restart the agent without re-registering it.

```sh
launchctl print "gui/$(id -u)/com.chimein.ci.1519694742" | grep -E 'state =|pid ='
launchctl kickstart -k "gui/$(id -u)/com.chimein.ci.1519694742"
```

Keep the Apple runner and its isolated Rust and CMake tools up to date. After maintenance, verify both runner IDs and check the actual job logs, including IMK initialization and the final release build.
