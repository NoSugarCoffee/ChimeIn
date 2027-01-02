# ChimeIn macOS releases

Run commands from the repository root. Version checks need stable Rust and Git. Packaging needs an Apple Silicon Mac, Xcode tools, Rust 1.97 or newer, CMake, and the Tingting system voice. Use the same Rust and CMake installations on PATH for the entire run.

## Version contract

[Milestone 1](mac-v1-spec.md) covers local dictation and recovery. [Milestone 1.1](mac-v1.1-tech-spec.md) adds writing tools, connections and the personal dictionary. These names describe product scope. A milestone can span multiple app releases and does not determine a version, build number or tag.

Run `apps/macos/out/ChimeIn.app/Contents/MacOS/chimein --version` to read the full SemVer compiled into a packaged app, including any prerelease suffix. In both languages the Settings footer displays the same version prefixed with `v`, without a milestone or build number.

[apps/macos/Cargo.toml](../apps/macos/Cargo.toml) owns the macOS app version in `package.version` and the build number in `package.metadata.chimein.build`. The standalone `chimein-macos` entry in its Cargo.lock uses the full version. The app and its bundled input method always ship together.

| Field | Stable example | Prerelease example |
|---|---|---|
| Cargo version | `1.2.3` | `1.2.3-rc.1` |
| Git tag | `v1.2.3` | `v1.2.3-rc.1` |
| CFBundleShortVersionString | `1.2.3` | `1.2.3` |
| CFBundleVersion | `43` | `42` |

Use a major bump for breaking changes, including from `0.x.y` to `1.0.0`. Use a minor bump for compatible features and a patch for fixes. Use only `-beta.N` and `-rc.N` with positive decimal N, in that order before stable. Skip either phase when appropriate. Omit leading zeros and `+metadata`. Every new version, including promotion to stable, advances the single build counter by one. Reserve 1–9999 for this integer scheme and revise it before exhaustion. Rehearsing the same commit keeps both values.

The core library follows the root workspace version independently. Update both lockfiles when the path dependency changes. The unpublished release utility has its own fixed version. Schema numbers, models and vendored dependencies have separate lifecycles.

## Automatic macOS version PRs

