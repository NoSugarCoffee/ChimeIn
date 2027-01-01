## Summary

<!-- Describe what changed and why. -->

## Related Issue

<!-- Link related issues if applicable, e.g. Closes #123 -->

## Verification

<!-- List the exact verification commands you ran (for example `cargo test -p chimein-core`, `./apps/macos/test-native.sh`, `python3 scripts/check-verify-skill.py`, or isolated `verify-chimein` runs). Attach screenshots or recordings for UI changes. -->

- [ ] Core checks (`cargo fmt -p chimein-core -- --check`, `cargo clippy -p chimein-core --all-targets -- -D warnings`, `cargo test -p chimein-core`)
- [ ] iOS adapter boundary (`rustc --edition 2021 --test apps/ios/tests/boundary.rs -o /tmp/check-ios-boundary`, `/tmp/check-ios-boundary`) — if iOS code changed
- [ ] macOS native / Rust checks (`./apps/macos/test-native.sh`, `(cd apps/macos && cargo test --locked --release)`) — if macOS code changed
- [ ] Repository hygiene scripts (`python3 scripts/check-verify-skill.py`, `python3 -B scripts/test-verify-skill.py -v`, `python3 -B scripts/test-notices.py -v`)
- [ ] Screenshots / recordings attached — if UI changed

## Checklist

- [ ] PR title follows Conventional Commits on a single line (e.g. `feat(macos): ...`, `fix(core): ...`, `docs: ...`).
- [ ] Privacy and product boundaries are preserved: audio stays on-device, cloud text processing is opt-in per feature, post-processing remains strictly non-agent, and cross-app delivery uses generic OS capabilities without per-app hacks.
- [ ] License hygiene is preserved: dependencies and bundled assets are MIT-compatible, no GPL-3.0 assets are bundled, and `THIRD_PARTY_NOTICES.md` is updated if applicable.
- [ ] Documentation and tests are updated as needed.
