# ChimeIn — macOS V1.1 Technical Implementation Specification

**Status:** Active Technical Spec · **Scope:** "Voice Orca" Text Processing, BYOK Connections, Per-Feature Cloud Consent & Personal Dictionary (`M103–M106`, `M115–M118`)  
**Builds On:** [macOS V1 Product Spec](mac-v1-spec.md) · [macOS V1 Technical Spec](mac-v1-tech-spec.md) · [Architecture](architecture.md) · [Design System](../DESIGN.md)

---

## 1. Overview & Guarantees

V1.1 activates ChimeIn's `TextProcessor` seam ([architecture.md §3.4](architecture.md#34-textprocessor-seam-3--pluggable-post-processing--byok)) while keeping every V1 local-first and non-agent invariant intact:

1. **Audio never leaves the device.** Only explicit text-processing operations with active per-feature consent may transmit transcript text to a user-configured endpoint.
2. **Fail-closed consent (`M118`).** Saving or testing a connection in **Connections** never authorizes transmission. Every cloud-capable feature (`Organize`, `ProofreadEn`, `Translate`) has an independent, default-off switch in **Privacy** bound to the active destination's fingerprint (`provider|base_url|model`). Changing the destination or deleting the connection immediately revokes affected grants.
3. **Zero credential leakage.** BYOK API keys live strictly in macOS Keychain (`com.chimein.macos.byok`) via `Security.framework`, masked in `NSSecureTextField`, and are never written to JSON preferences, logs, or prompts.
4. **Local failure never escalates to cloud.** Any local or remote processor error/timeout returns the untouched raw transcript (`original_text`) so dictation never blocks or silently reroutes.
5. **Non-agent boundary (`M103–M106`).** All system prompts strictly constrain output to text editing/translation; no tool calls, browsing, or host submission interfaces exist.

---

## 2. Core Modules (`crates/chimein-core`)

### 2.1 `dictionary.rs` — `PersonalDictionary` (`M117`)
- **Storage:** `~/Library/Application Support/com.chimein.macos/dictionary.json` (atomic `.tmp` + `rename`).
- **Entry schema:** `{ id: String, preferred: String, aliases: Vec<String> }`.
- **Collision rule:** Adding or editing an entry rejects any alias (trimmed, case-insensitive) already used by another entry's alias or preferred form.
- **Word-boundary application:** Replaces exact alias occurrences without corrupting longer ASCII words (e.g., alias `"api"` never rewrites `"capital"`). Applies deterministic replacements before optional LLM processing and supplies `preferred` terms as spelling hints.

### 2.2 `connections.rs` — `ConnectionsStore` & `PrivacyConsent` (`M118`)
- **Storage:** `~/Library/Application Support/com.chimein.macos/connections.json` (secrets excluded).
- **Provider kinds:**
  - `OpenAiCompatible` (OpenAI, DeepSeek, DashScope/Qwen, OpenRouter, custom HTTPS endpoints)
  - `Anthropic` (`x-api-key`, `anthropic-version: 2023-06-01`, `/v1/messages`)
  - `LocalOllama` (local loopback `http://127.0.0.1:11434/v1` / LM Studio — treated as on-device loopback, zero external network egress)
- **Destination fingerprint:** `format!("{:?}|{}|{}", kind, normalized_base_url, model)`.
- **Consent check (`PrivacyConsent::is_authorized_for(task, connection)`):**
  - Loopback local LLM (`LocalOllama` on `127.0.0.1` / `localhost` / `[::1]`): allowed locally without cloud consent.
  - Remote BYOK connection: returns `true` **only** if the specific task flag (`allow_organize` / `allow_proofread_en` / `allow_translate`) is `true` **AND** `authorized_connection_id == Some(conn.id)` **AND** `authorized_destination_fingerprint == Some(conn.fingerprint())`.
- **Mutation side effects:**
  - Updating a connection's `provider_kind`, `base_url`, or `model` invalidates any consent bound to the old fingerprint.
  - Deleting a connection clears `authorized_connection_id`, `authorized_destination_fingerprint`, and sets all three cloud consent switches to `false`.

### 2.3 `writing.rs` — Translation Trigger, Local Organizer & Prompt Builders (`M115–M116`)
- **Explicit translation detection (`detect_explicit_translation`):**
  - Matches unambiguous trailing trigger `"翻译一下"` (or `"translate this"`, optional trailing punctuation) only when preceded by non-empty source text.
  - Rejects empty triggers, quoted mentions (`"他说'翻译一下'"`), and negated phrases (`"不用翻译一下"`, `"别翻译一下"`, `"don't translate this"`).
  - Routes raw source text directly to `TextTask::Translate` (never passes through Smart Organization first).
- **Offline `LocalRuleOrganizer`:**
  - Removes leading spoken fillers (`嗯，`, `呃，`, `那个，`), resolves explicit self-corrections (`"明天三点，不，四点开会"` → `"明天四点开会"`), and formats explicit numbered enumerations (`"第一...第二...第三..."`) into a clean list while preserving name conjunctions (`"我和 Lisa、Tom、Alex 一起开会"`) as a single sentence (`M115`).
- **Original recovery (`ProcessedText`):** Always returns `{ text, original_text, changed }`. When `changed == true`, the app preserves `original_text` in recovery so the user can inspect or copy the untouched ASR transcript.

---

## 3. Swift Keychain & Native Modal Editors (`apps/macos/swift/Shell.swift`)

| Symbol | Purpose |
|---|---|
| `chimein_keychain_set(account, secret) -> bool` | Upserts BYOK key under service `com.chimein.macos.byok` via `SecItemAdd` / `SecItemUpdate`. |
| `chimein_keychain_get(account) -> *mut c_char` | Reads key into transient memory for request execution (freed via `chimein_free_string`). |
| `chimein_keychain_has(account) -> bool` | Checks whether a key exists without exposing secret bytes to UI state. |
| `chimein_keychain_delete(account) -> bool` | Deletes Keychain item when a connection is removed or key cleared. |
| `chimein_open_connection_editor(is_zh, current_json, on_save)` | Native AppKit dialog with Provider selector, Base URL, Model ID, and masked `NSSecureTextField` (writes key straight to Keychain on Save). |
| `chimein_open_dictionary_editor(is_zh, on_save)` | Native AppKit dialog capturing preferred term + comma-separated aliases. |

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

- **Top Twin Model Routing Cards:** Right-hand **Text (LLM)** card displays active mode (`Raw Passthrough`, `Local Rules`, `Local Ollama`, or `<Connection> · BYOK`) and opens the **Writing** tab on click.
- **Top Navigation (5 tabs matching `DESIGN.md §6.2`):** `Dictation` · `Writing` · `Dictionary` · `Models` · `Privacy`.
- **Writing tab:** Independent switches for Smart Organization, English Grammar Proofreading, Explicit Translation + target language selector, plus **Connections** list (Add, Edit, Test, Set Active, Remove).
- **Dictionary tab:** View, add, and remove Personal Dictionary entries with live alias-collision protection.
- **Privacy tab:** Preserves `"Audio stays on this Mac"` & OS permission status, and adds independent per-feature cloud consent toggles displaying the exact authorized destination and instant revoke controls.
