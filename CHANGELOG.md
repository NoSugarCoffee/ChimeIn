# ChimeIn for macOS

## Unreleased

- refactor(macos): consolidate ChimeIn into a pure native macOS IME (`ActivationPolicy::Accessory` with zero Dock icon and zero standalone `NSStatusBar` menu bar icon), enrich the native IMK input source menu (Chinese/English mode toggle, dictation status, Start/Stop Dictation, Settings, Permissions, and `语言 / Language`), add a non-blocking `flock` single-instance lock (`app_data_dir()/chimein.lock`) forwarding `SHOW_SETTINGS`/`SHOW_PERMISSIONS`, unify CLI `LaunchMode` parsing, deduplicate `register_input_source` in `chimein_macos`, localize Settings/Practice window titles (`茶米输入法` / `ChimeIn`), completely remove the redundant "Last Successful Result" recovery slot/UI while preserving PR #97 auto-copy on delivery failure and 5-minute failed drafts, and prune dead `i18n` methods and `--showcase`
- feat(macos): consolidate Settings into 4 Material 3 left-rail panes (Dictation, Text Processing, Dictionary, Speech Models), split Auto Polish and Voice Commands with single-switch explicit per-feature consent confirmation, move BYOK connection management and cloud revocation into Text Processing, fix `llm.rs` local-cleanup + cloud-proofread task planning, harden atomic consent/revocation persistence with fail-closed recovery, propagate Keychain delete errors, and safely migrate legacy preferences without increasing cloud sending
- fix(edit-learning): eliminate unusable post-dictation and typing-habit dictionary suggestions with four-layer high-precision filtering — generic AX placeholder/clear/pre-insertion-reversion and IME-composing quiescence guards, trailing-punctuation continuation and CJK word-boundary expansion, bundled Apache-2.0 Pinyin phonetic and word-frequency gates, two-observation staging with automatic v1-to-v2 legacy cleanup, and full-commit/frequency guards for ChimeIn Inline typing habits

## 0.21.0

- perf(macos): add native CoreAudio HAL fast capture path (P1) with lock-free `rtrb` ring buffer, RT-safe consumer wakeup, 93-tap linear-phase 3:1 FIR decimation (48 kHz to 16 kHz, < 1 ms group delay), immediate `Event::Ready` on the first audio callback, immediate HUD repaint, deterministic stream close, `DeviceIsAlive` disconnect detection, and seamless fallback to `handy-recorder` for unsupported formats (cutting `open` → `Ready` from 150–197 ms to 60–84 ms on Apple Silicon)
- feat(theme): add declarative `chimein_core::theme` appearance layer (`SystemNative` default + `ChamiWarmPaper`) shared across iOS and macOS, rebuild the iOS keyboard with authentic iPhone QWERTY proportions, Light/Dark palettes, 1pt keycap shadows, SF Symbols, tactile letter press pop-up callout, and synced appearance updates, fix the iOS host `Transcript` card layout overlap inside a scrollable container, and upgrade the macOS inline candidate panel to native `NSVisualEffectView` frosted glass
- perf(macos): eliminate dictation startup critical-path waste (P0) by parallelizing Accessibility target snapshots with audio capture start, deduplicating AX IPCs (-58% to -65%), caching microphone permission and event-driven device lists, short-circuiting system-default device lookup, making edit-learning flush non-blocking, reusing the Silero VAD session across dictations, preserving the warm ASR worker on recording-phase cancel, and rescuing crisp single-syllable voiced utterances at stop
- fix(macos): update OpenRouter and Gemini default model presets to live Gemini 3.8 Flash and surface sanitized HTTP error messages on connection failures

## 0.20.0

- feat(macos): add confirmed Uninstall (`卸载`) for downloaded local speech models with on-disk size reporting, strict managed-directory path safety, graceful worker unload, and automatic fallback or unselected state recovery
- fix(macos): tolerate Chromium/Electron `AXSelectedTextRanges` `-25200` errors, support multiline `Shift+Return` insertion on web editors (and single-line newline collapsing), harden AX focus watching and non-inline Unicode routing, align LLM write permits to 12 s, add privacy-safe delivery diagnostic logging, and automatically copy non-secure failed/unconfirmed writes to the local clipboard (`⌘V` to paste) while preserving secure/cancel/empty/lock/success boundaries

