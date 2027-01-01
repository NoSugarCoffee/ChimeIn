# ChimeIn macOS releases

Run commands from the repository root. Version checks need stable Rust and Git. Packaging needs an Apple Silicon Mac, Xcode tools, Rust 1.97 or newer, CMake, and the Tingting system voice. Use the same Rust and CMake installations on PATH for the entire run.

## Version contract

[apps/macos/Cargo.toml](../apps/macos/Cargo.toml) owns the product version in `package.version` and the build number in `package.metadata.chimein.build`. The standalone `chimein-macos` entry in its Cargo.lock uses the full version. The app and its bundled input method always ship together.

| Field | Stable example | Prerelease example |
|---|---|---|
| Cargo version | `1.2.3` | `1.2.3-rc.1` |
| Git tag | `v1.2.3` | `v1.2.3-rc.1` |
| Both CFBundleShortVersionString values | `1.2.3` | `1.2.3` |
| Both CFBundleVersion values | `43` | `42` |

Use SemVer major for incompatible changes, minor for compatible features, patch for fixes. While major is zero, flag breaking changes explicitly and advance minor. Use only `-beta.N` and `-rc.N` with positive decimal N, in that order before stable. Skip either phase when appropriate. Omit leading zeros and `+metadata`. Every new version, including promotion to stable, advances the single build counter by one. Reserve 1–9999 for this integer scheme and revise it before exhaustion. Rehearsing the same commit keeps both values.

The core library follows the root workspace version independently. Update both lockfiles when the path dependency changes. The unpublished release utility has its own fixed version. Product milestones, schema numbers, models and vendored dependencies have separate lifecycles.

## Prepare a version change

1. Add user-visible changes under `## Unreleased` in [CHANGELOG.md](../CHANGELOG.md). Include compatibility, upgrade steps, privacy or permission changes and known issues when relevant. Use bullet points and reserve level-two headings for versions. Preserve published entries.
2. Start with current main and all tags. After agreeing on the version, run the following with `VERSION` set to the bare SemVer. For stable promotion, summarize changes since the previous stable release, including changes already covered by prereleases.

```bash
cargo run --locked -p chimein-release -- check
cargo run --locked -p chimein-release -- set "$VERSION"
cargo run --locked -p chimein-release -- check "$(git rev-parse origin/main)"
git diff -- apps/macos CHANGELOG.md
```

3. Review the manifest, app lock entry, both plists and rolled changelog section together. Submit them as one change. The tool rejects drift, empty pending notes, reused or lower versions and known tag conflicts. It never creates a tag. Check the remote separately before shipping. For routine development use `check` alone.

The [version job](../.github/workflows/release.yml) checks PRs and branch pushes against the base or previous tip, falling back to main on branch creation. It also runs fixture tests. Keep all four [CI jobs](../.github/workflows/ci.yml) green, including native checks with the disposable CI Keychain.

## Rehearse without credentials

Use a clean checkout at the proposed commit. Set `TAG` to the exact proposed tag and `SHA` to the reviewed 40-character commit ID. For the current checkout, obtain the ID with `git rev-parse HEAD`. The tag must still be absent and Unreleased must be empty.

```bash
./scripts/prepare-macos.sh "$TAG" "$SHA"
```

The script runs locked workspace and macOS tests, reuses [package.sh](../apps/macos/package.sh) in release mode and forces ad-hoc signing (`-`) even on a developer Mac. A cold build downloads pinned NSH and Cargo dependencies. Missing Silero weights come from the [pinned Handy revision](upstream/HANDY_LEDGER.md) and must match the script's SHA-256. Use a fresh checkout for review because packaging reuses ignored build inputs under `apps/macos/out` and replaces its local app. No install, developer account, notarization or release write is involved.

