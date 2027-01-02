# ChimeIn — macOS Milestone 1 Specification

**Status:** Active Milestone Spec · **Target:** macOS 14+ (Apple Silicon) · **UI Locales:** Simplified Chinese (`zh-Hans`) & English (`en`, follows system locale)

[Product identity](../PRODUCT.md) · [Design system](../DESIGN.md) · [Architecture](architecture.md) · [Feature map](feature-map.md) · [Comparable](comparable.md) · [Acceptance register](mac-acceptance-register.csv)

---

## 01 · Scope & Product Contract

ChimeIn Milestone 1 delivers a rock-solid, daily-usable local macOS dictation app built on our model-agnostic architecture. A person writing primarily in Chinese with embedded English names and technical terms can hold a shortcut, speak naturally, keep typing at the same caret, and decide when to send—while audio stays completely on-device.

### The Everyday Task

Place the caret after a short prefix in an empty Feishu chat draft. Hold the configured shortcut, wait for the listening waveform, and speak a mixed-language sentence containing English names, acronyms, and negation (for example, postponing a release pending Lisa's API check). Release the key, type a follow-up sentence manually, and send it yourself. ChimeIn preserves the negation, English terms, and surrounding text, then exits quietly without covering the chat or prompting for follow-up.

**Decisive safety case:** Switch to another empty chat before recognition finishes. Neither chat may receive text. The transcript is automatically copied to the local clipboard (`⌘V` to paste) and retained for 5 minutes as a backup draft in Settings, and the very next shortcut hold starts a fresh recording immediately—even if the user ignores that draft.

### Scope of Milestone 1 and Milestone 1.1

Milestone 1 ships a lean, ultra-reliable local dictation core with pluggable architecture seams (`SpeechRecognizer` and `TextProcessor` per [architecture.md](architecture.md)) already wired cleanly in place, deferring BYOK LLM text editing and personalization to Milestone 1.1.

| Milestone | Included Capabilities | Explicit Exclusions |
|---|---|---|
| **Milestone 1 · Mac Private Candidate** | Apple Silicon macOS 14+ native app (Rust + NSH + AppKit via objc2); `SpeechRecognizer` seam with the curated five-model local catalog (`Qwen3-ASR 0.6B` default, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, and optional `Nemotron 3.5 Streaming 0.6B` for Live Preview); `TextProcessor` seam wired to `PassthroughProcessor` (zero-latency raw output); custom Push to talk & Hands-free dictation shortcut recorder; microphone picker; bilingual `zh-Hans`/`en` UI; Material 3 Expressive Light & Dark HUD + **G-M3 B** native IMK input source icon; first-use onboarding & practice window; capability-driven single-write delivery (`MacAxShell` + the `ChimeIn` input method installed at `/Library/Input Methods/ChimeIn.app`); non-blocking 5-minute failed-draft recovery with PR #97 auto-copy; clean install, upgrade & rollback. | Cloud ASR; BYOK LLM connections; Smart Organization; English proofreading; explicit translation; Personal Dictionary; clipboard history; meetings; cross-device sync; Windows/iOS/Android clients. |
| **Milestone 1.1 · Voice Orca Text Processing** | `Connections` (OpenAI-compatible / Anthropic BYOK keys in Keychain) + per-feature fail-closed `Privacy` consent switches; local LLM `Smart Organization`; English grammar proofreading; explicit translation command; `Personal Dictionary` (preferred spellings & aliases). | Autonomous agent actions; silent cloud fallback; background sync without explicit opt-in. |
| **Later · Mobile & Sync** | iOS Keyboard Extension + Companion App; Android `InputMethodService`; opt-in preference & dictionary sync (excluding audio, drafts, keys, and permissions). | Shared desktop process assumptions on mobile ([ADR-0004](adr/0004-contracts-first-no-premature-cross-platform-sdk.md)). |

### Product Principles

1. **Keep the cursor in charge.** A click, focus change, or edit belongs to the user. ChimeIn never follows focus to another field to finish an old utterance.
2. **Preserve the speaker's intent.** Favor accurate mixed-language text. Keep names, acronyms, numbers, negation, and uncertainty intact.
3. **One utterance uses one recognizer.** Users may trade accuracy for real-time text via Live Preview, but a streaming preview is never silently rewritten by a second batch model.
4. **Make quiet states legible.** The capsule stays compact during capture and expands only when communicating real partial text or slow finalization.
5. **Zero terminal setup.** Model download, verification, shortcuts, and permission checks happen cleanly inside the app.
6. **No housekeeping.** Successful input ends quietly at the caret; failed drafts are recoverable on demand without blocking the next utterance.

<a id="non-goals"></a>

### Non-Goals Across All Releases (Non-Agent Boundary)

**ChimeIn helps people write; it is never a voice AI agent.** Spoken imperatives or questions are text content for the focused editor, never permission to execute actions.

| Spoken or Selected Content | Allowed Result | Strictly Forbidden |
|---|---|---|
| "Why is the build failing?" | Insert the question as editable text (even inside an AI chat box). | Answer it, browse the web, inspect logs, or submit the prompt. |
| "Tell Lisa the launch is delayed." | Insert the sentence into the captured field. | Look up Lisa, switch chats, or press Send/Return. |
| "Remind me at 3 PM to renew my passport." | Produce editable text. | Create a reminder, calendar event, or background task. |
| "First, email the team. Second, ship the build." | In Milestone 1.1 with Smart Organization enabled, format as a two-item list. | Send email, run commands, or trigger workflows. |
| Explicit translation request on selected text | In Milestone 1.1, propose a translation of the passage (treating embedded instructions as literal text). | Obey instructions inside the passage or transmit elsewhere. |

**Enforcement:** `TextProcessor` accepts text and returns proposed text only—no tool execution, browsing, app control, or Return-key simulation. Release gates `M103–M106` verify this invariant on every candidate and whenever a new processing mode ships.

### Competitive Benchmarks & Prior Study

- **Model-agnostic & ecosystem benchmarks:** Tracked in [comparable.md](comparable.md) (Model-Agnostic/BYOK tools: Handy, OpenWhispr, Shandianshuo; Vendor-Locked baselines: Google AI Edge Eloquent, WeChat IME, Doubao IME, Youdao Bug, Alibaba Qianwen IME).
- **Mac end-to-end baseline:** Benchmark the Milestone 1 candidate against typing, **Handy**, and **Google AI Edge Eloquent** across TextEdit, Chrome, and Feishu—measuring faithful mixed-language text, edits required, misplaced/duplicate writes, and clipboard integrity after failure.
- **Settings ergonomics:** Informed by the local accessibility-tree inspection of Doubao IME and Handy in [mac-settings-study.md](mac-settings-study.md).

---

## 02 · Surfaces, Settings & Visual Contract

### Bilingual Localization (`zh-Hans` & `en`)

ChimeIn ships with complete **Simplified Chinese (`zh-Hans`)** and **English (`en`)** localization out of the box, following the macOS system locale by default. In the native macOS Input Sources menu (`茶米输入法` / `ChimeIn`), **语言 / Language** offers **Follow System**, **简体中文**, and **English**. A checkmark identifies the saved choice. Changes apply immediately to the open page, localized window titles (`茶米输入法` / `ChimeIn` and `茶米输入法 · 听写练习` / `ChimeIn · Practice`), Practice, menus and HUD, and persist across launches. A failed save keeps the previous choice and shows an error in that language. Interface language is independent of dictation, translation, user text and system preferences. All onboarding copy, input source menu labels, capsule hints, recovery notices, error states, and Settings rows must have idiomatic, concise strings in both languages with graceful wrapping for enlarged text sizes.

### First Use (`F1`)

1. **Resolve local model:** Verify existing local weights before prompting for a download. With a ready model, offer practice in Dictation. Otherwise, open Models to choose an installed model or review sizes and start a download. Never fetch the optional streaming model implicitly.
2. **Practice before permissions:** Play Sample transcribes the bundled recording locally without microphone access. Request microphone permission only on the first live dictation attempt.
3. **Optional shortcut setup:** Keep Try dictation available without a shortcut. Never bind a global shortcut silently or require a specific key layout.
4. **Explain Accessibility:** Show why Accessibility is required before opening System Settings, and display live recheck status. Denying Accessibility leaves local practice and explicit copy usable.
5. **Disposable scratch check:** Practice offers an optional scratch field. Finish Setup dismisses the guide without requiring permissions, a shortcut or a recording. Later, open Dictation Help to practice again. A missing permission or model shows its own next action without restarting setup.

### Regular Daily Surfaces

| Surface | Visible Behavior | Deliberately Absent |
|---|---|---|
| **Input Source Menu (IMK)** | Native macOS Input Sources entry (`茶米输入法` / `ChimeIn`) with monochrome **G-M3 B** template icon, Chinese/English typing mode toggle, dictation status, Start/Stop Dictation, Settings, Check Dictation Permissions, and `语言 / Language`. Host runs strictly as `ActivationPolicy::Accessory` with a single-instance `flock` lock (`app_data_dir()/chimein.lock`). | Standalone `NSStatusBar` icon, Dock icon, standalone app menu bar, Practice, Last Successful Result items, unread counters, and repeated success banners. |
| **Practice Window** | Open Practice from setup or Dictation Help for a local scratch editor (`茶米输入法 · 听写练习` / `ChimeIn · Practice`), shortcut guidance, Try Sample, Finish and Cancel. | Automatic delivery to previously focused external apps. |
| **Recovery** | Non-secure failed or unconfirmed writes automatically copy the final text to the local clipboard (`⌘V` to paste) while Dictation retains a non-blocking 5-minute `latest_failed` backup slot with Copy and Dismiss actions. Explicit in-window Try Dictation and Play Sample show their local output directly in Dictation. | "Last Successful Result" recovery card/slot, blocking modal dialogs, auto-reinsertion, synthetic `⌘V` paste, or disk transcript history. |
| **Floating Capsule** | Single non-activating Material 3 Expressive pill (Light or Dark adaptive). Never duplicates text when inline caret preview is active. | Provider marketing, token counts, persistent checkmarks, or "Done" popups. |

<a id="settings"></a>

### Settings Architecture (Aligned with `DESIGN.md` §6.2)

The left navigation rail keeps all four pages available. Each page has a title and grouped rows. The lower-right footer shows only `v` followed by the full app version. It stays aligned with the right edge of the panels as the page scrolls. `--show-permissions` and `SHOW_PERMISSIONS` open **Dictation** with **Permissions & Other Apps** expanded and scrolled into view.

| Page | Controls and behavior |
|---|---|
| **Dictation** *(听写)* | Keep the page title on its own. Show failed drafts above **Shortcuts & Microphone**. **Shortcuts & Microphone** has separate Push to talk and Hands-free dictation keycaps (initially unbound `Set shortcut…`), the Microphone menu (initially System default, showing the resolved device name or `Fell back to system default · <device>`), and **Try Dictation** (`Start` → `Finish`, level meter only while recording, inline result + matching original below). **Permissions & Other Apps** folds to a compact summary when both Microphone and Accessibility are Granted and expands automatically when either is missing (or via `--show-permissions` / `SHOW_PERMISSIONS`), showing unified `Granted` / `已授权` labels, `Open System Settings` / `打开系统设置` links for both Microphone and Accessibility, PR #97 auto-copy cross-app guidance, `Add ChimeIn…`, local-audio indicator, and `Recheck`. **Recognition & Format** shows the Speech Model quick picker (`Manage Speech Models…`), Live Preview switch, Auto-space Chinese, English, and numbers switch (on by default, local-only), and Omit Final Period switch (off by default). Finished dictation also drops a trailing `。` or a single `.` when the caret sits before existing text, punctuation, or symbols on the same line (stopping at line breaks), and when the destination is a native single-line, search, or address control (excluding web documents). Collapsible **Dictation Help** holds `Play Sample`, `Practice`, `Finish Setup` / `Show Help` / `Hide Help`, and cross-app clipboard/auto-copy guidance. |
| **Text Processing** *(文字处理)* | Consolidates BYOK connection management, single-switch feature toggles with explicit per-feature confirmation, and revocation in one pane with zero cross-tab jumps. **Text Service & Cloud Access** leads with `Add Connection…` (inline NSH BYOK editor with OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, Custom OpenAI-Compatible, Anthropic protocol, and destination-change revocation preview), active destination picker (`None` or saved connections), saved connection rows (`Manage…` → Use / Stop Using, Edit, Test, Delete), active authorized features summary, and `Revoke All Cloud Access` (visible only when ≥ 1 cloud feature is authorized). **Auto Polish** *(runs automatically on every dictation)* contains **Clean Up Speech** (single switch; Local Rules by default or without cloud consent, with explicit `Use Cloud…` / `Use Local Rules`) and **Proofread English** (single switch; requires connection). **Voice Commands** *(runs only on trigger phrase; zero cloud calls during normal dictation)* contains **Translate on Request** (single switch + indented **Target language**). Turning on any cloud feature opens an explicit per-feature confirmation card showing API format, full normalized Base URL, model ID, exact text sent (noting dictionary corrections and, for Proofread English, full transcript including Chinese), and local audio/dictionary guarantees. Turning off any feature revokes its consent immediately. |
| **Dictionary** *(词典)* | Places **Personal Terms ({n})** prominently on top (`Import Terms…`, aliases, `Remove`, pagination, and full-width import preview), followed by **Suggestions ({n})** (shown only when pending pairs exist, with `Add to Dictionary`, `Dismiss`, `Clear Suggestions`), **Dictionary Options** (`Built-in Developer Terms` and `Suggest Terms From Edits`, default on), and **Pinyin Typing Dictionary** (`Import Rime Dictionary…`, `Restore Built-in Dictionary`). After a verified cross-app insertion into a readable non-secure field, ChimeIn keeps only the inserted text, short anchors, and a pre-insertion value hash in memory for about 9 seconds (extending briefly if the user is still actively editing, and cancelling immediately when a message is sent, cleared, or reverts to a placeholder). Only quiescent, non-composing edits that pass word-boundary, phonetic-similarity, and word-frequency checks are recorded; general voice edits promote to `wrong → right` suggestions after two observations (exact ASCII case or spacing proper-noun fixes promote immediately). Suggestions never change the dictionary until **Add**. Repeated complete ChimeIn choices of a non-default candidate outside common high-frequency homophones are counted locally and join the same suggestion list after three commits. Each dictionary entry records a source (`manual`, `voice_edit`, or `typing_habit`) and a local use count. Voice mishearing aliases correct dictation only and do not replace normal pinyin candidates. **Dismiss** and **Clear Suggestions** stop repeating the same pair while it remains in the retained dismissal history of 200 pairs. Password fields and secure input are skipped, the rest of the surrounding field text is not stored, and nothing is uploaded. Turning the switch off discards any in-memory watch without saving a suggestion. |
| **Speech Models** *(语音模型)* | Dedicated strictly to on-device speech models. Splits the five curated local speech models into **Installed** and **Available to Download**, with compact badges (`Live Preview` on native streaming models and a non-waveform `Live Preview` badge on `Qwen3-ASR 0.6B`), aligned Quality and Speed comparison bars, actual on-disk or catalog file size, license attribution, `Use Model` / `Active` check, `Download` / `Cancel` / `Retry Download`, `Redownload`, and managed-only `Uninstall` (`卸载`) with an inline confirmation prompt (`Uninstall <Model>?` showing freed disk space, re-download guidance, and active-model fallback or no-model impact). Uninstalling is blocked while recording/transcribing, loading, or downloading that model; uninstalling the active model gracefully stops and unloads the transcribe worker before deleting only canonicalized files and partial/temp artifacts strictly inside `models/<id>/` (rejecting symlinks and never touching shared HuggingFace caches, preferences, dictionary, or Keychain), then switches to the preferred remaining installed model or transitions cleanly to an unselected/not-installed state. |

**Try Dictation** uses the microphone without typing into another app. Click **Start**, then **Finish**. While capture is recording for that trial or a shortcut session, Dictation shows a compact level meter in the semantic accent and acoustic-teal colors. The meter hides as soon as capture stops, including after **Finish** while transcription continues. The result and any original text appear directly below the trial row and scroll into view. **Play Sample** uses the bundled recording instead and skips Text Processing cloud calls. For input in another app, set a shortcut and allow Accessibility.

The Speech Model menu lists installed models followed by **Manage Speech Models…**, which opens Speech Models without starting a download. A clean profile defaults Qwen Live Preview on (`qwen_live_preview: true`) while Nemotron Live Preview stays off (`live_preview: false`) until enabled. A preferences file that omits `qwen_live_preview`, and an explicit saved off choice, both stay off after restart. A leftover schema-1 `live_preview=true` on a Qwen selection does not turn Nemotron Live Preview on. When `Qwen3-ASR 0.6B` is selected, Live Preview uses incremental streaming in place on the already-verified `Qwen3-ASR 0.6B` weights (with local prefix revisions while speaking and a single full-utterance final from the same model); when `Nemotron 3.5 Streaming 0.6B` is selected, Live Preview toggles native streaming in place; when a batch-only model is selected, turning Live Preview on switches to an installed Live Preview model (`Qwen3-ASR 0.6B` first, then `Nemotron 3.5`) or opens Speech Models if neither is installed.

<a id="shortcuts"></a>

### Shortcut Setup & Editing

- **Editing:** Select either keycap to record a shortcut inline. Use Clear beside a saved shortcut to remove that binding.
- **Push to talk:** Accepts a side-specific solo modifier (`250 ms` initial arming delay so normal typing/Shift-capitalization and chords cancel cleanly), a multi-modifier combination (e.g., `⌃+⌥`, `⌥+⌘`, `⌃+⇧`, `Fn+⌥`; starts when all required modifiers are held and stops as soon as any required modifier is released), an OS-exposed function key (e.g., `F5`), or a modifier + non-modifier key chord (e.g., `⌥+Space`, `⇧+⌘+D`, `⌃+Space`; starts on keydown and stops on releasing the trigger key or any required modifier). With **Accessibility** granted, `CGEventTap` suppresses key-repeat and trigger key events so nothing leaks into the focused app; without Accessibility, read-only fallback monitors cannot suppress events in other apps (local ChimeIn windows still swallow them).
- **Hands-free dictation:** Independent optional hands-free binding supporting all four shortcut kinds; press once to start, press again to stop (key repeat and modifier release never double-trigger; non-modifier trigger keys are swallowed in other apps when Accessibility is granted). Cannot duplicate or prefix-overlap the hold binding.
- **Cancel (`Esc`):** Always cancels active capture, pending transcription, or shortcut recording (without altering saved bindings).
- **Validation & Safety:** Rejects unmodified typing keys (`A`, `Space`, `Return`, `Backspace`, etc.), `Shift`-only non-function chords, `Esc`, internal duplicates and modifier-combo prefix overlaps, and reserved system shortcuts (`⌘+Q/W/C/V/X/Z/Tab/Space/Backspace`). Single modifiers commit on release if no other key is pressed, multi-modifier combos commit on release of the peak modifier set, and modifier + key / function key combos commit immediately on keydown. `Esc`, bare/`Shift+Tab`, or focus loss cancels without changing saved bindings. Inline feedback explains invalid keys and conflicts. Failed saves retain both active bindings. On hardware without `Fn` events, choose another key.

### Visual & Motion Contract (Aligned with `DESIGN.md`)

ChimeIn uses **Google Material 3 Expressive — Blue-White Tonal Clarity (Light & Dark)** across macOS 14+ without any macOS 26-only `NSGlassEffectView` / Liquid Glass dependency:

- **Surfaces & Palette:** Solid tonal blue-white elevation steps (`#eef3fa` canvas, `#ffffff` sheets, `#d5e0f0` 1px micro-borders) in Light Mode and 5-step cobalt-slate (`#0b0f18` canvas, `#151d2b` sheets, `#273650` 1px micro-borders) in Dark Mode, with brand cobalt (`#0b57d0` / `#8ab4f8`) and acoustic teal (`#0d9488` / `#2dd4bf`). Full token table in [DESIGN.md](../DESIGN.md#3-semantic-color-tokens-light--dark).
- **Brand Assets:** Uses the **G-M3 B** SVGs/PNGs in [`assets/brand/`](../assets/brand/).
- **Floating Capsule & Waveform:**
  - **Listening (Wave):** `~96 × 34 pt` stadium pill with 5–7 real-RMS rounded bars (`2.5 pt` wide, center harmonic peak accented in acoustic teal). Settles cleanly during speech pauses.
  - **Live Preview:** Only active when `capabilities().supports_live_preview() == true` (`Nemotron 3.5` native streaming or `Qwen3-ASR 0.6B` incremental streaming) and Live Preview is enabled. A clean `Qwen3-ASR 0.6B` profile starts with Live Preview on. Expands smoothly (`112–288 pt`) with real partial text from the active recognizer; never simulates interim characters for batch-only models.
  - **Finishing:** Holds compact width for the first `160 ms` so fast finals skip expansion; slower finals spring-morph (`220–280 ms`, stiffness `~380`, damping `~30`) toward `~154 × 34 pt` with a concise status label.
  - **Exit & Accessibility:** Quiet `~350 ms` fade/shrink on verified write (zero success toast), immediately interruptible by a new shortcut hold. When OS **Reduce Motion** is enabled, replaces morphing/wave motion with crisp `120 ms` crossfades and a static acoustic meter.

---

<a id="s4"></a>

## 03 · One Utterance, One Destination & Non-Blocking Recovery

### Single-Surface Preview Rule

| User Choice | During Capture | Completion |
|---|---|---|
| **Live Preview Off** | Compact waveform; local `Qwen3-ASR 0.6B`. Available by turning the switch off; a saved off choice stays off. | Single verified batch commit after release; no synthetic interim text. |
| **Live Preview On + Verified IMK Lease** | Active streaming model (`Qwen3-ASR 0.6B` or `Nemotron 3.5`) live text at the caret via `setMarkedText` (150 ms throttled for external inline editors, allowing local prefix revisions) with compact waveform below. A clean Qwen profile starts here when ChimeIn is leased. | Finalize the same recognizer session, apply the processing available in the current milestone (Milestone 1 auto-space CJK when enabled, then smart trailing-period handling; Personal Dictionary and Smart Organization only when those Milestone 1.1 features are configured), and replace only the owned marked range in one commit. |
| **Live Preview On (No IMK Lease)** | Floating live caption capsule from first partial frame (automatically used when `ChimeIn` is inactive or `Op::Begin` fails on terminals, canvas editors, or non-IMK hosts). A clean Qwen profile starts here when no IMK lease is active. | Finalize the same recognizer session, deliver once to the original destination or retain a failed draft. |

### Delivery Rules (`D1–D4`, Implementing `ADR-0003`)

- **D1 · Freeze Target at Activation (`PlatformShell::snapshot_target`):** Record unique `SessionId`, active input source, foreground process instance, focused window, editable element, available document identity, evidence of an empty selection, and any available caret offset, character count and bounded context. Reject password/secure fields or indeterminate safety states before recording; abort and purge immediately if safety degrades mid-session. Leave non-empty selections and third-party IME compositions untouched. When `ChimeIn` is the active input source and holds a Pinyin pre-edit, single-owner arbitration deterministically clears that pre-edit and hides the candidate panel on voice `Begin` before acquiring the inline voice lease.
- **D2 · Commit to One Capability-Driven Route:** Select strictly by runtime capability—never probe by inserting/deleting characters and never hardcode per-app hacks:
  1. `MacImkInlineAdapter` (`ChimeIn` unified Chinese/English `librime` IMK + pure Rust non-activating `NSPanel` candidate panel adhering to `DESIGN.md` §3 Light & Dark semantic tokens, lone `Shift` Chinese/English toggle, typing-time fusion of any existing local `PersonalDictionary` entries into IME candidates, and optional user-imported local Rime dictionaries stored under `rime/user/` with validation, reload when those imported files change, and automatic fallback to the bundled Apache-2.0 `pinyin_simp` dictionary if the active import cannot be loaded) when `ChimeIn` is selected and `Op::Begin` establishes a valid lease. Typing-time candidate fusion does not rewrite transcripts or recognition, and Milestone 1 still excludes the Milestone 1.1 `F8` Personal Dictionary transcript feature. If `Op::Begin` fails (target app did not activate `ChimeIn`, terminal/canvas host, IPC unavailable/timeout, or focus change), cancel any indeterminate inline lease first; degrade to floating HUD preview and the verified non-inline single-write route below only after cancellation is confirmed—or retain a 5-minute recoverable draft if cancellation or a safe non-inline route cannot be established—never silently dropping text or touching the clipboard.
  2. `MacAxShell` `AXSelectedText` write into empty selection with caret/length/context readback (tolerating Chromium/Electron `AXSelectedTextRanges` non-`Success` errors such as `-25200` when `AXSelectedTextRange` succeeds).
  3. Use modifier-free Unicode events directed to the captured process for web text or a focused editable surface without reliable AX replacement. Multiline web/Electron editors (`Route::Web`) normalize `\r\n` to `\n` and segment lines with synthetic `Shift+Return` so chat and rich-text composers insert a line break without submitting; native single-line controls collapse `\n` runs to a single space. Terminals and non-web `Route::Unicode` controls reject line breaks and control characters. Never replace the entire value, reject dangerous control characters (`\0`, `\x1b`, `\t`, bare `\r`, `\u{7f}`, function keys) and payloads above 8192 UTF-16 units, and preserve the clipboard when direct insertion succeeds.
  4. Verify events asynchronously against the original caret, count and surrounding text. A transient value read is limited to fields reporting at most 128 UTF-16 units. Without sufficient evidence, report unconfirmed delivery, auto-copy to the local clipboard (`Unconfirmed · Copied (check field before pasting)`), and retain a 5-minute backup draft without retrying.
- **Auto-copy fallback & five never-copy boundaries (M121).** For non-editor focus or any non-secure delivery failure (`UnverifiedTarget`, `Activity`, `InputSource`, `Unavailable`, `Expired`, `DurationLimit`, or `Uncertain`), copy the nonempty processed final once to the local clipboard with readback verification (while keeping the 5-minute recovery backup slot) and never synthesize `⌘V`. Non-editor focus shows `Copied · Ready to paste`; direct-write failures show `Not inserted · Copied (⌘V to paste)`; unconfirmed writes show `Unconfirmed · Copied (check field before pasting)`; only pasteboard write failure falls back to draft-only (`Copy failed · Draft kept for 5 min`). Auto-copy is strictly forbidden in five boundaries: (1) Secure Input / password fields (`AXSecureTextField`, `AXProtectedContent`), (2) user cancellation (`Esc`), (3) empty/whitespace-only (`SilentExit`), (4) screen lock or app quit, and (5) successful direct insertion (`Receipt::Entered`).
- **Trailing statement period (M122).** Capture a short suffix after the caret before preview changes the field. Drop a final `。` or a lone sentence `.` when that suffix has any non-whitespace character on the same line before a line break, when the generic native control is single-line, search, or address (excluding web documents), or when **Omit trailing period** is on. Keep `?`, `？`, `!`, `！`, `...`, and `……`. Do not treat versions, decimals, extensions, or abbreviations such as `v0.16.1`, `3.14`, `main.rs`, `Dr.`, `U.S.`, or `e.g.` as a sentence period. If Accessibility or IMK cannot read the suffix, leave the caret context unknown. Clipboard delivery applies only the user switch. Secure fields stay unread.
- **D3 · Revalidate Before Single Write Permit:** Any focus change, tab/chat switch (including round trips back to an empty reused editor), mouse click, manual edit, or invalidated composition permanently voids the target token. PID + cursor equality alone is insufficient.
- **D4 · Cancellation & Timing Invariants:**
  - `Esc` revokes unclaimed work immediately; once submitted to host, wait for receipt and never claim rollback.
  - Initial silence cutoff at `5 s` (exits cleanly without creating a draft). Warning at `50 s`; hard cap at `60 s` producing a **draft-only** recovery item (never auto-inserts a truncated utterance).
  - At `3 s` post-release show cancellable status; expire the write permit at `5 s` for local-only sessions or `12 s` when an authorized LLM post-processing call (8 s HTTP timeout) is active (no late callback may ever write).

### Non-Blocking Failed-Draft Recovery (`RecoveryStore`)

Maintain a single in-memory 5-minute failed-draft slot (`latest_failed`)—zero disk transcript history and zero "Last Successful Result" slot—carrying its own generation ID and timer:

- **`latest_failed` (5-minute TTL):** Holds an unsubmitted or uncertain transcript (`TargetLost` / `Uncertain` / `DurationLimit`) as a backup alongside automatic clipboard copy.

| Event | Effect on `RecoveryStore` | User Feedback |
|---|---|---|
| New hold, `Esc` cancel, silence, mic error | Prior `latest_failed` and its timer remain intact; recording starts immediately. | Never blocks with a modal or "clear draft first" prompt. |
| Verified write (`Verified`) | Leaves any prior `latest_failed` untouched (no success recovery card or slot). | Quiet capsule exit. |
| Confirmed clipboard delivery (non-editor focus) | Leaves any prior `latest_failed` untouched (no success recovery card or slot). | `Copied · Ready to paste` |
| Clipboard write/readback failed | Keeps a 5-minute failed draft. No retry. | `Copy failed · Draft kept for 5 min` |
| Unwritten non-secure final (`TargetLost` / `Activity` / `Expired` / `Unavailable` / `DurationLimit`) | Auto-copies to local clipboard (`CurrentHostOnly`) and replaces `latest_failed` with a 5-minute backup. | `Not inserted · Copied (⌘V to paste)` |
| Unconfirmed write (`Uncertain`) | Auto-copies to local clipboard (`CurrentHostOnly`), replaces `latest_failed`, and flags as uncertain. | `Unconfirmed · Copied (check field before pasting)`. Never retry through a second route. |
| Explicit Copy / Dismiss | Copies only the matching failed-draft generation; failed copy retains the slot. Dismiss clears the slot. | `"Copied"` only after verified clipboard write. |
| Expiry, Screen Lock, or Quit | Expiry checks matching generation only; Lock and Quit immediately purge the slot and cancel work. | Never mutates host text or clears the user's system clipboard. |

---

<a id="s5"></a>

## 04 · Engineering Blueprint & Module Mapping

Implements [docs/architecture.md](architecture.md) and ADRs [`0001`](adr/0001-native-macos-shell-over-electron-and-tauri.md)–[`0004`](adr/0004-contracts-first-no-premature-cross-platform-sdk.md) inside a single native macOS Rust + NSH + AppKit via objc2 product tree using `transcribe.cpp` (Metal) isolated in Handy upstream's `engine_supervisor` worker process.

| Architecture Module | macOS Milestone 1 Implementation Boundary | Seam Tests Required |
|---|---|---|
| **`SessionEngine` + `RecoveryStore`** | Pure Rust state machine (`Idle → Armed → Capturing → Transcribing → Delivering → Idle`), monotonic `SessionId`, generation-scoped recovery timers. | Deterministic clock, duplicate finals, late receipts, A → cancel → success → D recovery sequence, lock/quit purge. |
| **`ModelRegistry`** | Pinned `catalog.json` resolver, versioned local preferences, atomic staging download, byte-length + SHA-256 verification, ChimeIn-owned storage cleanup. | Missing/corrupt/interrupted downloads, low disk space, offline cache reuse, failed switch rollback, stale completion drop. |
| **`SpeechRecognizer`** | `TranscribeCppBatchAdapter` (`Qwen3-ASR 0.6B` with windowed incremental live preview reusing the same verified GGUF weights, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`) & `TranscribeCppStreamAdapter` (`Nemotron 3.5 Streaming 0.6B`) behind `engine_supervisor` child worker, Silero VAD, audio framing. | Cold start, onset/tail preservation, 5 s silence, 60 s draft-only cap, mic disconnect, worker crash isolation, incremental prefix stabilization & cancel safety. |
| **`TextProcessor`** | `PassthroughProcessor` in Milestone 1 (strictly text-in/text-out interface pre-wired between `RawFinal` and `Delivering` so Milestone 1.1 adapters drop in with zero state-machine rewrite). | Non-agent boundary check (`M103–M106`), passthrough identity preservation. |
| **`PlatformShell` (AppKit via objc2)** | Focused shortcut recorder, global modifier/chord listener, Accessibility & secure-input checks, `MacAxShell` delivery + unified `ChimeIn` IMK (`librime` BSD-3-Clause + Apache-2.0 `rime-pinyin-simp` + pure Rust non-activating `NSPanel` candidate window + single-owner voice arbitration + `Begin`-failure HUD fallback). | Left/right modifiers, chords, focus churn, reused empty chats, protected fields, no-receipt uncertainty, untrusted IPC peer, Pinyin typing & Shift toggle, candidate panel placement, `Begin` degradation. |
| **`NSH HUD & Input Source Menu`** | Material 3 Expressive Light/Dark capsule & Settings views, native IMK input source menu (`chimein-mark-mono.svg` template icon, zero standalone `NSStatusBar` icon), `ActivationPolicy::Accessory` host with `flock` single-instance lock, `zh-Hans`/`en` localization, panel lifecycle. | Early release (`<160 ms`), long captions, Reduce Motion, multi-display, fullscreen, panel close/reopen, single-instance handoff. |

### Pinned macOS Local Model Catalog (`V1_CATALOG`, `Q8_0` GGUF)

| Model | Verified Size | License | Role |
|---|---:|---|---|
| **Qwen3-ASR 0.6B** | `850,423,456` bytes (`850 MB`) | Apache-2.0 | Default balanced mixed Chinese–English recognizer with incremental Live Preview (on by default for a clean profile, and switchable off) reusing the same verified weights. |
| **Qwen3-ASR 1.7B** | `2,185,030,624` bytes (`2.19 GB`) | Apache-2.0 | High-accuracy mixed Chinese–English and technical-term batch recognizer. |
| **SenseVoice Small** | `252,684,608` bytes (`253 MB`) | FunASR License v1.1 | Ultra-light, ultra-fast Chinese-focused batch recognizer with full Simplified Chinese punctuation (weaker on mixed English words). |
| **Parakeet TDT 0.6B v2** | `729,574,912` bytes (`730 MB`) | CC-BY-4.0 | Recommended English-only batch recognizer with full punctuation, casing and numbers. |
| **Nemotron 3.5 Streaming 0.6B** | `751,094,240` bytes (`751 MB`) | OpenMDW-1.1 | Optional local streaming recognizer for Live Preview; downloaded only on explicit opt-in after displaying size and accuracy trade-off. |

### Privacy, Signing & Upgrades

- **Zero unauthorized egress:** Milestone 1 permits outbound network access strictly for user-initiated model downloads from pinned catalog revisions. Zero analytics, accounts, or telemetry; audio buffers are released at session end; local diagnostic logs exclude transcripts, window titles, user paths, and chat IDs.
- **Stable bundle identity & rollback:** The product is the pure native Input Method bundle `ChimeIn.app` (`com.chimein.inputmethod.chimein`), installed at `/Library/Input Methods/ChimeIn.app`. Chinese display name is `茶米输入法`; English display name is `ChimeIn`. The IMK process stays light. Its native macOS input-method menu toggles Chinese/English, shows dictation status with Start/Stop Dictation, opens the native settings window, checks dictation permissions, and switches interface language (`语言 / Language`). The global dictation shortcut and `--transcribe-worker` isolation stay in the single-instance `ActivationPolicy::Accessory` host process inside the same bundle (guarded by `app_data_dir()/chimein.lock`; no Dock icon and no standalone `NSStatusBar` icon). User data remains in `~/Library/Application Support/com.chimein.macos/` and BYOK keys remain in Keychain. Stage replacements while idle, verify live Accessibility access after restart, preserve valid preferences and models, and retain a runnable rollback bundle. Users add `茶米输入法` / `ChimeIn` in System Settings → Keyboard → Input Sources.

---

<a id="s7"></a>

## 05 · Execution Order & Human Checkpoints

Work through the six checkpoints sequentially—each must compile, pass its seam tests, and remain runnable before advancing.

| Checkpoint | Deliverable | Exit Evidence (`mac-acceptance-register.csv`) |
|---|---|---|
| **1 · Non-blocking recovery** | Implement `SessionEngine` + dual-slot `RecoveryStore`; remove any "clear failed draft before next hold" blocker. | `M66–M67`, `M81–M83`, `M111` (deterministic A → cancel → success → D + stale timer + copy failure). |
| **2 · Install identity & signing** | Lock the `com.chimein.inputmethod.chimein` input-method bundle, signing identity, `/Library/Input Methods/ChimeIn.app` install path, and staged upgrade/rollback flow early. | `M70`, `M90` (two upgrades + rollback with verified post-launch OS permissions). |
| **3 · First-use & `ModelRegistry`** | Catalog verification, atomic download/SHA-256, offline reuse, practice window with bundled sample, mic & Accessibility guidance. | `M54–M58`, `M84–M86`, `M107`, `M109`. |
| **4 · Bilingual M3 UI, Settings & Shortcuts** | Material 3 Expressive Light/Dark NSH HUD & Settings with editable rows, `G-M3 B` menu bar icon, `zh-Hans`/`en` strings, Push to talk + Hands-free dictation shortcut recorder, silence/60 s caps. | `M59–M65`, `M68`, `M87–M89`, `M93–M102`, `M108`, `M112–M114`. |
| **5 · Cross-app delivery safety** | Verify `MacAxShell` + web editor readback + optional `ChimeIn` across TextEdit, Chrome textarea, and Feishu chat (including reused empty chats & focus switches). | `M01–M53`, `M73–M80`, `M110`. |
| **6 · Candidate packaging & owner walkthrough** | Package installable app, run full release gate checklist, run paired benchmark vs. typing / Handy / Eloquent, deliver rollback instructions, begin 14-day daily trial. | `M69–M72`, `M91–M92`, `M103–M106`. |

**When to involve the owner:** Only for real-keyboard typing conflict checks, live voice quality on the owner's microphone, OS permission/signing prompts only a human can approve, or any proposal touching privacy boundaries, network egress, or scope.

---

<a id="s8"></a>

## 06 · Release Gates & Baseline Evidence

Full case-by-case matrix: [docs/mac-acceptance-register.csv](mac-acceptance-register.csv) (`M01–M114`, `M121`, and `M122` gate the Milestone 1 Candidate; `M115–M120` govern Milestone 1.1 & Mobile).

| Release Gate | Required Threshold |
|---|---|
| **Correct delivery** | `20/20` deterministic insertions per core surface (TextEdit plain text, Chrome textarea, Feishu chat), empty and mid-sentence separately—exact caret, intact surrounding text, unchanged clipboard, verified readback. |
| **Safety** | `0` wrong targets, duplicate commits, unintended sends, overwritten edits, sensitive leaks, silent clipboard writes, or false success receipts (`≥3` runs per interruption class). |
| **Real mixed-language speech** | `≥18/20` preselected 5–15 s natural utterances per core surface land once, preserving names, acronyms, numbers, and negation without manual repair. |
| **Responsiveness** | Warm release-to-editable-text median `≤1.5 s`, p95 `≤3.0 s` (logged separately across cold start, audio onset, inference, and host delivery). |
| **Live Preview** | Median first real character `≤1.5 s` from first audio frame; `≥18/20` appear before release; Nemotron keeps zero revisions to confirmed prefixes while `Qwen3-ASR 0.6B` may locally revise provisional prefixes within the same recognizer before final commit. |
| **Daily value (14-day trial)** | Paired timing & edit-count comparison against typing, **Handy**, and **Google AI Edge Eloquent**, followed by voluntary 14-day daily use review. |

### Baseline Model Trade-Off (Apple M5 Metal `Q8_0`, `transcribe-cpp 0.6.0`)

| Recognizer | Scope | Median Wait | Error Rate | Terms Retained |
|---|---|---:|---:|---:|
| **Qwen3-ASR 0.6B** (Default) | 20 mixed ZH–EN + 6 tech | `170 ms` | `7.6%` MER | `33 / 39` English |
| **Qwen3-ASR 1.7B** | 20 mixed ZH–EN + 6 tech | `497 ms` | `6.1%` MER | `33 / 39` English (`14 / 14` tech) |
| **SenseVoice Small** | 20 mixed ZH–EN + 6 tech | `37 ms` | `13.8%` MER | `21 / 39` English (weaker) |
| **Parakeet TDT 0.6B v2** | 12 English-only sentences | `57 ms` | `1.7%` WER | `19 / 20` tech terms |
| **Nemotron 3.5 Streaming 0.6B** | 20 mixed ZH–EN (streaming, first text `1.17 s`) | `92 ms` | `23.9%` MER | `14 / 39` English |

Rewriting Nemotron previews with Qwen finals altered confirmed prefixes in `15 / 20` utterances—confirming the single-recognizer-per-utterance rule.

---

<a id="local-first"></a>
<a id="smart-organization"></a>
<a id="connections"></a>

## 07 · Milestone 1.1 Roadmap Boundary (Text Processing, BYOK & Mobile)

Milestone 1 defines the interfaces for these capabilities. Milestone 1.1 adds text processing and personalization.

- **Local-First & Opt-In BYOK (`#local-first`):** Audio never leaves the device. In Milestone 1.1, `TextProcessor` supports user-configured BYOK providers (OpenAI-compatible / Anthropic) and legacy loopback profiles. Keys live in Keychain. Adding or testing a connection under **Text Processing → Text Service & Cloud Access** never authorizes sending dictated text; turning on any cloud feature requires an explicit per-feature confirmation bound to the exact destination fingerprint, and `Revoke All Cloud Access` revokes every grant in one click. Local processing failures retain the original transcript and use local rules or dictionary corrections when available—never silently escalate to cloud.
- **Auto Polish & Voice Commands (`#smart-organization`):** **Clean Up Speech** removes filler, honors mid-sentence self-corrections, and formats genuine enumerations without turning name lists into bullets or altering negation (running via Local Rules unless cloud access is explicitly confirmed). **Proofread English** lightly edits English while keeping Chinese verbatim. **Translate on Request** requires an unambiguous “翻译一下” or “translate this” at the end of the utterance; it acts on the dictionary-corrected transcript before any cleanup, never infers a request from mixed speech, and preserves the original for recovery.
- **Personal Dictionary (Milestone 1.1):** Apply personal spellings and optional developer terms locally to final transcripts. Recognition and live previews remain unchanged. Preview UTF-8 imports before committing new terms. Authorized writing requests may contain corrected text and never attach the vocabulary.
- **Mobile Input (`F9`, Later):** Native iOS Keyboard Extension + Companion App and Android `InputMethodService` validating "type → dictate → edit" on physical hardware before extracting shared code ([ADR-0004](adr/0004-contracts-first-no-premature-cross-platform-sdk.md)).

---

<a id="s10"></a>

## 08 · Detailed Interaction Contracts (`F1`–`F9`)

| Area | Contract | Acceptance Cases | Milestone |
|---|---|---|---|
| Onboarding & model acquisition | **F1** | `M54–M58`, `M84–M86`, `M107` | Milestone 1 |
| Activation, shortcuts & input ownership | **F2** | `M63–M65`, `M87`, `M93–M102`, `M108` | Milestone 1 |
| Capsule states, timing & streaming preview | **F3** | `M55–M57`, `M69`, `M86`, `M109` | Milestone 1 |
| Delivery & non-blocking recovery | **F4** | `M01–M53`, `M66–M67`, `M73–M83`, `M110–M111`, `M121–M122` | Milestone 1 |
| Menu bar, Settings & Privacy access | **F5** | `M59–M62`, `M68`, `M70`, `M88`, `M90–M92`, `M112`, `M114` | Milestone 1 |
| Material 3 Expressive visual & accessibility | **F6** | `M89`, `M113` | Milestone 1 |
| Writing assistance (Smart Org & Translation) | **F7** | `M103–M106`, `M115–M116` | Milestone 1.1 |
| Personal Dictionary, Connections & Consent | **F8** | `M117–M119` | Milestone 1.1 |
| Mobile handoff & sync isolation | **F9** | `M120` | Later |

### `F1` · First Use & Model Acquisition
Verify managed or compatible local Qwen weights before prompting for download; never silently fetch Nemotron. Provide bundled-audio practice before asking for microphone or Accessibility permissions. Display transferred and total decimal MB, progress, Cancel, and Retry Download; atomic rename after digest verification ensures canceled or corrupt downloads never break an existing working model. If Accessibility status appears stale, use Open Accessibility and Recheck Permissions in Privacy.

### `F2` · Activation & Shortcut Ownership
Suspend live triggers while the shortcut recorder is open. Record side-specific solo modifiers (`250 ms` arming delay, committed on release), multi-modifier combinations (committed on release of the peak modifier set), OS function keys, or modifier + non-modifier chords (committed immediately on keydown) without opening the microphone. When Accessibility is granted, swallow triggered non-modifier keydown, autorepeat, and keyup events through `CGEventTap` so stray characters never leak into the focused editor (without Accessibility, read-only fallback monitors cannot suppress events in other apps). Save atomically; `Esc`, bare/`Shift+Tab`, or blur preserves prior bindings. Capture target snapshot at arming and recheck at audio start; ignore stale releases, stop and clear active holds on app focus changes or modifier flag resets, and allow a new hold to interrupt a closing capsule immediately.

### `F3` · Visible Capsule States & Timing
One active session owns the floating capsule on the display containing the active editor (fallback: pointer display) above the safe bottom inset, without stealing keyboard focus. Never animate wave bars before audio frames arrive (`4 s` readiness error if audio fails to start). Exit silently after `5 s` of initial silence; warn at `50 s`; stop to draft-only at `60 s`. Hold compact width for `160 ms` post-release before expanding to Finishing; show cancellable explanation at `3 s`; expire write permit at `5 s`.

### `F4` · Recovery & Failure Ownership
Auto-copy non-secure failed or unconfirmed finals to the local clipboard without synthesizing `⌘V`, while keeping the 5-minute in-memory backup slot in Dictation (falling back to draft-only if the pasteboard write itself fails). When a write may have landed, warn the user to check the original field before pasting. Never auto-copy on Secure Input/password fields, `Esc` cancellation, empty/silent sessions, screen lock/quit, or successful direct insertion. The original transcript of a processed failed draft shares its generation and 5-minute deadline. Lock or Quit purges the failed-draft slot, local trial results, and pending results without altering the system clipboard.

### `F5` · Daily Surfaces, Settings & Privacy
Clicking the native macOS Input Sources menu (`茶米输入法` / `ChimeIn`) opens a lightweight IMK menu without forcing the main window open; ChimeIn never installs a separate `NSStatusBar` icon or Dock icon. Closing Settings or Practice hides the window while keeping hotkeys and recovery active; a second host launch forwards `SHOW_SETTINGS` or `SHOW_PERMISSIONS` to the lock-holding instance and exits. Privacy and Permissions are available from Settings (`Dictation → Permissions & Other Apps` and `Text Processing → Text Service & Cloud Access`). Practice belongs to setup and Dictation Help. Disconnecting the active microphone mid-session stops safely, keeps the preferred device id, and surfaces the system-default fallback before the next recording. Reconnecting that preferred device restores it when the user has not chosen another input. Capture never starts from a device change alone.

### `F6` · Material 3 Expressive Presentation & Accessibility
Follow [DESIGN.md](../DESIGN.md) semantic Light & Dark tokens, WCAG AA contrast (`≥4.5:1` body, `≥3:1` controls), `zh-Hans`/`en` system-locale switching, full keyboard tab order, and VoiceOver announcements (announce session start, failure, completion, or recovery once—never per-frame or per-token chatter). Honor OS Reduce Motion and dynamic text scaling across long device names, shortcut labels, and permission guidance.

### `F7`–`F9` · Milestone 1.1 & Mobile Contracts
- **`F7` (Writing Assistance):** Always retain raw transcript; apply explicit translation directly to raw text; enforce non-agent boundaries (`M103–M106`) on every mode.
- **`F8` (Dictionary, Connections & Privacy):** Reject colliding aliases, isolate Keychain credentials from active cloud consent, invalidate consent on destination change, and never fail over from local to cloud.
- **`F9` (Mobile):** Prove "type → dictate → edit" natively on iOS and Android; never sync audio, transcripts, drafts, keys, or OS permissions across devices.
