# Post-Dictation Edit Learning Noise & Placeholder Leakage

## Symptom

Real-world macOS usage filled the Dictionary tab's **Suggested from edits** (`改字学习建议`) queue with 100% unusable suggestions — including editor placeholders (`"好了" → "Add a comment…"`, `"事情" → "Ask anything, @ or /"`), pure punctuation (`"。" → "说 let your mind ch"`), single-character CJK fragments and particles (`"滑" → "删除"`, `"吗" → "te"`), single-letter ASCII splits (`"i" → "Ask"`), and half-typed typos (`"chaiming" → "chimr mzing"`, `"Chaimy" → "Cheim, my"`). Because `PersonalDictionary::apply` uses case-insensitive ASCII matching and boundary-free CJK substring matching, accepting several of those suggestions would corrupt future dictation.

## Root Causes

Five defects compounded across the macOS Accessibility watch and core diff pipeline:

1. **Editor placeholder leakage after send + `large_rewrite()` blind spot (`<= 8` chars):** In Chromium/Electron/TipTap/ProseMirror and AppKit composers, pressing Enter sends a message while keeping focus on the same `AXUIElement`, whose empty-state placeholder (often rendered via CSS `::before`) is exposed directly in `AXValue`. `ax.rs` only read `AXValue` without checking `AXPlaceholderValue`, `AXNumberOfCharacters`, or pre-insertion value reversion, and `edit_learning.rs` skipped `large_rewrite()` whenever `original.chars().count() <= 8`.
2. **Hard 9-second cutoff without quiescence or IME composition checks:** `edit_learn.rs` evaluated `AXValue` at a fixed 9 s wall-clock timer (and immediately on focus loss or next dictation) without verifying value/keydown quiescence or checking `AXMarkedTextRange`, slicing mid-word and mid-Pinyin-preedit text.
3. **Trailing-period deletion breaking `is_continuation()` + pure-punctuation `wrong`:** Because ChimeIn appends trailing sentence punctuation by default, backspacing `"。"` and continuing to type broke `edited.starts_with(original)`, producing `("。", "<continuation>")`. `punctuation_or_space_only()` only compared alphanumeric-stripped equality (`"" != "text"`), letting pure punctuation pass as `wrong`.
4. **Character-level CJK diffing without word-boundary expansion or phonetic similarity:** Tokenizing CJK character-by-character extracted unsafe 1-char fragments (`"滑"`, `"吗"`) and sliced legitimate CJK homophone fixes (`"打开非书" → "打开飞书"`) into dangerous 1-char rules (`"非" → "飞"`). Without phonetic similarity or frequency checks, unrelated semantic rewrites passed unchecked.
5. **Immediate promotion at `seen_count == 1` + latent `typing_habit` flaws:** One-off typing typos surfaced immediately into `pending`. Separately, `inline_ime.rs` emitted typing habits on partial-prefix commits (`next: Some(_)`), comparing a committed prefix against the full-preedit page-0 candidate, and `typing_habit.rs` did not block 1-char or high-frequency everyday displaced words (`"是" → "事"`, `"时间" → "事件"`).

## Fix

Implemented a four-layer, zero-per-app-hardcoding defense:

- **Layer 1 — AX & Watch Lifecycle Guards (`apps/macos/src/mac/{ax,delivery,edit_learn,shortcuts}.rs`):** Capture a local SHA-256 fingerprint of pre-insertion `AXValue` right before writing; read `AXValue`, `AXPlaceholderValue`, `AXNumberOfCharacters`, and `AXMarkedTextRange` in a single pass; cancel the watch immediately on clear/placeholder/reversion (preserving any prior quiescent edit made before sending); and require `>= 1.6 s` of value/keydown quiescence with no active IME preedit before capturing.
- **Layer 2 — Span Alignment & Token-Shape Discipline (`crates/chimein-core/src/edit_learning.rs`):** Cap span growth when either anchor is empty; strip trailing punctuation in `is_continuation()`; restrict 0-LCS full replacement to clean single terms; cap hunk scatter (`<= 2` overall, `<= 1` for `<= 16` chars); expand 1-char CJK diffs to word boundaries (`非书 → 飞书`, `布署 → 部署`); and enforce strict term punctuation, min-length (`>= 2`), word-count, and length-ratio bounds.
- **Layer 3 — Phonetic & Frequency Gate (`crates/chimein-core/src/phonetics.rs`, `build.rs`):** Compile a compact, deterministic static Pinyin + word-frequency table from the bundled Apache-2.0 `crates/chimein-rime/data/pinyin_simp.dict.yaml` (zero new runtime crates). Enforce differing-character fuzzy Pinyin similarity (`>= 0.75`) for CJK→CJK, normalized edit/phonetic similarity (`>= 0.55`) for EN→EN, cross-script phonetic/proper-noun plausibility for CJK↔EN, and high-frequency protection for `wrong` (`>= 10,000` for voice edits, `>= 5,000` for typing habits).
- **Layer 4 — Two-Stage Observation Staging, Typing-Habit Hardening & Schema v2 Cleanup (`edit_learning.rs`, `typing_habit.rs`, `inline_ime.rs`):** Stage general voice edits in a bounded hidden `observed` buffer (`MAX_OBSERVED = 100`, 30-day TTL) and promote to `pending` at `seen_count >= 2` (fast-tracking exact ASCII case/spacing proper-noun fixes such as `github → GitHub`). Restrict `typing_habit` emission to completed compositions (`next: None`). Re-validate and migrate legacy v1 `pending` queues on load without suppressing valid future pairs in `dismissed`.

## Regression Tests

- `crates/chimein-core/src/phonetics.rs`: verifies bundled Pinyin/weight lookups and separation between genuine ASR misrecognitions and semantic rewrites.
- `crates/chimein-core/src/edit_learning.rs`: verifies all 13 anonymized live failure patterns are blocked, legacy v1→v2 load purges invalid entries without modifying `dismissed`, 1-char CJK homophone edits expand to full word boundaries, and 2-observation staging + 30-day expiry work deterministically.
- `crates/chimein-core/tests/typing_habit_loop.rs` & `apps/macos/src/inline_ime.rs`: verifies partial-prefix commits, 1-char CJK picks, and high-frequency displaced homophones never queue as voice aliases.
- `apps/macos/src/mac/{ax,edit_learn}.rs`: verifies placeholder/reversion cancellation, edit-then-send preservation, and mid-typing / active-IME rejection.
