# GitHub-hosted CI

Every job runs on a fresh GitHub-hosted machine.

| Workflow | `ubuntu-latest` | `macos-15` |
| --- | --- | --- |
| [CI](../.github/workflows/ci.yml) | `core`, `verify-hygiene` | `macos-native`, `macos-rust` |
| [macOS release checks](../.github/workflows/release.yml) | `version` | `candidate` (manual runs on `main` only) |

The repository owner must approve workflow runs for pull requests from all external contributors. A public pull request can run code from the contributor's branch, including build scripts and tests. Keep personal machines off CI so that code cannot access local files, credentials or the home network. Both workflows grant only read access to repository contents, and checkout does not persist credentials.

## Documentation-only changes

Both workflows use the same finite list of exact paths in [ci.yml](../.github/workflows/ci.yml) and [release.yml](../.github/workflows/release.yml). If all changed paths are on the list, GitHub skips the push or PR workflow before allocating runners or packaging. Manual dispatch is unchanged. Keep the list and the [local classifier](../tools/release/semantic/docs-only.mjs) in sync. Unknown files, assets, behavior specs, verification inputs, notices, changelogs and build inputs retain checks.

GitHub [compares the cumulative PR diff and the push range](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#git-diff-comparisons) separately. A documentation-only follow-up push can still require PR checks for earlier code. Literal paths keep the ignored set smaller than GitHub's file window. GitHub can still run checks on timeout or pushes over 1,000 commits. If checks start, require their actual results.

A skipped workflow supplies no success evidence. A required check can remain pending. Keep the strict merge gate unless the owner separately authorizes a documentation-only exception. For that exception, use Node 26.13+ in a clean, full, trusted main checkout containing the exact base and head objects. Never run the classifier or title validator from an untrusted PR.

```bash
node tools/release/semantic/docs-only.mjs pr "$BASE_SHA" "$HEAD_SHA"
PR_TITLE="$PR_TITLE" node tools/release/semantic/title.mjs
```

Require exit zero and `DOCS_ONLY` for the first command and exit zero for the second. The classifier compares both sides of renames, requires a unique merge base and rejects empty, incomplete and oversized comparisons. Recheck the PR title, head, base, review state and required checks immediately before merging. For an existing branch push, use `push` and the exact before and after SHAs. Unknown inputs or any discrepancy require checks. Never infer eligibility from the title or a missing run.