Each success prints a fresh `dist/<tag>-<sha>.<suffix>` directory with `ChimeIn-<tag>-macos-arm64-adhoc.zip`, `ReleaseNotes.md` and `SHA256SUMS`. Run `shasum -a 256 -c SHA256SUMS` there. The script reopens the ZIP and checks both bundle IDs, versions, arm64 executables, absence of /Users runtime search paths, Silero digest, and ad-hoc signatures for the app, helper and bundled dylibs. Notes include only the matching changelog section, build, SHA and platform. Review them for accuracy.

For CI, run **macOS release checks** manually on **main** in NoSugarCoffee/ChimeIn with the proposed tag. The candidate job checks out the dispatch SHA and retains the rehearsal files as a workflow artifact for seven days. No branch push, PR or tag triggers that job. There is no publishing job.

## Distribute only with owner approval

1. Record owner approval for the exact tag, build, main SHA, release channel and notes. Verify a fresh checkout against upstream main, tags and GitHub Releases including drafts. Stop on any collision or missing CI evidence. Rehearse that SHA. Complete the [product gates](mac-v1-spec.md#s8) and applicable [acceptance cases](mac-acceptance-register.csv), including real permissions, IMK, clean install, upgrade and rollback. Confirm third-party notices and redistribution rights for every bundled resource.
2. Use a trusted signing Mac with the approved Developer ID Application identity and a Keychain profile for notarization. Local Apple Development signatures support development and TCC continuity. Neither they nor ad-hoc signatures qualify for distribution. Keep credentials out of source, logs, workflow inputs and artifacts.
3. Use Bash with `set -euo pipefail` for the signing and notarization commands. In a fresh directory on that Mac, stage a copy of the verified app from the exact rehearsal ZIP. Sign all nested code inside out, then the outer app. Set `IDENTITY` to the approved certificate identifier and `PROFILE` to the Keychain profile name. Run each step only after the previous one succeeds.

```bash
app=ChimeIn.app
helper="$app/Contents/Resources/ChimeIn Inline.app"
for item in "$helper" "$app"/Contents/Frameworks/*.dylib "$app"; do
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

5. Staple the ticket, validate Gatekeeper, then create a fresh final ZIP and checksum with the approved notes in the staging directory.

```bash
xcrun stapler staple "$app"
xcrun stapler validate "$app"
codesign --verify --deep --strict "$app"
spctl --assess --type execute --verbose=4 "$app"
archive="ChimeIn-$TAG-macos-arm64.zip"
ditto -c -k --keepParent "$app" "$archive"
shasum -a 256 "$archive" ReleaseNotes.md > SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

6. Extract the final archive in a new location. Recheck signatures, stapling, Gatekeeper and launch on a clean Mac. From the approved source root run `cargo run --locked -p chimein-release -- bundle /absolute/path/to/ChimeIn.app`. Verify IDs `com.chimein.macos` and `com.chimein.inputmethod.Inline`. Record the final digest, notarization ID and owner sign-off.
7. Reconfirm the SHA, tag availability and approval immediately before publication. A maintainer creates an annotated tag at that SHA, pushes only that tag without force and verifies the remote peeled commit. Create a draft GitHub Release against that existing tag. Use the reviewed notes, attach only the final ZIP, notes and SHA256SUMS, mark beta/RC as prereleases and keep them off Latest. Verify the draft and attachments before manually publishing. Download and check the published bytes against the recorded digest.

## Recovery

Stop at the first failure. Inspect the error or notarization log in a trusted location. Restore only the interrupted version edits from a known clean copy, retain pending notes, and rerun checks. Retry transient failures in fresh output directories. If a tag exists, verify its commit and any draft assets before resuming an authorized incomplete release. Never move a tag, replace published bytes or reuse a version for different code.

For a shipped regression, alert the owner, mark the release affected and direct users to the previous verified, notarized build. Before replacement, quit the app and helper, preserve preferences, dictionary and models, and check data compatibility. Restore the previous bundle and matching helper at the same paths. Verify live microphone and Accessibility grants, input source, settings and dictation after relaunch (M70/M90). If rollback would lose data, suspend distribution and ship a forward fix with a higher version and build through the same gates.