## 0.19.1

- fix(macos): disable bundle relocation in the native Input Method pkg installer so PackageKit always installs into `/Library/Input Methods/ChimeIn.app`

## 0.19.0

- feat(core): drop a trailing statement period for mid-sentence insertion, single-line fields, and the optional Omit trailing period switch
- fix(macos): replace blocking BYOK alert modal with native NSH cloud connection editor, add OpenRouter first-class preset and recommended models, and remove Ollama UI entry points

## 0.18.0

- feat(macos): ship ChimeIn as the native Input Method bundle and pkg installer. The input-method bundle identifier is `com.chimein.inputmethod.chimein` so macOS lists it; settings, dictionaries, models, and Keychain items stay under `com.chimein.macos`.

## 0.17.1

- fix(macos): rename dictation shortcut labels to Push to talk and Hands-free dictation

## 0.17.0

- feat(macos): enable Qwen3-ASR Live Preview by default and steady preview punctuation

## 0.16.1

- fix(macos): copy dictation to the clipboard when focus is not in an editor
- fix(macos): insert dictation into a focused ChimeIn editor outside the practice pad

## 0.16.0

- feat(core): suggest repeated Inline pinyin choices for the personal dictionary
- fix(ios): keep the keyboard alive when UIKit returns a nil document id

## 0.15.0

- feat(ios): add Space long-press dictation with warm background host session

## 0.14.0

- feat(macos): learn personal dictionary suggestions from post-dictation edits

## 0.13.0

- feat(macos): support importing custom local Rime dictionaries with safe fallback
- feat(ios): complete 26-key librime Pinyin keyboard UI and voice loop
- feat(macos): add opt-in live preview streaming for Qwen3-ASR

## 0.12.0

- feat(ios): add lightweight host model downloads and unified IME bridge foundation
- feat(macos): add on-demand mic level meter and hotplug recovery
- feat(macos): upgrade ChimeIn Inline into unified librime IME with NSPanel candidates

## 0.11.0

- feat(core): expand built-in IT and developer terminology dictionary
- feat(macos): reorganize settings navigation with inline consent
- feat(core): add local auto-spacing between Chinese, English, and numbers
- feat(core): add TypingEngine contract and librime BSD-3-Clause backend with Apache-2.0 rime-pinyin-simp dictionary
- feat(macos): support key-combination dictation shortcuts

## 0.10.0

- fix(macos): eliminate flicker when switching settings tabs
- feat(macos): expand curated ASR catalog and split installed models

## 0.9.0

- feat(core): strengthen bilingual writing and translation prompts

## 0.8.0

- feat(macos): unify the settings design

## 0.7.0

- feat(macos): compare and download speech models from dictation
- fix(packaging): preserve handy attribution and bundle third-party notices

## 0.6.0

- feat(macos): copy final dictation when no editor is focused
- feat(macos): put shortcuts first and keep practice in setup and help

## 0.5.1

- fix(ios): use read-only app group access for keyboard candidates
- fix(macos): start dictation without waiting for preview initialization
- fix(macos): distinguish blocked insertions from unconfirmed writes

## 0.5.0

- feat(ios): insert short-lived dictation candidates with a custom keyboard
- fix(macos): show the app version in settings
- feat(macos): record dictation shortcuts inline on release
- fix(macos): enable live preview only after a streaming model loads
- feat(ios): add offline iphone dictation with editable transcripts
- fix(macos): preserve delivery during verified hold shortcut repeats

## 0.4.0

- feat(dictionary): add local developer terms and reviewed imports without sharing vocabulary
- feat(macos): guide first dictation with a labeled navigation rail

## 0.3.0

- feat(macos): switch interface language from the status menu
- fix(macos): show the result of each privacy permission recheck
- fix(macos): distinguish product milestones from app versions

## 0.2.1

- fix(macos): restore cross-app dictation and move the native shell to Rust

## 0.2.0

- Organize, proofread or translate text with optional writing tools. Remote processing requires explicit consent for each feature and destination.
- Save preferred spellings and aliases in a personal dictionary.
- Check web editor readback after placeholder text clears.

## 0.1.0

- Dictate locally on Apple Silicon with optional inline input and draft recovery.
