# ChimeIn — macOS Milestone 1.1 Technical Implementation Specification

**Status:** Active Technical Spec · **Scope:** "Voice Orca" Text Processing, BYOK Connections, Per-Feature Cloud Consent & Personal Dictionary (`M103–M106`, `M115–M118`)  
**Builds On:** [macOS Milestone 1 Product Spec](mac-v1-spec.md) · [macOS Milestone 1 Technical Spec](mac-v1-tech-spec.md) · [Architecture](architecture.md) · [Design System](../DESIGN.md)

---

## 1. Overview & Guarantees

Milestone 1.1 activates ChimeIn's `TextProcessor` seam ([architecture.md §3.4](architecture.md#34-textprocessor-seam-3--pluggable-post-processing--byok)) while keeping every Milestone 1 local-first and non-agent invariant intact:

1. **Audio never leaves the device.** Only explicit text-processing operations with active per-feature consent may transmit transcript text to a user-configured endpoint.
2. **Fail-closed consent (`M118`).** Saving or testing a connection in **Models → Text Models** never authorizes transmission. Every cloud-capable feature (`Organize`, `ProofreadEn`, `Translate`) has an independent, default-off inline consent switch in **Smart Organization** bound to the active destination's fingerprint (`provider|base_url|model`), with read-only overview and one-click `Revoke All Cloud Authorizations` in **Permissions & Privacy**. Changing the destination or deleting the connection immediately revokes affected grants.
3. **Zero credential leakage.** BYOK API keys live strictly in macOS Keychain (`com.chimein.macos.byok`) via `Security.framework`, masked in `NSSecureTextField`, and are never written to JSON preferences, logs, or prompts.
4. **Local failure never escalates to cloud.** Any local or remote processor error/timeout retains the original transcript and falls back to locally corrected text or local rules so dictation never blocks or silently reroutes.
5. **Non-agent boundary (`M103–M106`).** All system prompts strictly constrain output to text editing/translation; no tool calls, browsing, or host submission interfaces exist.

---

## 2. Core Modules (`crates/chimein-core`)

### 2.1 `dictionary.rs` — `PersonalDictionary` (`M117`)
In **Dictionary**, choose **Enable** under **Developer terms** to apply the bundled [277 spellings and 155 aliases](../crates/chimein-core/src/dictionary/developer.tsv). **Disable** leaves personal entries untouched. Both new and existing profiles start with the pack off. A personal spelling or alias that collides with a preset suppresses that preset. For example, `ClaudeCode` and `克劳德代码` become `Claude Code`, while `Google Cloud Code` stays intact. Review case-sensitive paths such as `/api` before using the pack for code.

**Import…** accepts UTF-8 text with one term per line or two tab-separated columns, preferred spelling and optional comma-separated aliases. Both comma styles work. The `preferred` and `aliases` header is optional. The preview marks every nonblank row. An identical spelling with no new aliases is a duplicate. Existing personal forms and earlier valid rows win conflicts. Invalid rows, duplicates and conflicts are skipped. **Import new terms** commits all new rows together. **Cancel** discards the preview.

Files are limited to 1 MiB and 2,000 lines. The personal dictionary accepts up to 1,000 entries with up to 16 aliases each and 128 characters per spelling or alias. Reject a whole batch exceeding capacity. Never overwrite a changed or unreadable dictionary. Store `entries` (`id`, `preferred`, `aliases`, `source`, `use_count`, `voice_aliases`) and `developer_enabled` in the app data directory's `dictionary.json`. Older files that omit `source`, `use_count`, or `voice_aliases` load as manual entries with use count 0 and no voice aliases. Under an exclusive writer lock, compare the saved state, sync a temporary file and atomically rename it before publishing changes in memory.

