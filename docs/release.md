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

## Verify a test DMG

The [macOS app job](../.github/workflows/ci.yml) builds and verifies an Apple Silicon test DMG on GitHub-hosted macOS for owner pushes to `main` and owner-triggered, owner-authored PRs from this repository to `main`. For PRs it builds GitHub's test merge commit. External PRs and manual CI runs skip packaging. CI does not upload the DMG.

CI checks the HFS+ filesystem against the staging directory, verifies the compressed image and mounts it read-only. It checks the Applications link, copies the input method bundle to a temporary directory and validates `ChimeIn.app`, including its ad-hoc signature. The distributable installer is the `.pkg` produced by `apps/macos/package-pkg.sh`, which installs `/Library/Input Methods/ChimeIn.app`.

To verify a local image without installing it, run `./scripts/ci-macos-dmg.sh verify /absolute/path/to/image.dmg` from the matching checkout on an Apple Silicon Mac.

## Rehearse without credentials

Use a clean checkout at the proposed commit. Set `TAG` to the exact proposed tag and `SHA` to the reviewed 40-character commit ID. For the current checkout, obtain the ID with `git rev-parse HEAD`. The tag must still be absent and Unreleased must be empty.

```bash
./scripts/prepare-macos.sh "$TAG" "$SHA"
```

The script runs locked workspace and macOS tests, reuses [package.sh](../apps/macos/package.sh) in release mode and forces ad-hoc signing (`-`) even on a developer Mac. A cold build downloads pinned NSH and Cargo dependencies. Missing Silero weights come from the [pinned Handy revision](upstream/HANDY_LEDGER.md) and must match the script's SHA-256. Use a fresh checkout for review because packaging reuses ignored build inputs under `apps/macos/out` and replaces its local app. No install, developer account, notarization or release write is involved.

Each success prints a fresh `dist/<tag>-<sha>.<suffix>` directory with `ChimeIn-<tag>-macos-arm64-adhoc.zip`, `ReleaseNotes.md` and `SHA256SUMS`. Run `shasum -a 256 -c SHA256SUMS` there. The script reopens the ZIP and checks bundle ID `com.chimein.inputmethod.chimein`, versions, arm64 executables `chimein` and `ChimeInIME`, absence of /Users runtime search paths, Silero digest, and ad-hoc signatures for the app and bundled dylibs. Notes include only the matching changelog section, build, SHA and platform. Review them for accuracy.

To rehearse on GitHub-hosted macOS, run **macOS release checks** manually on `main` in `NoSugarCoffee/ChimeIn` with the proposed tag. The `candidate` job checks out the dispatch SHA and runs the same script without uploading or publishing the files. Pushes and PRs do not trigger this job.

## Distribute only with owner approval

