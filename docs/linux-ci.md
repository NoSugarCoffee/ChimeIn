# Linux CI on Colima

[CI](../.github/workflows/ci.yml) runs Core and verification hygiene on Linux. [Release checks](../.github/workflows/release.yml) run version validation there too. Apple jobs retain their macOS runners, including the native tests, IMK initialization, Rust app tests, build and manual candidate preparation.

## Routing and trust

The private ChimeIn repository uses the dedicated label `chimein-linux-arm64` for owner-triggered branch pushes and owner-authored, same-repository pull requests targeting main. Other events use GitHub-hosted runners. The normal path requires no authorization variable or manual registration per job.

A label routes work. It cannot prevent someone with workflow write access from requesting the machine. Keep this repository private, allow only the owner to push, and keep fork workflows disabled. Stop the runner before changing those conditions. Review all code and dependencies before pushing under the owner identity. The container checks the event, repository, actor, sender, job and pull request origin again before checkout. The repository token has read-only contents access and checkout does not persist credentials.

## What survives a restart

The [repository runner](https://github.com/NoSugarCoffee/ChimeIn/settings/actions/runners) is named `chimein-colima-arm64`. The same name and runner ID should appear on consecutive Linux jobs and remain online while idle. The registration is persistent. The listener handles one job per process, then Docker restarts the container with fresh temporary storage. A private Docker volume holds the runner identity. The worker can read OAuth client metadata, but Landlock denies access to the signing key.

The runtime uses a non-root user, a read-only root filesystem and identity volume, no Linux capabilities, and no host bind mounts or Docker socket. Workspace, home, diagnostic files and tool caches are in memory. The image supplies Rust, rustfmt and Clippy. Jobs run serially.

## Check and recover

From the authorized management machine, inspect the registration and the jobs for the relevant run.

```sh
gh api repos/NoSugarCoffee/ChimeIn/actions/runners --jq '.runners[] | [.id,.name,.status,.busy]'
gh api "repos/NoSugarCoffee/ChimeIn/actions/runs/$RUN_ID/jobs" --jq '.jobs[] | [.name,.runner_id,.conclusion]'
```

On the paired Mac mini, use only the default Colima Docker context. Check for active jobs before a restart.

```sh
docker --context colima inspect chimein-colima-arm64 --format '{{.State.Status}} {{.HostConfig.RestartPolicy.Name}}'
docker --context colima restart chimein-colima-arm64
```

The restart policy is `unless-stopped`. Docker resumes the container when the default Colima engine returns unless it was explicitly stopped. This does not start Colima itself. Use `docker --context colima start chimein-colima-arm64` after a deliberate stop. Verify that GitHub shows the original ID online. Never delete the identity volume during a routine restart.

Automatic runner updates are disabled for the read-only image. Follow [GitHub's runner update requirements](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#runner-software-updates). Rebuild with a verified official Linux ARM64 release, check support for the one-job listener option and the worker isolation test, then replace the idle container using the same identity volume. If the isolation test fails, keep the runner stopped until fixed.
