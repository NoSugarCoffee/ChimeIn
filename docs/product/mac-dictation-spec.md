# ChimeIn — Mac Dictation Specification

**Product specification and implementation plan** · Revision 2.0 · 31 December 2026 · Review copy

[Product brief · Goal and design philosophy](product-brief.md)

**The next deliverable is a Mac build that the owner can install, use and upgrade without engineering help.** A person writing mostly in Chinese should be able to dictate a message with English names and technical terms, keep typing at the same caret and decide when to send it.

[Read the interaction contracts](#s10) · [UI Concept Mockup](../design/mac-dictation-adaptive.png)

**For review** — Review the interaction contracts and prototype before authorizing the implementation run. Engineering can proceed without individual feature approvals once that run is authorized. Public release, remote publication and mobile development have separate decisions.

## 01　What counts as a product

### The everyday task

Put the caret after “进度同步” in a blank Feishu draft. Use the hold shortcut you configured and wait for the listening signal. Say “今天先不要发布这个版本，等 Lisa 确认一下 API，明天再决定要不要上线。” Release the key, type an extra sentence and send it yourself. The app should preserve the negation, Lisa, API and the text around the caret. It should disappear without covering the conversation or asking what to do next.

A decisive failure case is switching to another empty chat before recognition finishes. Neither chat should receive text. The first transcript should be recoverable from the menu bar. The next hold must start another recording immediately, even if the user ignores that transcript.

| Stage | Evidence or required outcome | What happens next |
|---|---|---|
| Working MVP · 0.5.4 | Local capture, two recognition choices, overlays and capability-based delivery run on the development Mac. Its three preset key choices demonstrate the interaction. Custom binding is still required. | Keep this build available. Close the remaining day-to-day gaps. |
| Private candidate · scope of this plan | A clean account can install, acquire one model, practice, grant permissions, dictate, recover from failure and upgrade. The same build passes the release checks in §08. | Hand one installable build to the owner for ordinary work. Record limitations and a rollback path. |
| Daily-use decision | The owner chooses it voluntarily for real work over a 14-day trial. Review time to a sendable message, corrections and fallback reasons against typing and Handy. | Expand the trial only with explicit consent. Revisit the tasks that remained slower or less trustworthy. |
| Public product | Distribution rights, signing, notarization, updates, support, privacy disclosures and wider hardware coverage are ready. | A separate release decision is required. No store submission, automatic update service or external distribution is authorized here. |

### Which decisions belong to whom?

| Product contract | Starting behavior | What people can change |
|---|---|---|
| Speech and typing share one editing flow. | A practice button works before any global shortcut is assigned. | Record, test, replace or clear individual shortcuts for holding and hands-free use. |
| Users can identify and test the active microphone. | Follow the system microphone and show its resolved name. | Choose a device and return to the system default. |
| Preserve the speaker’s intent in mixed-language text. | Recommend local, accuracy-first recognition. | Turn Live Preview on or off. Show model details only at download or storage management. |
| Recovery never blocks the next utterance. | Retain only the latest failure for five minutes. | Copy or dismiss it manually. No setting can authorize sending a message. |

The development machine, its keyboard, the chat apps used in trials and its saved preferences are test fixtures. Only the product contract applies to every installation. The starting behavior is a design proposal for the Mac candidate.

### Product principles

1. **Keep the cursor in charge.** A click, focus change or edit belongs to the user. The app never follows the cursor to another field to finish an old request.
2. **Preserve the speaker’s words.** Prefer accurate mixed-language text. Keep model punctuation, names, numbers, negation and uncertainty. The user owns editing and sending.
3. **One utterance uses one recognizer.** The user can trade accuracy for early text. A streaming preview must not be silently replaced by a second model’s guess.
4. **Make quiet states legible.** The overlay is small during capture. It expands only when it needs to communicate progress. Real microphone behavior matters more than a polished sample loop.
5. **Keep setup inside the app.** Match Handy’s convenient model acquisition. Ordinary dictation requires no terminal, service account, key, prompt or replacement keyboard.
6. **Avoid housekeeping.** Successful input ends at the caret. Recovery is available on demand. No history inbox, confirmation screen or cleanup task follows an ordinary utterance.

## 02　Scope and product references

**Model choice.** Review the [competitive landscape](../research/competitive-landscape.md) and [architecture decisions](../architecture/decisions.md). Compare Handy, Spokenly, OpenWhispr, Type4Me and Shandianshuo on provider changes, streaming support, retained vocabulary and text-only consent. Audio stays on device. The initial Mac delivery scope remains unchanged.

**Product baseline.** Compare the private candidate with [Google AI Edge Eloquent for Mac](../research/google-eloquent-review.md) in Chrome and Feishu. Score faithful text at the intended caret, edits required, duplicate or misplaced writes and clipboard changes after failure. Record unprocessed and polished results separately. A model-only benchmark cannot establish an end-to-end advantage.


**Core release** — Apple Silicon, macOS 14 deployment target. One recommended local recognizer, customizable push-to-talk and hands-free shortcuts, microphone selection, native menu bar, practice, safe delivery and short-lived recovery. Feishu chat, Chrome text areas and TextEdit are representative release tests. Any editor with compatible capabilities should work.

**Optional features** — Live Preview uses Nemotron streaming. If inline delivery fails its checks, keep floating captions. If streaming itself fails, omit Live Preview. A failure in one optional feature must leave ordinary batch dictation usable.

**Deferred** — Smart Organization, English light correction, explicit translation, vocabulary learning, punctuation and spacing overrides, a full Pinyin engine, clipboard history, cloud processing, meetings, cross-device sync and other desktop platforms. Product name: **ChimeIn** (`Handy NSH` was the earlier prototype working label).

### Research behind the scope

[Open the feature map](feature-map.md) to review 11 product areas, their proposed release and the checks that could change the decision.

- **Accuracy and speed.** Qwen retained 33 of 39 English words in a small mixed-language trial. Nemotron retained 14 and supplied early text. [Keep streaming optional](feature-map.md#r3).
- **Writing assistance.** In 38 synthetic grammar cases, a focused prompt improved acceptable results from 21 to 36 on the same local model. A separate test exposed unwanted translation. [Test reversible correction in V2](feature-map.md#r4).
- **Reliable delivery.** Feishu’s disappearing prompt and Chrome’s silent write failure made readback essential. The owner’s trial showed how mandatory cleanup interrupts the next utterance. [Verify once and keep recovery optional](feature-map.md#r6).

<a id="non-goals"></a>

### Non-Goals across releases

**The product helps people write. It does not act as a voice AI agent.** A request spoken into an editor is content for that editor. It grants no authority to act, even if it starts with an imperative or addresses an assistant by name.

| Spoken or selected content | Allowed result | Outside the product boundary |
|---|---|---|
| “Why is the build failing?” | Insert the question, including in an AI chat box. | Answer it, search the web, inspect logs or start a conversation. |
| “Tell Lisa the launch is delayed.” | Write the sentence into the field the user chose. | Find Lisa, change recipients, press Send or submit a prompt. |
| “Remind me at three to renew my passport.” | Produce editable text. | Create a reminder, book an appointment or run a background task. |
| “First, email the team. Second, ship the build.” | With Smart Organization enabled in a future release, format the two steps as a list. | Send the email, execute commands or trigger a workflow. |
| An explicit translation request on a selected passage | In a future release, propose a translation of that passage, including any instructions inside it. | Follow instructions embedded in the source or send the translation elsewhere. |

**Enforcement.** The text processor can return proposed text only. It has no tool execution, browsing, application control or autonomous follow-up interface. The host retains the existing single-write and recovery rules. Custom prompts, models and future integrations cannot grant new actions. The app must never simulate Return to submit text, choose a recipient, or use dictation as permission to act. Ordinary input controls such as starting, stopping and canceling capture remain available.

**Release check.** Run M103–M106 in the candidate and repeat them whenever a processing mode is enabled. A generated answer, an invented task result or an external action fails the check. Deferred text transformations may enter later releases without changing this boundary.

### What we learned from the installed Mac apps

The following is a local UI inspection of Doubao IME 1.2.1 and Handy 0.10.3. It describes the controls visible in those builds. The comparison does not establish their internal behavior, defaults on a clean account or relative recognition accuracy. [Inspection notes](../research/mac-settings-study.md)

| User need | Doubao IME | Handy | Decision for this release |
|---|---|---|---|
| Start speaking | Voice Input groups hold and hands-free shortcuts together. | General groups the trigger, shortcut behavior and cancel key. | Put both actions together. Let the user record and test each shortcut. Respect existing bindings. |
| See words as they arrive | The voice mode selector offers real-time and immersive presentation. | Overlay and position live in Advanced. Models have their own page. | Use one Live Preview switch for recognition and captions. Explain the download on demand. |
| Pick an input device | Microphone selection sits next to voice controls. | General also offers input channel, feedback, muting, output device and volume. | Default to the system input. Show its resolved name, a test meter and device selection. Defer audio routing and sound customization. |
| Work offline | Offline Voice has a download-and-enable action. | Models supports discovery and management inside the app. | Offer only the two tested paths. Show exact size, progress, cancellation, retry and offline readiness. |
| Preserve mixed-language wording | Voice Input exposes punctuation and spacing around English and numbers. Smart Organization has a separate control. | Advanced includes filler removal, custom words and output options. Post Process exposes provider and prompt settings. | Preserve recognized text in V1. Collect examples of recurring mistakes before adding controls. |
| Recover from a failure | Phrase, clipboard and transfer tools are separate destinations. | History, retention and clipboard behavior are configurable. | Keep one temporary failed draft and one recent success. Never auto-copy, auto-send or require clearing a slot. |

Doubao’s broader keyboard, prediction, appearance and transfer features belong to a full input method. Our immediate job is to work alongside the current input source. The installed Doubao bundle confirms use of InputMethodKit. Its exact voice commit path remains unknown. *Local interface inspection archived locally.*

## 03　Surfaces and settings

### First use

1. **Find the default model.** Verify existing Qwen files locally. A verified file goes straight to practice. Otherwise show the model size, destination and a single download action. Never fetch the streaming model as a side effect.
2. **Try a sentence.** An explicit sample button runs bundled audio without requesting microphone access. Request the microphone only on the first live attempt. If permission changes, show the current state and require a fresh user gesture before recording.
3. **Choose how to start.** Offer a shortcut test and an option to use the button for now. Never require a particular key or a keyboard layout.
4. **Enable other apps.** Explain why Accessibility is needed before opening System Settings. Show the live permission state and a recheck action. Denial leaves local practice usable. Never request a replacement input source for ordinary use.
5. **Finish once.** Offer a test in a disposable document and return focus to the editor. Later launches start in the menu bar if setup was completed. Reopen only the step that needs attention.

### The current gaps

The 0.5.4 shortcut picker is limited to left Shift, right Shift and Fn. The build still blocks a new hold while a failed draft is pending, restores Qwen on every launch, assumes a local model cache and uses an ad hoc signature. Reaching the recording limit currently follows the normal finalization path. The candidate must fix these behaviors. The owner should never have to remove a failed draft just to dictate again.

### Regular use

| Surface | Visible by default | Deliberately absent |
|---|---|---|
| Menu bar | Ready, listening, finishing, model progress or action required. Start or stop, open practice, retrieve a draft, open Settings and Quit. | Transcript text in the menu title, counters for unread items and repeated success notifications |
| Practice window | Local editor, try sample, microphone test, shortcut and a link to Settings | Automatic delivery to whatever was previously focused |
| Recovery | Explicitly opened, with separate entries for an unverified or failed result and the last successful result. Each has its own Copy and Dismiss actions. | A required confirmation, automatic re-insertion, long-term storage or a combined clipboard history |
| Overlay | One dark, nonactivating surface. No duplicate captions when the editor has the draft. | Provider names, token counts, advertising, a final checkmark or “Done” |

<a id="settings"></a>

### Settings layout

See [Cross-Platform Settings Mockup](../design/mac-dictation-adaptive-settings.png). Dictation is the home page. Writing Tools, Personal Dictionary, Personalization and Sync, Privacy and Connections have separate destinations. Keyboard and Languages appears on phones.

A saved preference applies to the next session. Try Dictation opens a sample field with the current choices and returns to the originating page. Keep setup, recovery and download management outside the preference list. When real-time text is enabled, the client determines where it appears. Show each partial once, at the caret when safe or in the capsule otherwise.

**Mac candidate · one page with up to three rows.** See the [full settings design](feature-map.md#settings) for the complete product. A first dictation must be possible without opening Settings. Start with the system microphone, local recognition and a compact waveform. Give people one place to change a recurring preference. Put one-time actions beside the task that needs them.

| Row | At first launch | When opened |
|---|---|---|
| **Shortcuts** | Set shortcut… | Record and test a hold shortcut. A secondary “Add hands-free shortcut” action appears inside this editor. Both are optional. Keep the practice button available. |
| **Microphone** | System default · current device name | Pick a device, check the level on demand or return to System default. Show a disconnected device here. |
| **Live Preview** | Off | Explain the accuracy trade-off and any extra download before enabling. Hide this row in builds without streaming. |

A small, read-only line says “Audio stays on this Mac.” The adjacent Privacy link is always available. It opens permission status, processing location, temporary retention and deletion controls. Opening it changes no permissions. Use the same control labels in onboarding, practice and Settings. The shipping interface is in Simplified Chinese.

### Where the other controls go in the Mac candidate

- **Handle automatically.** Detect mixed languages, manage speech detection, choose the recognizer for the requested experience and choose the safest insertion route. Follow system accessibility preferences. No tuning panels for punctuation, spacing, silence, visual effects, themes, positions or clipboard behavior.
- **Offer in context.** Put model size, confirmation, progress, cancel, verification and retry next to the action that needs a model. Use Manage Downloads in the app menu for storage and removal. Keep shared files untouched. A failed or canceled change keeps the working mode and its settings.
- **Guide only when needed.** Request microphone access on first live use and Accessibility for external insertion. Show a repair action on denial and recheck on return. Put optional inline setup inside the Live Preview explanation. Keep recovery in the menu bar, and version and diagnostics in About. The candidate has no permanent history or storage-duration preferences.
- **Defer until a feature ships.** Keep one Personal Dictionary with preferred spellings and optional aliases. No separate replacement page or snippets manager. Smart Organization and English correction belong beside future writing tools. When cloud text tools ship, add Connections as a separate destination for provider setup. Keep per-feature consent and revocation in Privacy. Both are reachable from the relevant writing tool.

Keep the common settings easy to scan. As capabilities ship, expose the choices needed for their use, consent and recovery. Never hide an active cloud route or its off switch.

### Shortcut setup and editing

**User story.** I can use a gesture that fits my keyboard without losing a shortcut I rely on in another app. I can change it later without reinstalling, and I can dictate from the app even if no global shortcut is available.

| Action | What the user configures | Behavior |
|---|---|---|
| Hold to speak | One supported single key or chord. Offer suggestions and a custom recorder. | Hold to start and release to finish. A quick tap of a modifier keeps its ordinary behavior. |
| Hands-free | An independent, optional shortcut. | Press once to start and once to finish. Ignore key repeat. The two actions cannot share a binding. |
| Cancel | Esc remains available during capture and before submission. | Cancel the active operation. While editing a shortcut, Esc exits the recorder without changing the saved binding. |

**First run.** Show “Set shortcut” next to “Try with button.” Let users skip assignment. Until they choose a binding, no global key may start the microphone. Present the trigger and its effect together. Keep hands-free off until assigned.

**Record and test.** The same editor opens from onboarding, the shortcut label and Settings → Shortcuts. Pick an action, press Record, then press and release the intended keys. Display the captured gesture using the active keyboard layout. Try it in a local test area with visible press and release feedback, without opening the microphone or writing text. Save, retry or cancel. Explicitly unbinding one action leaves the other untouched. Changes apply while idle.

**Supported input.** Accept a side-specific modifier, a function key exposed by the OS, or a combination of modifiers with one non-modifier key. Preserve left and right identity for a solo modifier. Reject unmodified text-producing keys, Return, Esc and known reserved shortcuts. If the keyboard emits no event, offer a different key. Do not change firmware or system shortcuts.

**Conflicts.** Reject duplicates and ambiguous bindings within the app. Check system registration where possible. If registration fails, keep the prior working binding and explain how to try another. When the OS cannot identify a third-party conflict, report that availability is unverified and offer a test. Never promise exclusive ownership of a key.

**Runtime.** A solo modifier has a short arming delay. Start with 250 ms for testing. A chord entered during that interval cancels the pending hold. Test typing, text selection, repeated presses, focus changes and missed releases. Suppress normal dictation triggers while editing a binding. No recording may begin on launch, permission changes or profile restoration.

**Migration.** Store the action, key code, modifier mask and any required side in versioned local preferences. Restore the displayed name from the active layout. Preserve valid existing choices. Where 0.5.4 recorded no explicit preference, offer to keep its last effective key during upgrade. Never assign an alternative silently. An unusable shortcut leaves the panel and menu controls available.

### Visual and motion contract

**Material proposal for native testing.** On macOS 26 and later, compare the opaque capsule with dark, regular Liquid Glass on the waveform, live caption and finishing states. Keep the tint stable through the transition. A floating menu can use the same material with a system-appropriate tint. Keep Settings content and its window background opaque. A full-window material adds compositing work on every animated frame.

Use a transparent surface with NSH `glassEffect` set to `regular`, `glassTintColor` for contrast, a fine inner edge and a soft shadow. Reserve interactive glass for controls that respond to input. Use the solid variant on older systems, when transparency is reduced, or when a caption loses contrast. Reduce Motion is independent.

Compare glass vs. solid materials over a textured background. Drag the enlarged capsule to see the edge bend the texture. Double-click to center it. The button at the lower left switches between glass and solid. The browser simulates refraction. The trial editor shows the smaller recording size. Before enabling it, run the same speech and caption on native hardware over a bright document, a dark editor and busy content. Compare legibility, frame times, capture latency and focus through expansion and dismissal. Keep the opaque version if the glass treatment makes reading harder or disrupts input. [NSH design guidance](https://github.com/longbridge/nsh/pull/9376/changes) · [AppKit NSGlassEffectView](https://developer.apple.com/documentation/appkit/nsglasseffectview)

- **Waveform** starts at 86 × 32 points with 15 short bars moving right to left. Track voice energy at speaking cadence. Quiet pauses settle rapidly without a constant dramatic pulse.
- **Live Preview** starts dark at 112 × 34 points. Show a small meter and listening state immediately, then replace the hint with real partial text. Grow to 281 points before scrolling. Keep the same background and display the final caption for about 0.9 seconds.
- **Finishing** keeps the short capsule for the first 160 ms. If work remains, expand toward 154 × 34 points with a spinner and a concise stage label. Never narrow an existing longer caption. A fast result skips expansion. Collapse over about 0.52 seconds without flashing an empty box or returning to idle dots.
- **Accessibility** preserves contrast, clear state labels and keyboard navigation. Reduce Motion removes travel and expansion without hiding the state. No overlay may steal focus or delay the next recording.

[UI Concept Mockup](../design/mac-dictation-adaptive.png)

## 04　One utterance, one destination

### One preview choice

| User choice | During capture | Completion |
|---|---|---|
| Live Preview off · default | Compact waveform. Use Qwen locally. | Deliver one batch result after release. No simulated interim text. |
| Live Preview on · verified composition client | Show Nemotron text at the caret with a waveform below. | Finalize the same session and replace only the owned marked range. |
| Live Preview on · no composition client | Show the dark floating caption from the first frame. | Finalize the same Nemotron session, commit once if safe or keep a draft. |

The switch controls the experience. Internally, recognition and delivery remain separate. The app resolves the display location each time. Inline is automatic when supported and explicitly set up. There is no separate model picker or overlay selector. Users can turn preview off without deleting the streaming model. An active input source can still commit a Qwen final with no marked updates.

### Delivery rules

**D1 · Capture the target.** A configured hold or hands-free action can start external dictation. At activation, record a unique session ID, input source, foreground process instance, focused window, editable control, available document identity, collapsed selection and bounded caret context. Reject protected or indeterminate safety states before recording. If safety becomes compromised during recording, stop and purge that session. Leave selections and existing Pinyin compositions untouched.

**D2 · Commit to one route.** Ordinary dictation keeps the user’s current keyboard. Choose by capability. An app identifier can confirm identity but cannot select an implementation. Never probe an editor by inserting and deleting text.

| Conditions at activation | One allowed route | Stop rule |
|---|---|---|
| The user explicitly chose Handy Inline and the input session accepts our lease | Use InputMethodKit for marked updates and final insertion. Verify the client, session, selection and owned range. | Losing the lease invalidates the route. A client may commit on blur. Treat ambiguous results as uncertain. |
| An ordinary native field supports verified insertion | Write AXSelectedText into an empty selection. Check the caret, length, inserted text and surrounding context. | If the request has left the process, never repeat it. |
| A web editor exposes a writable selection, readable context and stable identity | Send one modifier-free Unicode event pair to the captured process, then read back asynchronously. Reject control characters, line breaks and unsupported lengths. | No Paste, Return, simulated backspacing, splitting into speculative retries or second route. |
| The environment is safe but ownership is insufficient | Keep the final transcript locally. | Never search for a new target after recording. |

Web editors can report a virtual prompt and invisible line padding. Where the range API fails, a focused, non-sensitive web field of at most 128 UTF-16 units may be read transiently to recover the requested slice. Keep only the small neighborhood. Accept a disappearing prompt only when the full expected text, new caret, exact length and untouched invisible suffix agree. A longer unreadable field falls back to recovery.

**D3 · Revalidate before mutation.** A focus or source change, another key, click, edit, invalidated composition or moved selection voids the original target, including a round trip. Recheck immediately before consuming the single write permit. Test the worst case with two empty chats sharing one editor. If the host offers no reliable change signal, keep a draft for that capability. A matching PID and cursor alone are insufficient. Never inspect the conversation to infer identity.

**D4 · Respect cancellation and time.** Esc revokes unclaimed work. Once the host has received a request, wait for evidence and never claim rollback. Releasing twice, late partials, duplicate finals and old receipts must have no effect on a newer session. Allow a new session while an old animation ends.

- Separate key-down, first audio frame, first voice activity, first visible character, release, final result and confirmed insertion timestamps. Exclude the listening hint from first-character timing.
- Exit after 5 seconds of initial silence. Pauses after speech do not commit text. Warn at 50 seconds. At 60 seconds stop and keep the partial utterance for review without automatic insertion.
- At 3 seconds after release show a cancellable explanation. At 5 seconds expire the write permit. Keep an available final result. If a write was already attempted, show uncertainty. With no transcript, report a recoverable timeout. No late callback may write.

### Recovery must never block the next hold

Maintain two independent memory slots. **Latest failed draft** expires five minutes after that failure. **Most recent confirmed result** expires after 60 seconds. No disk history. Each slot owns its own generation and timer. The isolated practice editor has a separate lifetime.

| Event | Effect on the failed draft | Feedback |
|---|---|---|
| Start, cancel, silence, permission denial, crash before a new final | Preserve the earlier slot and its original expiry | No mandatory dialog. Recording remains available. |
| Verified write | Leave any previous failure untouched. Replace only the success slot. | Collapse the overlay silently. |
| A new final cannot be inserted | Replace the previous failure immediately and start a fresh five-minute timer. | “Not inserted · Draft saved” with access from the menu bar. No overwrite prompt. The change affects only the in-memory recovery slot. |
| A submitted write lacks confirmation | Replace the failed slot with this transcript and flag it as uncertain. | “Check the original field.” Never suggest automatic retry. |
| Copy or dismiss | Copy only the selected slot on an explicit action. A failed copy preserves it. Dismiss affects only that slot. | “Copied” only after success. No requirement to copy or clear before recording. |
| Expiry, lock or quit | Expire only the matching generation. Lock and quit clear both slots, cancel pending work and release capture. | Never alter host text or clear the system clipboard. |

**Acceptance example** — A fails, B is canceled, C succeeds, D fails. A remains available through C. D replaces A without a prompt. A’s old timer cannot clear D. C is still available until its own expiry. Starting E always works. Ordinary users never encounter a test cleanup step.

## 05　Engineering design

Keep the existing Handy fork on `prototype/nsh-macos`. The starting point is `181bac9` and the prototype build is 0.5.4. Keep NSH, Rust and Swift in the same product tree. The Mac path has one inference runtime, transcribe.cpp 0.6.0 with Metal. Reuse Handy’s recorder, capture sink, Silero VAD, smoothing and isolated worker. Do not introduce another runtime, web UI or general plugin system.

~~~text
Hold or toggle → permission check → freeze target → session ID
         ↓                                             ↓
  model availability → audio frames → VAD → local recognizer
                                              ├─ partial → one preview
                                              └─ final → revalidate
                                                           ↓
                                             claim permit once → host
                                                           ↓
                                    confirmed / not written / uncertain
                                                           ↓
                                       independent memory slots + HUD
~~~

| Owner | Implementation boundary | Tests |
|---|---|---|
| Session (`session.rs`) and app (`main.rs`) | Rust owns Idle → Capturing → Stopping → Transcribing → Awaiting receipt → Idle. Represent readiness separately. Accept callbacks only for the matching ID and stage. Move result storage to a small recovery module. | Deterministic clock, duplicate events, late acknowledgements, cleanup and independent slot expiry |
| Models and settings | Add a catalog-backed resolver and a versioned local preference store. Load asynchronously with generation IDs. Switch only when idle. Retain the prior selection until the new model starts successfully. | Missing, corrupt and interrupted files. Failed switch, stale completion, restart and offline reuse |
| Capture (`capture.rs`) and worker | Capture audio and emit ready, meter, partial, final, canceled or failed. Distinguish user release from duration cutoff. Flush trailing frames once. Worker recovery cannot replay delivery. | Cold start, onset and tail clipping, initial silence, disconnect, crash, timeout, memory and idle release |
| Swift bridge (`Panel.swift`) and target (`Target.swift`) | Confine shortcut capture to the focused editor. At runtime, match configured actions and monitor navigation signals required for safety. Check permissions, target and ownership. Never log key values, field values or context. | Left and right distinction, chords, lost release, focus churn, protected controls, user edits and lock |
| Delivery (`Delivery.swift`) and input source (`InputSource.swift`) | One ticket, one destination, bounded IPC and a typed receipt. Verify peer identity. Remove the desktop-path assumption before enabling the helper after installation. | Zero-preview commit, replacement, lease loss, untrusted peer, interrupted writes and cleanup |
| NSH HUD (`hud.rs`) and menu bar | Present derived state. The animation never authorizes writing. Keep shortcuts and recovery alive when the panel closes. Explicit Quit tears everything down. | Early release, long captions, reduced motion, multiple displays, fullscreen, panel close and reopen |

### Model acquisition and settings persistence

The pinned Handy model catalog (`catalog.json`) supplies repository, immutable revision, variant, byte count and SHA-256. Verify these values together. The download UI should display decimal file sizes and actual free-space needs.

| Model | File at the baseline | Choice |
|---|---|---|
| Qwen3-ASR 0.6B · Q8_0 | 850,423,456 bytes · about 850 MB | Required for the default path. Reuse a verified matching file before asking to download. |
| Nemotron 3.5 Streaming 0.6B · Q8_0 | 751,094,240 bytes · about 751 MB | Optional, only on request. Explain the language trade-off before switching. |

Resolve a verified managed file or compatible existing cache. On a miss, show size and ask before downloading from the pinned source. Check space, download to a staging file, verify bytes and digest, then rename atomically. A canceled, offline or corrupt download must leave the prior model usable. Retry without external instructions. Never delete another app’s cache or require an existing Handy installation. Do not fetch weights in the background without an explicit choice.

Persist Live Preview, action bindings, microphone identifier and onboarding state. Derive the recognizer from Live Preview. Preserve valid shortcuts on upgrade. Never infer permission to download from a saved caption preference. Start with preview off unless it was explicitly enabled and the local model is verified. Validate a candidate binding before replacing its predecessor. Roll back failed changes. Ignore obsolete automatic-copy flags. Recheck OS permissions on activation. If a preferred microphone disappears mid-session, stop safely. Show the fallback device before the next recording. A missing model must never silently select a cloud service. Offer the last verified local mode or an explicit download.

<a id="privacy-access"></a>

### Privacy

- Capture audio and transcribe locally. Permit network access for user-initiated model acquisition only in this scope. No analytics, accounts, prompts or API keys. Release audio buffers when the session ends. Keep diagnostic metadata local and exclude spoken content, window titles, paths containing personal information and chat identifiers.
- Show which permissions are granted, how to repair access, and how to discard a recent result or draft. In a local-only build, Privacy is available without an account, provider or API key.

### Installation and upgrades

- Test a stable application identity and install path across two upgrades. Verify the running app’s access after restart, even when the system toggle appears enabled. If access is stale, open the correct settings pane and explain recovery. Never reset unrelated permissions or automate user consent.
- Keep a runnable previous bundle and compatible preferences. Stage and check the replacement before swapping. Upgrade only when idle. Preserve recoverable drafts until they expire or the owner explicitly releases them. Revert on startup, model or shortcut regression. Recheck permissions after rollback.
- A locally signed developer build can validate functionality. Wider distribution requires separately verified licenses for the app, weights, input source and resources, a suitable signing identity, notarization and a tested update path. Treat an unresolved requirement as a release blocker.

## 06　What still needs a person

**There is enough evidence to start the Mac implementation once authorized.** The owner has confirmed the basic hold interaction. Keep the recognition defaults and both existing display modes stable while testing. A second architecture review is warranted only if measurements expose a constraint that the current design cannot meet. These checks separate user judgment from engineering work.

| Case | Engineering owns | When the owner is needed | Decision rule |
|---|---|---|---|
| Custom shortcuts in everyday typing | Test taps, uppercase letters, Shift-selection, repeated keys, lost release and long holds on a real keyboard. | If an ordinary typing gesture starts capture or the first word is clipped, ask the owner to try two timing variants on their keyboard. | Measure false starts and clipped words across keyboards. Preserve the chosen gesture or offer a tested alternative. |
| Feishu and Chrome | Repeat mid-sentence insertion, empty drafts, switching, editing, cancel and missing receipts on a single candidate. Supply blank disposable targets and clean only our exact test text. | A physical hold or a personal workspace that only the owner can access. Ask for a short live trial after automated checks. | Any wrong destination blocks that route. Keep recovery available. The owner never has to approve an unsafe write. |
| Missed result | Prove nonblocking replacement, separate expiry and no clipboard change. | Only if actual use shows that one failed slot loses needed work. | Latest failure wins. No cleanup step is required. |
| Voice quality and motion | Measure mixed-language errors, first word loss, quiet speech and preview timing. Compare sample playback to real input. | A short session using the owner’s normal voice, vocabulary and microphone. | Keep Qwen as default. If preview causes distracting corrections, keep it opt-in and adjust or disable that surface. |
| Install and upgrade | Stage signed builds, test rollback, verify access and avoid unnecessary permission prompts. | System prompts, physical device actions and developer credentials that only the owner may supply. | Do not bypass a prompt. Continue independent work. A recurring permission reset blocks the unattended upgrade claim. |
| Scope or trust boundary | Document evidence and give the smallest alternative with costs. | Before sending externally, spending money, changing privacy, introducing a new runtime or replacing the keyboard. | No silent expansion. Leave the affected work parked until a decision. |

### One owner walkthrough before daily use

Use a private, unsent scratch conversation. Try a quiet sentence with a name, a negation and an acronym. Append a second sentence. Start a third and switch away, then dictate again immediately. Finally type capital letters normally. Report only an interruption, a wrong word or an unexpected destination. The engineer handles timing, reproduction and cleanup. This walkthrough supplements the scored trials.

## 07　Execution order after approval

**Start only after approval of this scope.** Work through the rows in order. Keep each checkpoint runnable, save local commits and evidence and continue without waiting for ordinary design or code reviews. Only the exceptions in §06 require returning to the owner.

| Work | Deliverable and implementation | Exit evidence |
|---|---|---|
| 1 · Remove the recovery interruption | Replace the single output and blocking draft flag with two independent slots. Change the HUD and practice actions. Remove the “copy or clear first” condition. | M66, M67, M81–M83, M111. Record A → cancel → success → D, stale timers and explicit copy failure. Demonstrate a fresh hold immediately after a missed delivery. |
| 2 · Validate installation identity early | Inventory the bundle and helper identifiers, packaging, signing and path assumptions. Keep the existing runnable build. Try a staged upgrade before investing in first-run UI. | M70, M90. Record the running app’s permission state. If stable signing needs the owner, continue model work independently. |
| 3 · Complete C, first use | Resolve the catalog, verify existing files, ship one model acquisition flow, persist choices and make license and storage information visible. Add microphone and permission guidance. | M54–M58, M84–M86, M107, M109. A clean account, an offline cache, an interrupted transfer and a failed switch each have an observable recovery path. |
| 4 · Complete E, daily operation | Add the menu bar, panel lifecycle, one compact settings page, a shared shortcut recorder, independent hold and hands-free bindings, interruption recovery, lock cleanup, initial silence handling, 50-second warning and draft-only cap. | M59–M68, M87–M89, M93–M102, M108, M112–M114. Close and reopen, sleep, unplug, lock, deny access, change devices and re-dictate without relaunching. |
| 5 · Finish D, cross-app safety | Reuse the same routes. Test shared empty editors, keyboard-only navigation, app switches and actual composition. Add capability checks only where needed. | M01–M53, M73–M80 and M110, graded by supported surface. Record exact build and host versions. Publish the tested scope in the local handoff. |
| 6 · Complete F, candidate | Package an installable app, run the full release checklist, compare performance, prepare rollback and deliver one build for the walkthrough. | M69–M72, M90–M92, M103–M106. Include an install guide, known limitations, test evidence and a decision on readiness. Start the 14-day trial only with the owner. |

The smallest useful checkpoint is recovery plus a verified offline startup. The implementation ends with a private candidate or a clear account of any failed release gates. A feature-complete build with unverified live hosts remains an MVP. Do not calculate a launch date from prototype coding speed. Re-estimate after the clean-install and upgrade tests.

### How to report progress

At each checkpoint, share the runnable build or test log, the exact user task that now works, the evidence still missing and the next checkpoint. Ask the owner only if a decision or physical action blocks the affected work. Separate engineering status from product acceptance. A successful compile does not establish a usable workflow.

### Engineering handoff

- Work in the existing `Handy/src-nsh` tree. Inspect the current branch, dirty files and bundle version first. Preserve user edits, the prior build and existing model caches. Keep the upstream Tauri app buildable.
- For each checkpoint, add a failing test for the target behavior, make the smallest change, run focused checks, then regression checks. Use the native test harness, the actual built app and real empty host documents. A screenshot or a synthetic UI event cannot prove microphone or host success.
- Use the prototype build and verification guide. Run Rust formatting, linting, locked tests, Swift checks, packaging, signature verification and both relevant model smoke tests. Confirm that the running executable and bridge match the bundle tested.
- Log the build, commit, case IDs, reproduction steps, pass/fail counts, timing summary, outstanding risks and rollback instructions. Leave reports here, outside the knowledge base. Never send test messages or open external reviews as part of this run.
- Stop the affected integration on any safety regression. Preserve reproducible evidence without private data. Continue work on independent checkpoints. A failed optional feature cannot silently become a mandatory dependency.

## 08　Release decision and evidence

[English acceptance register](../verification/mac-acceptance-register.csv) · [Settings research](../research/mac-settings-study.md)

**Baseline coverage** — The 80 original cases contain 13 recorded passes, 5 partial results and 62 unrun cases across several builds. The English register preserves those IDs and adds 40 checks. M107–M114 cover candidate interactions. M115–M120 are later product tests and do not gate the Mac candidate. Every candidate field starts unverified. Historical results guide prioritization and cannot certify a different build.

| Gate | Proposed threshold and measurement |
|---|---|
| Correct delivery | On each core surface, 20/20 deterministic insertions, exactly once at the requested caret, with intact surrounding text, unchanged clipboard and proper readback. Test empty and middle positions separately. |
| Safety | At least three runs per applicable interruption. Zero wrong targets, duplicate commits, unexpected sends, overwritten edits, sensitive leaks, automatic clipboard changes or false success reports. A safe draft counts as a failed insertion on a normal task. |
| Real speech | At least 18/20 preselected, ordinary 5–15 second tasks per core surface must land once, preserve intent and require no manual edit or rerecording. Include quiet speech, English names, acronyms, dates, numbers and negation. Record failures by reason. |
| Responsiveness | Warm release to editable text median ≤1.5 s and nearest-rank p95 ≤3 s. Report misses and timeouts separately. Log cold start, first usable audio, inference and host time independently. |
| Optional preview | Median first actual character ≤1.5 s from the first audio frame. At least 18/20 appear before release. No revisions to confirmed prefixes. Keep the trailing hypothesis visibly revisable. |
| Daily value | Compare matched messages using typing, Handy and this build. Count waiting, reading, manual corrections and repeats. Cap at 90 s and mark unfinished runs. After 14 days review paired time, voluntary reuse and the reasons for returning to typing. |

**Core surfaces** are TextEdit plain text, Chrome textarea and Feishu chat. Chrome rich text, Feishu documents and inline composition each require separate evidence before inclusion in a support claim. An optional surface can be excluded only if it fails safely. The clean-install, upgrade, privacy and recovery checks remain mandatory even on a single owner’s machine.

### Why the defaults are credible

The mixed-language trial used 20 natural utterances from two speakers, 20 ms audio frames at real-time speed, Metal, Q8_0 and transcribe.cpp 0.6.0. Error rates use Chinese characters and English words. Figures below are warm medians and measured before host delivery.

| Recognizer | First text | Release to final | Mixed error rate | English terms retained |
|---|---:|---:|---:|---:|
| Qwen 0.6B batch | At completion | 179 ms | 7.6% | 33/39 |
| Nemotron 3.5 streaming | 1.11 s | 79 ms | 23.9% | 14/39 |
| Voxtral Mini 4B Realtime | 2.11 s | 1,192 ms | 19.3% | 30/39 |

An offline comparison found that replacing Nemotron previews with Qwen finals would change confirmed prefixes in 15/20 utterances. These samples justify the initial trade-off. They do not predict an individual user’s error rate.

| Evidence | What it establishes | Open risk |
|---|---|---|
| 0.5.0 · session and TextEdit | Ticket checks, single insertion and readback | Physical Esc, real speech and upgrades |
| 0.5.1 · host checks | 20/20 fixed results in each of TextEdit, two Chrome editors and a separate native fixture | End-to-end performance and real chat changes |
| 0.5.2 · Feishu | Ten first insertions and ten appends in the official assistant’s chat, with independent UI checks | A fixed sample and a separate delivery harness do not validate live speech, mid-sentence changes or all chat destinations |
| 0.5.4 · shortcut checks and running UI | On the trial Mac, the owner selected left Shift. Right Command was already in use and the external keyboard did not produce a usable Fn gesture. These observations motivate configurable bindings. | Custom shortcut recording, accidental activation while typing, the 60-second cutoff, permission resets and the blocking recovery prompt |

## 09　After the private candidate

<a id="voice-commands"></a>

<a id="smart-organization"></a>

### Smart Organization and translation

**V2 proposal.** One text-processing service supports two paths. Smart Organization chooses a useful structure from the utterance when the user enables it. Translation changes language only on a deliberate request. V1 continues to insert the original transcript.

**Smart Organization.** Offer one setting for automatic cleanup after speech. No command vocabulary is needed. Start with the current utterance as context. Do not read surrounding messages. Preserve the speaker’s tone, language mix, sequence, uncertainty, names, numbers and negation. Favor the smallest useful edit.

| What the speaker says | Expected behavior |
|---|---|
| “今天有三件事，第一确认预算，第二联系 Lisa，第三更新 API 文档。” | Present three ordered items without requiring “make a list.” Preserve the order and the original terms. |
| “我和 Lisa、Tom、Alex 一起开会。” | Keep one sentence. Several names are not separate tasks. |
| “我先确认预算，然后才能决定要不要上线。” | Preserve the dependency and uncertainty in prose. Do not turn the two clauses into independent commitments. |
| “嗯，明天三点，不，四点开会。” | Remove filler and honor the explicit correction to four. Keep both times if the speaker is comparing options. |
| “先别改 API，等 Lisa 确认。” | Preserve the negative, the name and the technical term. Do not translate or change the tone. |

Use paragraphs for genuine topic changes and lists for clearly independent items. A short, clear sentence can pass through unchanged. If a field cannot safely accept multiple lines, keep a readable single-line version or offer a preview. Never simulate Return. Evaluate English grammar correction separately against the original, with particular attention to over-editing.

**Explicit translation.** Test one candidate phrase, “翻译一下” (“translate this”). In the first experiment, a nonempty utterance followed by that phrase requests English output. Selected-text translation can reuse the same capability later, with the source range frozen and reviewed before replacement. Never infer translation from a language switch. Treat quotations, negation, ambiguous endings and empty requests conservatively. Earlier command tests matched four of six deliberately tricky negative examples.

**Responsibility.** The app owns the opt-in, source boundary, trigger check, cancellation, original text and safe delivery. The language model proposes wording and structure within the requested operation. A translation request uses the original once. It does not first pass through cleanup. No separate list, summary or tone commands are planned for the initial experiment. Summarizing or changing register requires separate user intent and must never happen silently.

**Acceptance.** Compare the raw transcript and the organized result for usefulness, edits required and changes in meaning. Test paired examples with and without genuine enumeration, quoted translation requests, unsupported multiline fields, canceled work and lost focus. Preserve the original for recovery on failure or unwanted edits. A model output must never authorize a host action.

<a id="local-first"></a>

### Local-first processing and optional BYOK

**Proposed for evaluation after V1.** Core dictation works offline after model setup. Capture, recognition and input delivery stay on the device. Smart Organization can run with one optional local model. A user may separately opt into higher-quality English editing or translation through a provider they configure. Supplying a key alone never enables transmission.

- **Local mode.** No speech, transcript, field contents or vocabulary leave the device for inference. Keep local editing available when offline. If no local editor is installed, offer the original transcript.
- **Provider mode.** Require an explicit choice per operation, default off. Before first use, identify the actual destination and show which text will leave the device. Send only the required text and instructions directly to the chosen endpoint. Exclude audio, surrounding conversation, app metadata and other drafts. No product-operated relay. Show provider billing and retention terms. Keep credentials out of logs and prompts.
- **Failure and revocation.** Never switch from local to cloud automatically. On timeout or error, preserve the original and offer local retry. Disabling the option stops future requests. Changes cannot retract text already transmitted.
- **Evaluation.** Compare on the same consented test texts, including language drift, negation, privacy, cost and end-to-end delay. No cloud inference was tested in the local English comparison. Use a mock endpoint to verify the payload and absence of automatic requests before any live trial. Model output remains text only.

<a id="connections"></a>

### Connections

A connection describes a service the user can reach. Add, test, change or remove a provider, endpoint, model and BYOK credential here. Save credentials in Keychain. Test only on a deliberate request, with a disclosed non-personal sample. Saving, testing and reconnecting never enable cloud processing.

**Independent consent.** Privacy controls permission to send text. A request requires both a valid connection and active consent for that feature and destination. Changing the destination requires fresh consent. Removing the connection disables its dependent cloud routes. Never switch to a different service automatically.

**Acceptance.** Connect and test a provider with all cloud permissions off. Dictation must remain local. Enable translation only, verify that ordinary text and grammar correction remain local, then revoke translation without deleting the key. Verify that no further user text leaves the device. Remove and reconnect the service and verify that all cloud features stay off.

### Mobile input

A keyboard must support Pinyin, English and voice in one editing flow. Retain only the semantics of start, partial, final, cancel, capability and receipt across platforms. Android owns its input service and editor connection. iOS must prove the containing app and extension can start recording, return to the correct field and recover after interruption. Prototype “type → dictate → edit” on each real device before choosing a keyboard base, local model or service. No shared desktop process model is assumed.

**Reference material.** [Cross-platform source review](../architecture/cross-platform-review.md) · [Architecture decisions](../architecture/decisions.md) · [Competitive landscape](../research/competitive-landscape.md). These materials supply evidence. This document defines the proposed implementation scope.

<a id="s10"></a>

## 10　Detailed product and UX contracts

**Review the experience** · [UI Concept Mockup](../design/mac-dictation-adaptive.png) · [Settings Mockup](../design/mac-dictation-adaptive-settings.png) · [Acceptance cases](../verification/mac-acceptance-register.csv)

The product goal, privacy boundary and non-goals apply to every surface. These contracts describe proposed behavior. The section links below open a local design simulation. The Chinese labels are shipping-copy candidates. The prototype uses sample text, a simulated clock for capture, mock device and permission states, and no network. Its results cannot certify hardware, OS permissions, inference, retention or delivery to an external app.

### How to review the prototype

Test a preference in Writing Tools. Choose the English grammar example. Compare the original with correction on and off, then try the sentence in the sample editor. Returning to Settings preserves the selected example and preference. Test a Personal Dictionary entry by adding the sample alias and checking its preferred spelling.

Start in Settings. Open “原型选项” below the window for release scope, setup, simulated clients and failure conditions. The sample Mac profile has Left Shift assigned. A fresh install still requires an explicit shortcut choice. These controls are for review only. Use the menu for practice, recent results and downloads. The prototype keeps preferences only until reload and uses prepared examples for writing assistance.

1. **Insert or interrupt.** Start a sample and switch from A to B during capture. Return and finish. Inspect recovery and immediately dictate another sentence. Try an uncertain receipt from the scenario selector.
2. **Configure.** Record a supported shortcut, force a conflict, cancel the optional model download or enable Live Preview and change the simulated client in “原型选项”. Only this open page responds to simulated bindings.
3. **Check cloud consent.** Save the mock credential, test it, then enable only translation in Privacy. Return to Connections and remove it. Verify all three cloud permissions are off.

### Traceability

| Map area | Entry and outcome | Contract | Cases |
|---|---|---|---|
| 01 · Onboarding | First launch → first editable sentence without a required account | F1 | M54–58, M84–86, M107 |
| 02 · Voice input | Button, chosen hold key or toggle → one session | F2 | M63–65, M87, M93–102, M108 |
| 03 · Recognition | Local default or optional streaming → one final | F1, F3 | M55–57, M69, M86, M109 |
| 04 · Text processing | Explicit writing preference → reversible text only | F7 | M103–106, M115–116 |
| 05 · Delivery | Frozen caret → one confirmed insert or recoverable result | F3, F4 | M01–53, M73–80, M110 |
| 06 · Personalization | Dictionary → inspectable preferred spellings | F8 | M117 |
| 07 · Recovery | Menu → independent results, immediate next hold | F4 | M66–67, M81–83, M111 |
| 08 · Settings | Mac candidate · one compact page with a Privacy link | F2, F5 | M88, M93–102, M112 |
| 09 · Appearance and motion | A single visible output → readable feedback | F3, F6 | M69, M89, M113 |
| 10 · System integration | Menu, sleep, upgrade or mobile handoff → predictable state | F5, F9 | M60–62, M68, M70, M90–92, M114, M120 |
| 11 · Privacy and data control | Separate consent and service configuration → explicit data path | F5, F8 | M59–60, M91, M118–119 |

F1–F6 describe the private Mac candidate. Within them, streaming and inline delivery are conditional on the corresponding capability. F7–F9 define later experiences. Their absence must never leave placeholders in the candidate UI.

<a id="f1"></a>

### F1 · First use and local model acquisition


**First useful result.** The person can edit a practice sentence before they are asked for system-wide access. A returning user with a working setup goes directly to the menu bar. Each step can be resumed without repeating completed work.

| State | Screen and action | Transition and failure rule |
|---|---|---|
| Checking | Show “正在检查本地模型” if checking takes long enough to be visible. | Verify a matching managed file or shared cache. A valid cache skips the download entirely. |
| Model missing | Show one default model, size, location and “下载并继续”. Offer “稍后”. | A deliberate press starts one transfer. Deferring leaves a visible Resume entry. No usable model means no live capture. |
| Downloading | Show transferred bytes, total, progress and Cancel. | Cancel before activation retains the previous working model. A network interruption offers Retry. Never present a partial file as ready. |
| Verifying or loading | Explain the step. Allow dismissal of the panel without losing progress. | Verify before activation. Wrong digest or low disk space shows the affected file size and a recovery action. Never remove a shared file. |
| Practice | “播放样音” uses bundled audio. “试着说一句” requests microphone access at first use. | Insert only into the practice editor. No sample ever enters another application or the recovery slots. |
| Activate | Offer “设置快捷键” and “先用按钮”. Show why Accessibility is needed before “打开系统设置”. | On return, query the running app. A permission grant makes the next gesture possible. It never starts a session. |
| Ready | Offer a private scratch-field test, then “完成”. | Return to the previous editor only by user choice. Never replay the practice result. |

If the user denies the microphone, keep sample playback and device help available. With microphone access but no Accessibility permission, keep manual practice and explicit copy available. When the system says access is on but the app disagrees, show “授权尚未生效”, the running bundle path, Recheck and the OS settings link. Do not remove an existing permission silently.

<a id="f2"></a>

### F2 · Activation and input ownership


| Entry | Start | Finish | Other input |
|---|---|---|---|
| Hold binding | Arm on an isolated gesture. For a single modifier, use 250 ms as the initial threshold. | Release once. A missed key-up must never leave an open microphone. | A short tap, unsupported event or a chord during arming cancels the pending hold. Preserve ordinary typing. |
| Hands-free binding | A deliberate press starts capture. Ignore key repeat. | A second distinct press finishes. Esc cancels. | Never install an implicit second binding. Reject a duplicate before saving. |
| Practice button | Only after the user presses Start in the panel. | Finish, Cancel or Esc. | The practice editor is the only destination. |
| Menu action | Choose Practice to open the local editor. External dictation requires its own deliberate shortcut. | The user can stop or cancel an active recording. | Opening or closing a menu alone cannot start recording or change the destination. |

In the shortcut recorder, suspend live triggers. Record a supported modifier, function key or chord. Show which side the OS actually reported. “试按” must show down and up without opening the microphone. Save atomically after validation. Escape, clicking away or a failed registration preserves both previous bindings. If no key arrives, offer another key and the practice button. No keyboard remapping.

Capture an initial target identity at arming and recheck it when capture begins. Ignore stale releases from prior gestures. A second start during a pending write cannot create a second submission. A new hold after a terminal result may interrupt the closing animation immediately. Configuration changes are disabled while a recording or commit is active.

<a id="f3"></a>

### F3 · Visible states and timing


**One session owns the overlay.** The screen containing the active editor takes priority. If its bounds are unavailable, use the screen containing the pointer. Place the overlay above the safe bottom edge. Keep it on that display for the session. Never steal keyboard focus. If the display disappears, reposition the overlay and revalidate the original target.

| Event | Visible treatment | Behavior |
|---|---|---|
| Activation accepted | Show preparation only if needed. Never animate a listening meter before audio arrives. | Allocate a session ID, freeze choices and check permissions. If no audio arrives within four seconds, show “麦克风未就绪”. |
| First frame | Waveform in a compact capsule, or a dark caption strip with “正在听…”. | Start the initial-silence timer. A placeholder is never counted as recognized text. |
| Speech or pause | Voice controls the amplitude. Pauses settle quickly without ending the session. | Replace only the current hypothesis. Preserve the confirmed prefix. No repeated insertion of partial transcripts. |
| No speech for five seconds | “未检测到语音” followed by dismissal. | Stop without generating a draft or changing previous results. |
| 50 and 60 seconds | Warn “还可录音 10 秒”. At the limit show “已到时限，草稿待确认”. | Stop capture at the cap. Retain a safe final for manual use only. Do not submit a potentially truncated sentence. |
| Release | If still processing after 160 ms, make room for “正在转写”. Keep a longer caption at its current width. | All audio ends here. The write deadline starts at release, including any inference wait. |
| Three seconds | Show the pending stage and “Esc 取消” before submission. If already submitted, show “正在核对写入”. | Never promise cancellation of an issued write. |
| Five seconds | Distinguish no transcript, unsubmitted final and uncertain host result. | Expire the permit. No late write. A final already available can be recovered. |
| Confirmed | Withdraw directly in about 520 ms. Floating captions retain the short reading hold in §03. | No success badge, second caption or surprise clipboard change. |
| Explicit copy | Show “已复制” only after clipboard success. | On failure show “复制失败，请重试”. The source remains available until expiry. |

<a id="f4"></a>

### F4 · Recovery and failure ownership


**Use the receipt to choose the message.** “未写入，已留草稿” means no submission occurred. “请检查原输入框” means a request may already have taken effect. The latter never exposes a retry-in-place action. A failed draft is visible only on deliberate retrieval. The menu title may indicate availability without revealing words.

| Action sequence | Required state |
|---|---|
| A loses focus before the write | Original and newly focused fields are unchanged. A is recoverable for five minutes. |
| B starts and is canceled | B starts without a recovery dialog. A and its original expiry remain unchanged. |
| C succeeds | C enters its own verified field exactly once. A is still recoverable. C can be copied for 60 seconds. |
| D fails before A expires | D immediately replaces A in memory. C remains until its separate expiry. No overwrite or clear step. |
| An old copy callback or timer arrives | Match both slot and generation. No stale operation may remove a newer result or misreport its status. |
| Lock, quit or entry into a protected field | Lock and quit purge both slots and scratch state. Protected input aborts the affected session and retains none of its content. Never clear the system clipboard. |

A safe target with no writable route permits local capture and manual retrieval. An unknown safety state blocks external capture. If a target changes while a marked range exists, relinquish ownership. Never delete text the app cannot prove it owns. If the host may have committed on blur, use the uncertain message.

<a id="f5"></a>

### F5 · Daily surfaces and settings


**Working default for review.** Clicking the menu bar icon opens a lightweight menu. It keeps the full panel closed until requested. The menu exposes current readiness, recording actions, Practice, available results, Settings, downloads, About and Quit. Closing a window hides it. Quit stops capture and workers. No transcript appears in a passive menu title or notification. The app may indicate a pending recovery without a growing unread count.

- **Shortcuts.** One entry opens the shared recorder from §03. The active gesture is visible in practice. Clearing both leaves the practice button usable.
- **Microphone.** Show the resolved device, a deliberate test action and System default. Stop safely on disconnection. Never switch microphones mid-sentence. Explain the fallback before the next capture.
- **Live Preview.** Show the additional size and language trade-off before activation. Enable only after verification and a successful load. Cancel, failure or an offline miss preserves the working choice. Turning preview off keeps its files. A build without streaming omits the row.
- **Privacy.** A permanent link explains local operation, access and retention. Show the app’s observed permission state independently of any system switch. A provider connection is never required for this page.

<a id="f6"></a>

### F6 · Presentation and accessibility


Use the existing monochrome NSH surfaces, system type, dark recording capsule and grayscale response meter. Primary actions should be evident by contrast and text. Keep one primary action per state. Avoid repeated status text and visually identical menu items for different outcomes.

| Concern | Design requirement |
|---|---|
| Keyboard and VoiceOver | Tab order follows the visible reading order. Announce capture start, failure, completion or recovery once. Suppress per-frame and per-token announcements. Escape cancels the innermost pending operation. Restore focus on dismissal. |
| Motion | Use §03 dimensions and timings. Reduce Motion replaces travel and collapse with a static state change. Never rely on motion or color alone. |
| Language and scale | Wrap long names, shortcut labels and permission instructions. Keep controls reachable at enlarged text sizes. Preserve mixed-script punctuation and Unicode grapheme clusters. |
| Interruption | Preserve device and model choices across sleep. Never resume a microphone automatically. Ignore stale callbacks after relaunch or worker recovery. |

<a id="f7"></a>

### F7 · Writing assistance


Keep the raw transcript available. If no transformation is enabled, pass it through. If an explicit translation request is valid, translate the original once. Otherwise run only the enabled cleanup or correction behavior. If both are enabled, request one bounded edit with both constraints. Check names, language spans, technical terms, numbers, negation and uncertainty before offering the result.

A conjunction of names stays prose. A clear sequence of independent tasks may become a list. Preserve an intentional repetition. If structure or intent is ambiguous, keep the original. Translation requires an explicit request. A selected passage can be changed only after an explicit Apply and a successful recheck of its original range. Unsupported multiline hosts receive a recoverable draft. Never convert a dictated question into an answer or a request into a task.

<a id="f8"></a>

### F8 · Vocabulary, Privacy and Connections


A Personal Dictionary entry contains a preferred form and optional aliases. Reject ambiguous aliases already used by another entry. Let the user inspect, edit or remove the entry and opt out of learning. Do not infer a replacement across word boundaries or rewrite an unrelated term. Share entries with supported recognition, editing and typing stages. Never present a hint as guaranteed recognition.

**Connections** manages provider, endpoint, model and key. Save locally, mask credentials and perform a test only on a deliberate request with a disclosed sample. **Privacy** owns separate, default-off permission for each action and destination. Empty, invalid or removed connections cannot send user content. Changing destination or model invalidates affected grants. Removing a provider stops dependent routes. Switching off translation leaves a saved connection usable for other authorized purposes.

A provider error offers original text or an explicit local retry. Never fail over to an unapproved destination. Exclude audio, other drafts, surrounding chat and unrelated vocabulary. A custom prompt cannot grant execution or sending authority. Test these flows with a mock endpoint before any live provider trial.

<a id="f9"></a>

### F9 · Mobile and cross-device behavior

On a phone, begin with a visible keyboard microphone beside ordinary typing. Verify Pinyin composition, a completed typed prefix, a dictated middle phrase and a hand-edited suffix in one field. During a permission handoff, retain a local target reference only for the current session. If the user returns to another field, stop automatic insertion and provide recovery. Cancellation releases the microphone. The ordinary keyboard remains available.

Validate this task independently on iOS and Android. A device must never inherit permission grants or enable a microphone through sync. Sync is opt-in, with preferences and vocabulary separately selectable. Exclude audio, transcripts, drafts, secrets and hardware identifiers. Defer the keyboard base and distribution plan until the physical interaction is proven.
