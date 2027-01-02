# Feature map and research

**ChimeIn** · Product design review · 31 December 2026

**What would make people choose voice again tomorrow?** Start with one dependable loop. Open an existing editor, speak naturally, get the intended text once, and keep typing. When delivery fails, the next utterance must still work. Judge the result by time to usable text, including corrections.

[Product brief](product-brief.md) · [Competitive comparable](comparable.md) · [Mac settings study](mac-settings-study.md) · [macOS Milestone 1 spec](mac-v1-spec.md)

[Capabilities](#scope) · [Full settings design](#settings) · [Non-Goals](#non-goals) · [Evidence](#evidence) · [Open decisions](#open-questions)

<a id="scope"></a>

## macOS verification

The [verification skill](../.agents/skills/verify-chimein/features/README.md) maps current macOS entry points to [action and result pairs](../.agents/skills/verify-chimein/cases.csv). Use the [guest fixtures](../.agents/skills/verify-chimein/RUNBOOK.md) for real permission changes, capture, menu actions and interrupted delivery. For example, N018 exercises an empty chat round trip, U212 clears populated recovery slots, and U161–163 change each component of a previously authorized destination. N001–009 cover the interface language and milestone. N024–035 exercise first use and model-dependent actions. D001–016 exercise the developer pack, reviewed imports and limits on sharing vocabulary. N010–016 distinguish permission refresh outcomes.

The [acceptance register](mac-acceptance-register.csv) owns repetitions and candidate evidence. A case references a related gate without certifying it. The capability map also includes proposed and mobile behavior outside the desktop verification scope.

## 1. Product capabilities

**The product is an AI-native input method.** A person can type, speak, edit and continue in the same place. This map covers capabilities across platforms. The macOS specifications define the scope of [Milestone 1](mac-v1-spec.md) and [Milestone 1.1](mac-v1.1-tech-spec.md).

| Area | What people can do | How the product helps without extra setup |
|---|---|---|
| 01 · Onboarding | Try a sample, choose how to start and make a first successful insertion. Return to a missed step later. | Reuse verified local models. Show size and obtain consent before a download. Ask for each permission at the first relevant action. [Setup research](#r1) |
| 02 · Voice input | Hold to talk, start and stop hands-free, use a button or keyboard microphone, cancel, switch microphones and recover from interruptions. | Offer binding capture and a local device test. Respect existing shortcuts. Detect silence, warn before a time limit and preserve unfinished work. [Keyboard trial](#r2) |
| 03 · Speech recognition | Speak in multiple languages within one utterance. Choose final accuracy or early words. Prepare models for offline use. | Start with automatic language detection and one local recognizer per utterance. Explain the trade-off before enabling live text. [Speech trials](#r3) |
| 04 · Text processing | Keep raw text, organize speech, correct English, explicitly translate dictated or selected text and recover the original. | One Smart Organization preference covers fillers, repetition, self-corrections, punctuation, paragraphs and genuine lists. Preserve names, numbers, negation, tone and language. [Correction](#r4) · [Organization](#r5) |
| 05 · Text delivery | Dictate into the focused field, continue typing, preview at the caret where possible and retrieve results safely after focus loss. | Use the active inline lease, direct text replacement, or one single-line Unicode event pair for a verified editable target. If the editor cannot confirm the result, ask the user to check the original field and keep a draft without retrying. A shortcut with verified, stable non-text focus copies the final text once on this Mac. [Host tests](#r6) |
| 06 · Personalization | Maintain one Personal Dictionary for names, terms and preferred spellings. Edit aliases, review learned entries and remove mistakes. | Share entries across typing, recognition and editing where supported. On macOS, post-dictation edit learning starts on and only proposes local pairs; nothing replaces later text until the user adds the pair. While Learn from post-dictation edits stays on, repeated ChimeIn choices of the same non-default spelling against the same page-0 candidate join that suggestion list after three local commits of that pair. Voice mishearing aliases correct dictation and do not block normal pinyin. Protect ambiguous terms from unconditional replacement. |
| 07 · History and recovery | Retrieve, copy or dismiss recent text and start another utterance immediately. | Keep the latest failure for five minutes and the latest success independently for 60 seconds. A new failed result automatically replaces the previous one. Success, silence and cancellation leave it alone. Clear private buffers on lock or quit. [Recovery](#r7) |
| 08 · Settings | Adjust the way input works, see what is active and undo a preference change. | Put frequent choices on one surface. Reveal dependent choices in context and preserve a route back to local defaults. [Full settings design](#settings) |
| 09 · Appearance and motion | Recognize listening, finishing and recovery states at a glance. See the transcript in only one place. | Keep the small dark waveform, immediate Live Preview layout, delayed progress and quiet exit. Follow reduced motion and preserve keyboard focus. [Motion evidence](#r8) |
| 10 · System integration | On desktop, use the menu bar with the panel closed, manage launch and updates, and recover after sleep. On mobile, type Pinyin or English, dictate, then continue editing in one keyboard. Hold Space on the iOS keyboard to dictate; after the host warm session is on, that hold stays in the current app. | Handle device changes, access checks, upgrade and rollback. Use native entry points on each platform. Validate mobile handoff and cancellation on real devices before choosing a keyboard base. Warm standby starts only from an explicit host toggle or a keyboard Space hold, never on cold launch, and releases the microphone after the idle timeout. [Platform review](#r9) · [iOS keyboard](../apps/ios/README.md) |
| 11 · Privacy and data control | Work offline, see what stays local, authorize or revoke text sharing for each feature and control optional sync independently. | Keep audio on-device. No silent cloud fallback, copy on insertion failure, automatic send or recording in protected fields. Sync and personalization need their own consent. [Data boundaries](mac-v1-spec.md#local-first) |

<a id="settings"></a>

## 2. Settings across the full product

See [Design System — macOS settings](../DESIGN.md#62-macos-settings). Dictation is the home screen (including collapsible Permissions & Other Apps); Text Processing (including BYOK Text Service & Cloud Access, Auto Polish, and Voice Commands), Dictionary, and Speech Models live in dedicated left-rail destinations. On Mac, the left rail keeps all four destinations available while the right pane switches cleanly without flicker. [First-use verification](../apps/macos/tests/first_dictation.py) covers four-destination navigation, an offline sample with a clean profile, and that navigation leaves preferences unchanged.

**A small home screen with a clear route to every important choice.** The three everyday controls stay together. Other capabilities have an entry point when they are useful. A feature can be automatic, an action, an optional setting or a safety rule. Only a lasting preference needs a control.

### Everyday controls

| Entry | Default | What opens from here |
|---|---|---|
| Speech to text | One local speech model. | Open **Speech Models** to download one explicitly, or switch installed models in the Speech Model row under **Dictation**. During setup or in Dictation Help, Play Sample shows a real local result without microphone access, text-processing services or external insertion. |
| Optional text processing | Off. Local dictionary corrections still apply. | Open **Text Processing** to configure a BYOK connection, toggle **Auto Polish** (`Clean Up Speech`, `Proofread English`) or **Voice Commands** (`Translate on Request`), confirm cloud sharing per feature in one step, or click `Revoke All Cloud Access`. Selecting or testing a provider alone grants no consent. |
| Shortcuts | Use a button until a shortcut is chosen. Preserve an existing user choice. | Record, test, change or clear hold and hands-free bindings independently. Explain conflicts, unsupported keys and cancellation. On mobile, use the keyboard microphone. |
| Microphone | Follow the system device. | Show its actual name, test input, choose another available device and restore the system default. On disconnect, stop safely and explain the change. |
| Live Preview | On for `Qwen3-ASR 0.6B` on a clean profile. Nemotron stays off until enabled. | Show words at the caret when a verified client is ready, otherwise on the overlay. The switch can turn preview off, and a saved off choice stays off after restart. Turning it off keeps the downloaded files. |

<a id="privacy"></a>

### Privacy

**What happens to my data?** Keep this entry visible even when everything runs locally. Show microphone and Accessibility access, local processing status, temporary result lifetimes, deletion controls and diagnostic data. Explain that audio stays on the device.

For each cloud-capable feature, show whether text can leave the device, the recipient and the data involved. Require explicit permission per feature. Allow revocation without deleting a connection. Keep learning and sync consent independent.

<a id="connections"></a>

### Connections

**Which service can I use?** When external text services are supported, provide a separate entry for the provider, endpoint, model and API key (BYOK). Let people add, test, edit or remove a connection. Store secrets in Keychain and mask them in the UI.

Saving a key makes no request. Test Connection is an explicit action using a fixed sample. Never send a draft or clipboard content in a test. A successful test means the service is reachable. It grants no permission to process user text.

**Example.** A user connects a provider in **Text Processing** and turns on **Translate on Request** with one explicit confirmation. Clean Up Speech stays local/off and Proofread English stays off. Turning off Translate on Request (or clicking **Revoke All Cloud Access** in **Text Processing**) leaves the connection saved. Removing the connection disables all dependent cloud features.

### Optional capabilities

These are destinations within one settings design. Omit unavailable features. Keep supported features discoverable when they are turned off. Show a clear way to disable an enabled feature.

| Entry | What the user chooses | Default and limits |
|---|---|---|
| Writing tools | Enable Smart Organization and English correction independently. Choose a translation language and review an explicit spoken trigger. Preview changes and retrieve the original. | Start with faithful text. One cleanup choice handles lists and prose by context. No separate list, paragraph or filler switches. Translation always requires intent. |
| Personal Dictionary | Add a preferred term and optional aliases, edit or delete entries, and review suggested corrections from confirmed post-dictation edits. Offer import and export when justified. | No separate Word Replacement screen. Learn from post-dictation edits starts on and can be turned off. Learning proposes pairs only; nothing becomes a replacement until the user adds it. An alias must have an unambiguous match. A word list never grants permission to read other content. |
| Keyboard & languages | On platforms with a full keyboard, choose layouts, Pinyin and English behavior and the voice entry point. | Respect the current keyboard on desktop. Mixed-language dictation should work without configuring layouts. Show only platform-relevant choices. |
| Personalization & sync | Opt into learned preferences or cross-device sync separately. Review and delete learned entries. Choose which preferences and vocabulary to sync. | Off by default. Exclude recordings, transcripts, credentials, device IDs and local permission grants. Never enable cloud processing on a second device by syncing a preference. |

### Actions and automatic behavior

| Need | Where it belongs | Expected behavior |
|---|---|---|
| Prepare or remove models | First use, the feature requesting a model and Manage Downloads | Show size, local availability, progress, verification, retry, cancellation and storage ownership. Keep the last working choice on failure. Remove only owned files with confirmation. |
| Repair permissions | The affected feature and Permissions & Privacy | Explain the missing permission, link to the right OS panel and recheck the running app. A grant never starts capture. |
| Retrieve recent text | Menu bar or keyboard recovery action | Keep failed and successful results distinct. Manual copy only. No forced cleanup, automatic retry or transcript inbox. |
| Launch, update and troubleshoot | App menu and About on desktop | Expose launch at login, version, update checks, recovery guidance and deliberate diagnostic export when supported. Keep update and diagnostic actions out of the recording flow. |
| Make speech readable | Automatic recognition and opt-in writing tools | Handle language detection, voice activity and list versus prose formatting in the appropriate processing step. Do not expose engine thresholds, decoding flags or separate formatting commands. |
| Show status and deliver text | Native host integration | Choose overlay, placement, inline eligibility and insertion route automatically. No controls can disable target verification, override secure input or permit automatic sending. |

<a id="open-questions"></a>

### Decisions to keep open

| Candidate | What would justify exposing it |
|---|---|
| Long-form dictation, language hints, sound cues, punctuation or spacing overrides | Repeated user failures that the automatic behavior cannot address. Test each independently before adding a setting. |
| Overlay placement, themes and app-specific profiles | A repeatable accessibility, visibility or workflow need. Preserve consistent cues and avoid per-app delivery logic. |
| Custom text-editing prompts and personal writing style | Users need edits that built-in modes cannot express. Keep transformations reversible and text-only. |
| Snippets, persistent history, search and retention choices | Demonstrated demand for reuse beyond vocabulary correction or short-term recovery. Define separate storage, consent and deletion behavior first. |

**Dependency checks.** Canceling an optional download leaves the previous behavior active. Disabling a writing tool stops its future requests. Removing a provider must disable every route that depends on it and offer local processing or original text. Switching devices must never carry over access or enable a microphone. Resetting preferences must explain its scope and leave personal vocabulary intact unless separately selected for deletion.

<a id="non-goals"></a>

## 3. Non-Goals

**No voice AI agent.** A user can dictate a question into an AI tool, organize a to-do list or request a translation. The input method produces editable text. It never answers the question, carries out the tasks, searches external sources, changes recipients or submits the result. Apply this boundary to every release, including custom prompts and future processing modes.

[Examples and release checks](mac-v1-spec.md#non-goals)

<a id="evidence"></a>

## 4. Evidence behind the map

**Model choice.** Review the [competitive comparable](comparable.md) and [confirmed direction](../README.md). Compare Handy, OpenWhispr and Shandianshuo on provider changes, streaming support, retained vocabulary and text-only consent. Audio stays on device.

**Direct Mac benchmark.** [Google AI Edge Eloquent](comparable.md) covers local dictation, customizable activation and voice-driven text editing. Measure correction-free insertion of mixed Chinese and English, retention of names and negation, and recovery after a focus change. No head-to-head score is available. Evaluate keyboard coverage and source availability separately.


<a id="r1"></a>

### R1 · How people discover the controls

**Installed product observation.** Doubao IME 1.2.1 grouped hold and hands-free shortcuts, live and immersive display, microphone selection, global activation, punctuation, spacing and offline download under Voice Input. Handy 0.10.3 put trigger behavior, language and audio in General, exposed a Models section and kept provider and prompt configuration in Post Process.

**Decision.** Keep the three frequent choices together. Reveal tools in context and separate enduring preferences from one-time setup. Seeing a control in another product establishes precedent. Whether new users can complete the task unaided still needs testing.

[Settings walkthrough](mac-v1-spec.md#settings) · [Control-by-control comparison](mac-settings-study.md) · [Competitive landscape](comparable.md)

<a id="r2"></a>

### R2 · Why shortcuts must be recordable

**Hardware and owner observation.** On the trial Mac, the external keyboard’s Fn did not provide a usable trigger. Right Command was already occupied. Left Shift worked for this owner. Version 0.5.4 offers only three presets.

**Decision.** Let people record, test, replace and clear their own bindings. A test should show press and release without opening the microphone. An unavailable key needs an alternative, not a firmware change.

[Binding specification](mac-v1-spec.md#shortcuts)

<a id="r3"></a>

### R3 · What do we give up for earlier text?

**Local benchmark.** Twenty natural mixed-language utterances from two speakers contained 39 English words. Warm medians were measured before host insertion. Error rates count Chinese characters and English words.

| Recognizer | First recognized text | End of audio to final | Mixed error rate | English words retained |
|---|---|---|---|---|
| Qwen 0.6B | At completion | 179 ms | 7.6% | 33/39 |
| Nemotron 3.5 | 1.11 s | 79 ms | 23.9% | 14/39 |
| Voxtral Mini 4B | 2.11 s | 1,192 ms | 19.3% | 30/39 |

**Decision.** Prefer the more faithful final result for the initial mixed-language audience. Preserve live recognition as a choice. An offline alignment found that substituting Qwen finals for Nemotron previews would change confirmed prefixes in 15/20 cases. The two recognizers ran independently in that comparison.

*Internal audio samples and per-utterance CSVs archived locally.*

<a id="r4"></a>

### R4 · Can English cleanup preserve meaning?

**Controlled experiment.** On 38 synthetic English error cases, the same Handy transcript and local correction model produced 21 acceptable results with the built-in prompt and 36 with the focused prompt. The focused prompt kept 23 of 24 controls usable. This is a small, purpose-built set. The result is not a general accuracy estimate.

In a separate OpenWhispr comparison, one model corrected the English while translating a Chinese phrase that should have stayed in Chinese. The comparison used normalized matching, a different scoring method. A separate Harper check returned no alert on 10 of 16 designated correction examples.

**Can one set of weights cover both tasks?** On the 29 Parakeet transcripts that still needed a correction, Dictation Polish 1.7B repaired 21 with its native prompt and 23 with the English template. Qwen3 4B repaired 27. With that English template, 1.7B's list score dropped from 8/10 to 5/10. Treat light cleanup and dedicated proofreading as distinct operations. Offer one optional local text model first. Test a separate quality option for proofing without requiring a third local download. [Optional provider policy](mac-v1-spec.md#local-first)

**Takeaway.** Test a reversible correction preset against raw text and score over-editing separately. Do not use a clean grammar-check result to decide that a sentence needs no correction.

*Local grammar and Harper experiment logs archived locally.*

<a id="r5"></a>

### R5 · When should formatting happen automatically?

**Counterexample test.** Broad suffix rules matched four of six constructed negative examples. These cases demonstrate ambiguity. They cannot estimate the frequency of accidental translation in everyday use.

**Product observation.** [Doubao’s Mac product page](https://shurufa.doubao.com/pc) describes automatic organization of spoken ideas. The installed Mac app also offered automatic cleanup after speech. The examples below are our proposed behavior. The exact formatting rules of Doubao were not verified.

**Decision.** With Smart Organization enabled, decide from the utterance whether to preserve prose, split paragraphs or present a list. “Confirm the budget, contact Lisa and update the API docs” can be a task list. “I met Lisa, Tom and Alex” stays a sentence. Neither example requires a formatting command.

**Local model experiment.** On the test Mac, Dictation Polish 1.7B handled 8/8 explicit corrections and 8/10 list examples. AgenticASR-Refiner formatted 9/10 lists at lower latency but sometimes invented a time of day. Neither consistently preserved mixed-language speech. *Six local model configurations evaluated on Mac.*

**Translation experiment.** Test “翻译一下” as the only explicit command candidate. Translation changes the language. Never infer it from mixed speech. Keep automatic cleanup reversible and preserve the original. [Design and examples](mac-v1-spec.md#smart-organization).

*Trailing command test cases archived locally.*

<a id="r6"></a>

### R6 · Can one implementation serve different editors?

**Host tests.** TextEdit, Chrome textarea, Chrome contenteditable and an independent native fixture each passed 20 fixed-text insertions. An initial Chrome write had advertised support but produced no change. In Feishu, empty editors exposed disappearing prompt text and invisible padding. After the fix, 10 first insertions and 10 appends passed in the official assistant chat. Tests used the delivery harness and independent UI checks. No message was sent.

**Decision.** Choose a route from the capabilities of the focused control. Keep one write permit per utterance. Real microphone input, changes between two empty conversations and Feishu documents still need separate evidence. The existence of an input-method framework in Doubao does not establish its private voice insertion algorithm.

*Cross-editor and Feishu harness logs archived locally.*

<a id="r7"></a>

### R7 · Which interruptions must disappear?

**Owner decision and engineering observation.** In 0.5.4, a failed result can prevent the next recording until the user copies or clears it. Separately, development builds needed renewed Accessibility access after signing changes. The latter is an install risk on the test Mac. It does not establish how often a signed distribution build will fail.

**Decision.** Replace the latest failed slot only when another failed final exists. Never clear another app’s input field. Recheck permissions in the running app after upgrade. Neither requirement is certified by the prototype.

[Recovery contract](mac-v1-spec.md#s4)

<a id="r8"></a>

### R8 · What should a glance communicate?

**Design study.** The motion trials compared how the meter followed speech and settled after pauses. Early research favored one particular animation. Later feedback makes the durable requirement clearer. Users need to know whether they are being heard and whether transcription is still underway.

**Decision.** Keep the compact dark form, one visible transcript and a slow exit. Evaluate real microphones and quiet speech separately from replayed audio. No extra success badge.

*Motion recordings and frame measurements archived locally.*

<a id="r9"></a>

### R9 · Why start on Mac?

**Source review and model trial.** Handy already provides reusable capture, voice activity detection and worker isolation. OpenWhispr offers a reference for mobile and text editing. The MSIME family illustrates keyboard integration. The reviewed projects did not establish a single, proven base for all three platforms. A Whisper Base test in an iOS simulator retained 15/39 English words in automatic mode on the same small speech set. That result concerns one configuration and says little about real-device battery or keyboard usability.

**Takeaway.** Start on macOS first. Before choosing an iOS or Android base, demonstrate typing, dictating and editing in the same field on each real device. Measure app switches, first-word loss and recovery after interruptions. Keep a unified input method as the long-term direction.

[Competitive comparable](comparable.md)

## 5. Open questions for spec scoping

1. **What earns daily use?** Compare matched messages, notes and AI requests against typing and Handy. Include correction time and retries. Accuracy and insertion safety remain separate requirements.
2. **Which optional features deserve to ship first?** Check whether users prefer seeing words early enough to tolerate revisions. Disable an unreliable preview independently of basic dictation.
3. **When should writing assistance enter scope?** Collect examples where correct recognition still leaves meaningful editing work. Use those examples to choose the first reversible transformation.

[macOS Milestone 1 spec](mac-v1-spec.md#s8) · [Acceptance register](mac-acceptance-register.csv)