Match case-insensitively at ASCII letter, digit and underscore boundaries, including terms adjacent to Chinese. Prefer the longest match at a given position within each source. Never reprocess replacement text. Corrections run once after ASR finalization, before any writing tool. Live previews and decoding receive no dictionary input. Authorized providers receive the current corrected text, including any matched terms. No vocabulary list, alias table, import file or audio is attached.

### 2.2 `connections.rs` — `ConnectionsStore` & `PrivacyConsent` (`M118`)
- **Storage:** `~/Library/Application Support/com.chimein.macos/connections.json` (secrets excluded).
- **Provider kinds:**
  - `OpenAiCompatible` (OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, custom OpenAI-compatible HTTPS endpoints)
  - `Anthropic` (`x-api-key`, `anthropic-version: 2023-06-01`, `/v1/messages`)
  - `LocalOllama` (legacy variant retained so older `connections.json` files load and existing loopback profiles continue to work; not exposed for creation in the UI)
- **Destination fingerprint:** `format!("{:?}|{}|{}", kind, normalized_base_url, model)`.
- **Consent check (`PrivacyConsent::is_authorized_for(task, connection)`):**
  - Any HTTP loopback endpoint (`127.0.0.1` / `localhost` / `[::1]`): treated as local loopback without external network egress, regardless of provider kind.
  - Remote cloud BYOK connection: returns `true` **only** if the specific task flag (`allow_organize` / `allow_proofread_en` / `allow_translate`) is `true` **AND** `authorized_connection_id == Some(conn.id)` **AND** `authorized_destination_fingerprint == Some(conn.fingerprint())`.
- **Mutation side effects:**
  - Updating a connection's `provider_kind`, `base_url`, or `model` invalidates any consent bound to the old fingerprint.
  - Deleting a connection clears `authorized_connection_id`, `authorized_destination_fingerprint`, and sets all three cloud consent switches to `false`.

### 2.3 `writing.rs` — Translation Trigger, Local Organizer & Prompt Builders (`M115–M116`)
- **Explicit translation detection (`detect_explicit_translation`):**
  - Matches unambiguous trailing trigger `"翻译一下"` (or `"translate this"`, optional trailing punctuation) only when preceded by non-empty source text.
  - Rejects empty triggers, quoted mentions (`"他说'翻译一下'"`), and negated phrases (`"不用翻译一下"`, `"别翻译一下"`, `"don't translate this"`).
  - Routes the dictionary-corrected source phrase directly to `TextTask::Translate` (never passes through Smart Organization first).
- **Offline `LocalRuleOrganizer`:**
  - Removes leading spoken fillers (`嗯，`, `呃，`, `那个，`), resolves explicit self-corrections (`"明天三点，不，四点开会"` → `"明天四点开会"`), and formats explicit numbered enumerations (`"第一...第二...第三..."`) into a clean list while preserving name conjunctions (`"我和 Lisa、Tom、Alex 一起开会"`) as a single sentence (`M115`).
- **Original recovery (`ProcessedText`):** Always returns `{ text, original_text, changed }`. When `changed == true`, the app preserves `original_text` in recovery so the user can inspect or copy the untouched ASR transcript.

---

## 3. Keychain and connection / dictionary editors

`apps/macos/src/mac/keychain.rs` uses Security framework queries scoped to service `com.chimein.macos.byok` and the connection ID. `apps/macos/src/connection_ui.rs` renders the cloud BYOK connection editor natively in NSH inside **Models → Text Models · Cloud BYOK** using NSH `input()` (`NSTextField`) and `input().masked(true)` (`NSSecureTextField`), keeping the transient API key out of `ConnectionProfile` and JSON, writing it directly to Keychain on Save, and wiping the field state immediately on Save, Cancel, or tab/window close. An empty key field preserves the existing Keychain key when editing. The dictionary dialog in `mac/dialogs.rs` submits a preferred spelling and optional aliases for validation by the core, setting explicit initial focus and single-line editing.

---

## 4. Network Execution & Mock Verification (`apps/macos/src/llm.rs`)