1. Record owner approval for the exact tag, build, main SHA, release channel and notes. Verify a fresh checkout against upstream main, tags and GitHub Releases including drafts. Stop on any collision or missing CI evidence. Rehearse that SHA. Complete the [product gates](mac-v1-spec.md#s8) and applicable [acceptance cases](mac-acceptance-register.csv), including real permissions, IMK, clean install, upgrade and rollback. Confirm third-party notices and redistribution rights for every bundled resource.
2. Use a trusted signing Mac with the approved Developer ID Application identity, Developer ID Installer identity, and a Keychain profile for notarization. Local Apple Development signatures support development and TCC continuity. Neither they nor ad-hoc signatures qualify for distribution. Keep credentials out of source, logs, workflow inputs and artifacts.
3. Use Bash with `set -euo pipefail` for the signing and notarization commands. In a fresh directory on that Mac, stage a copy of the verified input method bundle from the exact rehearsal ZIP. Sign nested code inside out, then the outer app. Set `IDENTITY` to the approved Developer ID Application certificate identifier, `INSTALLER_IDENTITY` to the approved Developer ID Installer certificate identifier, and `PROFILE` to the Keychain profile name. Run each step only after the previous one succeeds.

```bash
app=ChimeIn.app
for item in "$app"/Contents/MacOS/ChimeInIME "$app"/Contents/MacOS/chimein "$app"/Contents/Frameworks/*.dylib "$app"; do
  [[ -e "$item" ]] || continue
  codesign --force --options runtime --timestamp --sign "$IDENTITY" "$item"
  codesign --verify --deep --strict "$item"
  codesign -dvvv "$item"
done
```

4. Inspect every result for the approved Developer ID Application authority, TeamIdentifier, secure timestamp and hardened runtime. Stop on any mismatch or incomplete loop. Review entitlements and linked libraries. Only with authorization to submit to Apple, run the following and require **Accepted** before stapling.

```bash
ditto -c -k --keepParent "$app" submission.zip
xcrun notarytool submit submission.zip --keychain-profile "$PROFILE" --wait
```

5. Staple the ticket to the app, validate Gatekeeper, then build the signed `.pkg` from the final stapled app (payload root `Library/Input Methods/ChimeIn.app`), notarize and staple the `.pkg`, verify both artifacts, and write checksums with the approved notes in the staging directory.

```bash
xcrun stapler staple "$app"
xcrun stapler validate "$app"
codesign --verify --deep --strict "$app"
spctl --assess --type execute --verbose=4 "$app"

# Build the installer from the notarized and stapled app, signed with Developer ID Installer.
pkg_stage=$(mktemp -d)
mkdir -p "$pkg_stage/root/Library/Input Methods" "$pkg_stage/scripts"
ditto "$app" "$pkg_stage/root/Library/Input Methods/ChimeIn.app"
cp apps/macos/pkg-scripts/postinstall "$pkg_stage/scripts/postinstall"
chmod 755 "$pkg_stage/scripts/postinstall"
VERSION="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
BUILD="$(plutil -extract CFBundleVersion raw "$app/Contents/Info.plist")"
pkgbuild --root "$pkg_stage/root" --identifier com.chimein.macos.pkg \
  --version "$VERSION" --install-location / --scripts "$pkg_stage/scripts" \
  "$pkg_stage/ChimeIn-component.pkg"
pkg="ChimeIn-$TAG-macos-arm64.pkg"
productbuild --sign "$INSTALLER_IDENTITY" --package "$pkg_stage/ChimeIn-component.pkg" "$pkg"
rm -rf "$pkg_stage"
xcrun notarytool submit "$pkg" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$pkg"
xcrun stapler validate "$pkg"
pkgutil --check-signature "$pkg"
spctl --assess --type install --verbose=4 "$pkg"

archive="ChimeIn-$TAG-macos-arm64.zip"
ditto -c -k --keepParent "$app" "$archive"
shasum -a 256 "$archive" "$pkg" ReleaseNotes.md > SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

6. Extract the final archive and inspect the notarized, stapled `.pkg` in a new location. Recheck signatures, stapling, Gatekeeper (`spctl --assess --type execute` on the app and `spctl --assess --type install` on the `.pkg`), and launch on a clean Mac. From the approved source root run `cargo run --locked -p chimein-release -- bundle /absolute/path/to/ChimeIn.app`. Verify ID `com.chimein.inputmethod.chimein`, executable `ChimeInIME`, and the localized names `茶米输入法` and `ChimeIn`. Record the final digests, notarization IDs and owner sign-off. Install the notarized and stapled `.pkg` to `/Library/Input Methods/ChimeIn.app`, then add the input source in System Settings → Keyboard → Input Sources.
7. Reconfirm the SHA, tag availability and approval immediately before publication. A maintainer creates an annotated tag at that SHA, pushes only that tag without force and verifies the remote peeled commit. Create a draft GitHub Release against that existing tag. Use the reviewed notes, attach only the final `.pkg`, ZIP, notes and SHA256SUMS, mark beta/RC as prereleases and keep them off Latest. Verify the draft and attachments before manually publishing. Download and check the published bytes against the recorded digest.

## Recovery

Stop at the first failure. Inspect the error or notarization log in a trusted location. Restore only the interrupted version edits from a known clean copy, retain pending notes, and rerun checks. Retry transient failures in fresh output directories. If a tag exists, verify its commit and any draft assets before resuming an authorized incomplete release. Never move a tag, replace published bytes or reuse a version for different code.

For a shipped regression, alert the owner, mark the release affected and direct users to the previous verified, notarized build. Before replacement, quit ChimeIn, preserve preferences, dictionary and models, and check data compatibility. Restore the previous input method bundle at `/Library/Input Methods/ChimeIn.app`. Verify live microphone and Accessibility grants, input source, settings and dictation after relaunch (M70/M90). If rollback would lose data, suspend distribution and ship a forward fix with a higher version and build through the same gates.