Use a Conventional Commit PR title. The squash subject must preserve that exact title. For PRs outside the [documentation-only filter](linux-ci.md#documentation-only-changes), the version job validates the title at open, edit, synchronize, reopen and ready-for-review. A maintainer must still validate the latest title before every squash, including filtered PRs. A scope is optional and uses lowercase letters, digits, dots, slashes, underscores or hyphens. Use a lowercase type, optional scope, optional `!`, a colon, a space and a summary.

| Squash message | Result |
|---|---|
| `fix(macos): restore input` or `perf: reduce latency` | Patch |
| `feat(dictation): support a new device` | Minor |
| `refactor(core)!: change format` or a separate `BREAKING CHANGE: explain the impact` footer in the squash commit | Major, including before 1.0 |
| `build`, `chore`, `ci`, `docs`, `refactor`, `style`, `test` without a breaking marker | No bump |
| `revert` | The analyzer handles recognized Git reverts and filters reverted pairs |

For a breaking PR, prefer `!` in the title. Preserve the footer in the squash message if using a footer. A PR description alone has no effect on the resulting Git history. The merge automation passes the validated title as `--subject` even for single-commit PRs. Reserve `chore(release): bump macOS to VERSION` for generated PRs.

The [official semantic-release commit analyzer](https://github.com/semantic-release/commit-analyzer) runs with the Conventional Commits preset. Only the highest change in a batch counts. The initial `through` commit in the macOS manifest is [the version tool baseline](https://github.com/NoSugarCoffee/ChimeIn/commit/434f6c8f030839f6792756e9bede692364aced8e) at 0.2.0 build 2. No tags are needed. Each version change records the exact source SHA it covers. The next run analyzes first-parent commits after that SHA, so changes merged while a version PR is open remain eligible. The tool excludes its own generated squash messages. The full semantic-release lifecycle, tag creation, package publication and GitHub Releases stay disabled.

### Maintainer operation

The external Orca maintainer listens for merges into main and waits for the corresponding main push CI. It needs a full, clean clone with tags, Node 26.13+, npm, stable Rust, a Git author and a local `gh` login with repository read, Actions read, branch push and PR creation access. Use the existing authorized login. GitHub Actions stays read-only for this workflow. GitHub documents that [PRs created with GITHUB_TOKEN require approval to run checks](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow). Keep the event listener and normal PR merge automation enabled separately from this repository.

After a merge, or to retry a missed event, run on the latest clean main checkout.

```bash
./scripts/auto-version.sh
```

The script runs in a temporary clone. By default it requires successful CI and macOS release checks push runs for the exact upstream main SHA. It rechecks the gate and open version PRs before pushing.

A documentation-only merge may have no push runs. The default is to wait. Only with separate owner authorization for version reconciliation, use `CHIMEIN_ALLOW_DOCS_CI_BASE=1 ./scripts/auto-version.sh` for that invocation. The maintainer must invoke the script even if the latest merge is documentation. The script walks back only across single-parent documentation-only commits with no push runs and reports the checked ancestor as `CI_BASE`. Both push workflows must succeed there. Partial results, failed checks or unverified code stop processing. The release cursor and commit analysis still cover the latest main SHA, including any earlier unversioned changes.

The script uses the same Rust writer as manual changes. Reviewed Unreleased text takes priority, with analyzed commit subjects as a fallback. Review generated notes before distribution. Each build gets one `automation/macos-build-N` branch. The PR follows normal checks and squash approval. Only its merge persists the changes on main. No direct main push is permitted.

| Result | Exit | Action |
|---|---:|---|
| `NO_CHANGE SHA` | 0 | No release-worthy changes |
| `CREATED URL` | 0 | Wait for normal PR CI and squash |
| `WAIT reason` | 2 | Refresh a stale checkout, wait for pending main checks or the existing PR, or finish a manual prerelease |
| `ERROR detail` | 1 | Resolve the failure and retry from clean main |

An interrupted push can be resumed if the branch has the same parent and tree. Inspect any divergent branch, failed CI or closed PR before retrying. Never force-push a conflicting version. If a second merge lands during a run, process the latest successful main and let the next version-PR merge trigger reconciliation. Keep version edits separate from product changes.

For a local test using a disposable Git remote and a simulated GitHub API, run the following from the root.

```bash
npm ci --prefix tools/release/semantic --legacy-peer-deps --ignore-scripts --no-audit --no-fund
node --test tools/release/semantic/*.test.mjs
```

## Prepare a manual version change

1. Add user-visible changes under `## Unreleased` in [CHANGELOG.md](../CHANGELOG.md). Include compatibility, upgrade steps, privacy or permission changes and known issues when relevant. Use bullet points and reserve level-two headings for versions. Preserve published entries.
2. For prereleases and explicitly coordinated manual changes, start a new branch from current main with all tags and run the tool before making any branch commits. After agreeing on the version, run the following with `VERSION` set to the bare SemVer. For stable promotion, summarize changes since the previous stable release, including changes already covered by prereleases.

```bash
cargo run --locked -p chimein-release -- check
cargo run --locked -p chimein-release -- set "$VERSION"
cargo run --locked -p chimein-release -- check "$(git rev-parse origin/main)"
git diff -- apps/macos CHANGELOG.md
```

3. Review the manifest, app lock entry, both plists and rolled changelog section together. Submit them as one change. The tool rejects drift, empty pending notes, reused or lower versions and known tag conflicts. It never creates a tag. Check the remote separately before shipping. For routine development use `check` alone.

The [version job](../.github/workflows/release.yml) checks PRs and branch pushes against the base or previous tip, falling back to main on branch creation. It also runs fixture tests. Keep all four [CI jobs](../.github/workflows/ci.yml) green, including native checks with the disposable CI Keychain.

## Verify a test PKG and DMG

The [macOS app job](../.github/workflows/ci.yml) builds and verifies an Apple Silicon test `.pkg` and `.dmg` on GitHub-hosted macOS for owner pushes to `main` and owner-triggered, owner-authored PRs from this repository to `main`. For PRs it builds GitHub's test merge commit. External PRs and manual CI runs skip packaging. CI does not upload the artifacts.

CI builds `ChimeIn.app` via `apps/macos/package.sh`, packages the non-relocatable `/Library/Input Methods/ChimeIn.app` installer via `apps/macos/package-pkg.sh` (including `preinstall` and `postinstall`), wraps that `.pkg` together with `Uninstall ChimeIn.command` and `README.txt` into a read-only HFS+/UDZO `.dmg` via `apps/macos/package-dmg.sh`, verifies the HFS+ catalog with `scripts/ci-hfs.py`, mounts the compressed image read-only, rejects any legacy `/Applications` symlink, expands `Install ChimeIn.pkg` with `pkgutil --expand-full`, and validates `PackageInfo`, scripts, and the staged `ChimeIn.app` bundle.

To verify any local or release `.dmg` without installing it, run `./scripts/ci-macos-dmg.sh verify /absolute/path/to/image.dmg` from the matching checkout on an Apple Silicon Mac.

## Rehearse without credentials

Use a clean checkout at the proposed commit. Set `TAG` to the exact proposed tag and `SHA` to the reviewed 40-character commit ID. For the current checkout, obtain the ID with `git rev-parse HEAD`. The tag must still be absent and Unreleased must be empty.

```bash
./scripts/prepare-macos.sh "$TAG" "$SHA"
```

The script runs locked workspace and macOS tests, reuses [package.sh](../apps/macos/package.sh) in release mode with ad-hoc signing (`-`), builds the unsigned `.pkg` via [package-pkg.sh](../apps/macos/package-pkg.sh) and the wrapping `.dmg` via [package-dmg.sh](../apps/macos/package-dmg.sh), and validates the produced `.dmg` with [ci-macos-dmg.sh](../scripts/ci-macos-dmg.sh). A cold build downloads pinned NSH, `librime`, and Cargo dependencies. Missing Silero weights are fetched and SHA-256 verified via [macos-vad.sh](../scripts/macos-vad.sh). Use a fresh checkout for review because packaging reuses ignored build inputs under `apps/macos/out` and replaces its local app. No install, developer account, notarization or release write is involved.

Each success prints a fresh `dist/<tag>-<sha>.<suffix>` directory with `ChimeIn-<tag>-macos-arm64-adhoc.zip`, `ChimeIn-<tag>-macos-arm64-adhoc.pkg`, `ChimeIn-<tag>-macos-arm64-adhoc.dmg`, `ReleaseNotes.md` and `SHA256SUMS`. Run `shasum -a 256 -c SHA256SUMS` there. Notes include only the matching changelog section, build, SHA and platform. Review them for accuracy.

To rehearse on GitHub-hosted macOS, run **macOS release checks** manually on `main` in `NoSugarCoffee/ChimeIn` with the proposed tag. The `candidate` job checks out the dispatch SHA and runs the same script without uploading or publishing the files. Pushes and PRs do not trigger this job.

## Automated notarized GitHub Releases

[Publish macOS release](../.github/workflows/release-publish.yml) builds, signs, Apple-notarizes, staples, verifies, and publishes macOS release artifacts whenever the owner pushes a `v*` tag (or manually dispatches the workflow against an existing `v*` tag). The workflow never creates tags and refuses to overwrite an existing GitHub Release.

### Required GitHub Environment Secrets (`environment: release`)

Configure a protected GitHub Actions environment named `release` (recommended: required owner reviewer and tag deployment policy `v*`) with these secrets:

| Secret | Required | Purpose |
|---|---|---|
| `MACOS_APP_CERT_P12_BASE64` | Yes | Base64-encoded `.p12` containing the `Developer ID Application` certificate and private key |
| `MACOS_APP_CERT_PASSWORD` | Yes | Export password for `MACOS_APP_CERT_P12_BASE64` |
| `MACOS_INSTALLER_CERT_P12_BASE64` | Yes | Base64-encoded `.p12` containing the `Developer ID Installer` certificate and private key |
| `MACOS_INSTALLER_CERT_PASSWORD` | Yes | Export password for `MACOS_INSTALLER_CERT_P12_BASE64` |
| `APPLE_NOTARY_KEY_P8_BASE64` | Yes | Base64-encoded App Store Connect API private key (`.p8`) for `xcrun notarytool` |
| `APPLE_NOTARY_KEY_ID` | Yes | App Store Connect API Key ID |
| `APPLE_NOTARY_ISSUER_ID` | Yes | App Store Connect API Issuer UUID |
| `HOMEBREW_TAP_TOKEN` | Optional | Fine-grained token with `contents: write` on `NoSugarCoffee/homebrew-tap` to dispatch Cask updates on stable releases |

The workflow imports the certificates into an ephemeral Keychain under `$RUNNER_TEMP`, deletes the Keychain and decoded key files in an `if: always()` step, and publishes five verified assets for tag `vX.Y.Z`:

- `ChimeIn-vX.Y.Z-macos-arm64.pkg` — signed (`Developer ID Installer`), notarized, stapled, non-relocatable installer targeting `/Library/Input Methods/ChimeIn.app` (with `preinstall` and `postinstall`).
- `ChimeIn-vX.Y.Z-macos-arm64.dmg` — signed (`Developer ID Application`), notarized, stapled read-only disk image wrapping `Install ChimeIn.pkg`, `Uninstall ChimeIn.command`, and `README.txt`.
- `ChimeIn-vX.Y.Z-macos-arm64.zip` — archive of the signed (`Developer ID Application`, `--options runtime --timestamp`), notarized, and stapled `ChimeIn.app` bundle.
- `ReleaseNotes.md` — versioned release notes extracted from `CHANGELOG.md`.
- `SHA256SUMS` — SHA-256 digests covering the `.pkg`, `.dmg`, `.zip`, and `ReleaseNotes.md`.

Prerelease tags (`-beta.N`, `-rc.N`) are published with `--prerelease` and do not dispatch Homebrew Tap updates.

### Publishing a release

1. Confirm owner approval for the exact tag, build, `main` SHA, and `CHANGELOG.md` notes, and confirm `## Unreleased` is empty and all four [CI jobs](../.github/workflows/ci.yml) are green on that SHA.
2. Create an annotated tag at that SHA and push only that tag (never force-push):

```bash
git tag -a "$TAG" "$SHA" -m "ChimeIn $TAG"
git push origin "$TAG"
```

3. Approve the `release` environment deployment gate in GitHub Actions if required, wait for **Publish macOS release** to finish, and spot-check the published GitHub Release assets and `SHA256SUMS`.

## Manual signing and notarization (local fallback)

When signing on a trusted Mac instead of GitHub Actions, keep credentials out of source, logs, and artifacts and reuse the repository packaging scripts so `BundleIsRelocatable=false`, `preinstall`, `postinstall`, and DMG verification stay identical to CI. Set `IDENTITY` to `Developer ID Application: ...`, `INSTALLER_IDENTITY` to `Developer ID Installer: ...`, and `PROFILE` to a `notarytool` Keychain profile.

```bash
# 1. Build and sign ChimeIn.app (package.sh automatically enables --options runtime --timestamp
#    for Developer ID Application identities), then notarize and staple the app bundle.
CHIMEIN_SIGN_IDENTITY="$IDENTITY" CHIMEIN_PROFILE=release ./apps/macos/package.sh
app=apps/macos/out/ChimeIn.app
cargo run --locked -p chimein-release -- bundle "$PWD/$app"
ditto -c -k --keepParent "$app" submission.zip
xcrun notarytool submit submission.zip --keychain-profile "$PROFILE" --wait
rm -f submission.zip
xcrun stapler staple "$app"
xcrun stapler validate "$app"
codesign --verify --deep --strict "$app"
spctl --assess --type execute --verbose=4 "$app"

# 2. Pack the stapled app archive for Nix / manual users.
archive="ChimeIn-$TAG-macos-arm64.zip"
ditto -c -k --keepParent "$app" "$archive"

# 3. Build, notarize, and staple the non-relocatable .pkg via package-pkg.sh.
pkg="ChimeIn-$TAG-macos-arm64.pkg"
CHIMEIN_PKG_APP="$PWD/$app" CHIMEIN_INSTALLER_SIGN_IDENTITY="$INSTALLER_IDENTITY" \
  CHIMEIN_PKG_OUT="$PWD/$pkg" ./apps/macos/package-pkg.sh
xcrun notarytool submit "$pkg" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$pkg"
xcrun stapler validate "$pkg"
pkgutil --check-signature "$pkg"
spctl --assess --type install --verbose=4 "$pkg"

# 4. Build, notarize, staple, and verify the .dmg wrapping Install ChimeIn.pkg via package-dmg.sh.
dmg="ChimeIn-$TAG-macos-arm64.dmg"
CHIMEIN_SIGN_IDENTITY="$IDENTITY" CHIMEIN_DMG_PKG="$PWD/$pkg" \
  CHIMEIN_DMG_OUT="$PWD/$dmg" CHIMEIN_DMG_VOLUME_NAME="ChimeIn $TAG" \
  ./apps/macos/package-dmg.sh
xcrun notarytool submit "$dmg" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
./scripts/ci-macos-dmg.sh verify "$PWD/$dmg"

# 5. Write checksums.
shasum -a 256 "$pkg" "$dmg" "$archive" ReleaseNotes.md > SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

## Recovery

Stop at the first failure. Inspect the error or notarization log in a trusted location. Restore only the interrupted version edits from a known clean copy, retain pending notes, and rerun checks. Retry transient failures in fresh output directories. If a tag exists, verify its commit and any draft assets before resuming an authorized incomplete release. Never move a tag, replace published bytes or reuse a version for different code.

For a shipped regression, alert the owner, mark the release affected and direct users to the previous verified, notarized build. Before replacement, quit ChimeIn, preserve preferences, dictionary and models, and check data compatibility. Restore the previous input method bundle at `/Library/Input Methods/ChimeIn.app`. Verify live microphone and Accessibility grants, input source, settings and dictation after relaunch (M70/M90). If rollback would lose data, suspend distribution and ship a forward fix with a higher version and build through the same gates.