- **Transport:** Invokes `/usr/bin/curl` with `--max-time 8`, passing authorization headers via stdin (`-K -`) so API keys **never appear in process arguments (`ps`) or logs**.
- **Test Connection:** Sends a fixed non-personal payload (`"Reply with OK."`) strictly when the user clicks **Test**; never includes drafts, clipboard, or dictionary terms, and grants zero feature consent.
- **Mock-server integration tests (`M118`):** Spawns a real loopback `TcpListener` inside `cargo test` verifying:
  1. Zero HTTP requests occur when consent is off.
  2. Enabling only `Translate` transmits only translation requests while `Organize` stays local.
  3. Changing `base_url` revokes consent immediately.
  4. HTTP 500 / timeout gracefully falls back to raw transcript.

---

## 5. UI Architecture Updates (`apps/macos/src/main.rs`)

The macOS window keeps a labeled Material 3 navigation rail on the left and scrollable content on the right. The footer shows `v` followed by the full [macOS app version](release.md#version-contract) as static text at the bottom right, aligned with the panel edge in both languages.

- **Navigation:** Voice Input (`语音输入`), Smart Organization (`智能整理`), Dictionary (`词典`), Models (`模型`), and Permissions & Privacy (`权限与隐私`) stay in the same order at 480, 560, and 700 points. Use the rail to return to Voice Input.
- **Voice Input:** **Shortcuts & Microphone** (single modifier, multi-modifier combo, function key, or modifier + key chord with inline recording and canonical macOS keycap glyphs) precedes **Speech Recognition** (speech model picker, Live Preview, and **Omit trailing period**; a clean `Qwen3-ASR 0.6B` profile starts with Live Preview on, and the switch can turn it off; Omit trailing period starts off, and a preferences file that omits `omit_trailing_period` stays off) and **Test & Cross-App** (Try dictation, Cross-app input, Dictation Help). Finished dictation drops a trailing statement period before existing same-line caret text, in native single-line search or address controls (excluding web documents), and when Omit trailing period is on. The iOS keyboard applies the same core rule with `documentContextBeforeInput` and `documentContextAfterInput`, treating `URL` or `Web Search` keyboard traits without surrounding line breaks as single-line. A missing model opens Models without starting a transfer. Setup and Dictation Help offer Practice and Play Sample. The sample uses the local dictionary but skips Smart Organization and microphone access.
- **Try dictation:** Under **Test & Cross-App**, Try dictation uses the microphone. Start becomes Finish during recording. Show the result and any matching original below that row and scroll them into view. Keep failed drafts above **Shortcuts & Microphone**. A configured shortcut and Accessibility access enable insertion at the original cursor. Unconfirmed writes remain recoverable for five minutes.
- **Organization route:** Smart Organization can use local rules. A combined organization and proofreading request needs authorization for both. Explicit translation acts on the dictionary-corrected phrase before the trigger, skipping cleanup. Only the current task text may contain matching local corrections. Providers receive no vocabulary list.
- **Smart Organization tab:** Leads with a compact **Text Engine** card (active cloud BYOK with URL + `Switch Model →`, legacy loopback offline + `Switch Model →`, or `Local rules only` + `Add Text Model →`), followed by a single **Formatting & Translation** card pairing each feature toggle (Smart Organization, English Proofreading keeping Chinese verbatim, Translate on request + indented **Target language**) directly with its indented runtime/consent sub-row (inline default-off `Allow sending text to cloud` switch when cloud BYOK is active, `Local loopback · Offline` for a legacy loopback destination, or `Local rules only` / `Requires a cloud text model` + `Configure` when unconfigured) and one unboxed privacy footnote.
- **Dictionary tab:** Enable developer terms, preview imports and manage personal terms. **Learn from post-dictation edits** (`learn_from_post_dictation_edits`, default true; missing keys in older `preferences.json` stay true) watches a verified cross-app insertion only when the target exposes a readable `AXValue` and is not a secure field. The in-memory snapshot holds only the inserted text, short prefix and suffix anchors, and a pre-insertion `AXValue` SHA-256 fingerprint — never surrounding field text. A 400 ms poll reads `AXValue`, `AXPlaceholderValue`, `AXNumberOfCharacters`, and `AXMarkedTextRange` in one pass, cancels immediately when a composer clears or restores its placeholder (preserving any prior quiescent edit captured before send), and requires at least 1.6 s of value and keydown quiescence with no active IME preedit before capturing (extending the 9 s deadline once up to 13 s if the user is still actively editing). `edit_learning.rs` and `phonetics.rs` (backed by a compact static Pinyin and frequency table generated from bundled Apache-2.0 `pinyin_simp.dict.yaml`) bound open-anchor span growth, ignore trailing-punctuation continuations, deletions, multi-hunk or clause rewrites, numeric/calendar edits, pure or clause punctuation, single-character `wrong` spans, high-frequency everyday `wrong` words, and phonetically unrelated semantic rewrites, while expanding single-character CJK homophone edits to full word boundaries (`打开非书 → 打开飞书` extracts `非书 → 飞书`). `edit_suggestions.json` (schema v2) stages first-seen voice edits in a hidden `observed` queue (up to 100 entries, 30-day TTL) and promotes them into `pending` on the second observation (exact ASCII case/spacing proper-noun fixes such as `github → GitHub` or `chime in → ChimeIn` promote immediately); loading a legacy v1 file sanitizes invalid noise without adding it to `dismissed` and demotes surviving single-sight pairs to `observed`. Pending pairs stay in `edit_suggestions.json` until the user adds or dismisses them, and dismissal is remembered for the latest 200 pairs. Turning the switch off discards an in-memory watch without saving. A load error leaves a damaged `edit_suggestions.json` unchanged. Accepting a pair writes `PersonalDictionary` and the suggestion file together, and rolls the dictionary back if the suggestion save fails. Later dictation replacement, smart organization, and ChimeIn candidate fusion then use the accepted pair. Outside secure input, and only while Learn from post-dictation edits is on, ChimeIn stores aggregate counts of completed (`next: None`) non-default Inline commits in `typing_habits.json`, keyed by the chosen spelling and the page-0 default candidate while rejecting partial-prefix commits, raw Enter/Shift commits, single-character displaced candidates, and high-frequency everyday homophones. After three commits of the same eligible spelling and displaced candidate, the pair joins `edit_suggestions.json`. Accepting it succeeds only when the displaced candidate can be added as a voice alias without a term or alias conflict, a full dictionary, or a voice-alias limit. On success it adds the displaced candidate as a voice alias. A new entry takes the chosen spelling and source `typing_habit`. An existing entry keeps its preferred spelling and source, including when the chosen spelling already belongs to that entry. Dictation then applies the entry's preferred spelling, and pinyin ranking still offers the displaced candidate. If a term or alias conflict or a dictionary limit blocks the write, the pair stays queued and unaccepted.
- **Models tab:** Unifies **Speech Models** (the five curated local speech models split into **Speech Models · On this Mac** and **Speech Models · Available to download** with locally measured Quality and Speed bars plus a Size readout, license attribution, active model switching, SHA-256 verified downloads and managed-only removal) and **Text Models · Cloud BYOK** (`Add Connection` opening the inline NSH cloud BYOK editor with OpenRouter first-class preset and recommended low-latency model chips, per-connection active indicator, and `Manage…` menu for Use / Stop Using, Edit, Test, Delete).
- **Permissions & Privacy tab:** Leads with **System permissions** (Microphone, Accessibility, visually equivalent settings links, `Recheck Permissions`), followed by the **Local-first boundary** summary (`Audio stays on this Mac`) and **Cloud text authorization overview** (read-only destination/feature summary, link to Smart Organization, and one-click `Revoke All Cloud Authorizations`).
