# Mac settings study

**31 December 2026** · Doubao IME 1.2.1 · Handy 0.10.3 · Handy NSH 0.5.4

The study used the macOS accessibility tree to inspect the installed apps. It covered categories, labels, grouping and visible actions. No settings were changed, models downloaded, keys edited or account details collected. The apps returned to their original sections. Where helpful, the Handy controls were checked against the local source. Version-specific observations describe this machine and do not establish universal defaults.

## Doubao IME

The nine visible destinations are Voice Input, Keyboard Input, Predictive Input, Smart Organization, Phrases & Clipboard, Cross-device Transfer, Appearance, Mobile and Updates & Feedback. Voice appears first. The voice page combines a demonstration, ways to start, how text appears, hardware and writing preferences.

| Observed surface | Interaction | Product decision |
|---|---|---|
| Voice Input → Shortcuts | Hold and hands-free have separate triggers and short descriptions of what ends recording. | Display one editable keycap and clear action per mode. Keep the existing single-press toggle behavior. |
| Voice Input → Input Mode | The selector presented Real-time and Immersive, with selected state and Done. | Present the two listening experiences in ordinary language. Our choice can require a different model, so explain the download before changing it. |
| Voice Input → Microphone | Automatic detection displays the resolved device name. | Show the actual device, an on-demand meter and how to recover after disconnect. |
| Voice Input → Global Activation | The page describes cross-input-method access and a continuous mode. | Make hold-to-talk available with the existing keyboard. Avoid a persistent open microphone. |
| Voice Input → Punctuation and Spacing | Separate rows control punctuation and spaces near numbers and English. | Track real corrections in user-approved examples. Raw ASR output remains the baseline. No normalization switch in this build. |
| Voice Input → Offline Voice | A download-and-enable action sits beside its explanation. | Attach size and offline state to the decision that requires it. Cache hits must not require another download. |
| Smart Organization | Selected text actions and automatic cleanup after speech are separate from ordinary dictation. | Keep the future grammar and translation flow separate from capture. Require original-text recovery before automatic rewriting. |

A [published screenshot of the Mac settings](https://finance.sina.com.cn/wm/2026-05-14/doc-inhxwenf6802188.shtml) shows a side-specific modifier and a clear control beside each mode. It describes a double press for hands-free input. The screenshot does not establish when an edit is saved. ChimeIn previews the gesture in place and saves on release to avoid a second confirmation step.

The app’s system input source and text composition interfaces are visible in the local interface inspection (archived locally). That evidence does not disclose how every host is handled.

## Handy

The installed sidebar showed General, History, Models, Advanced, Post Process and About. Post Process was visible on this installation. Its visibility can depend on configuration. `Handy/src/components/Sidebar.tsx`

| Observed surface | Interaction | Product decision |
|---|---|---|
| General (`GeneralSettings.tsx`) | Shortcut, activation style and cancel key appear together. Language and model-specific options precede audio controls. | Use the shortcut recorder (`ShortcutInput.tsx`) as a reference for recording a binding, displaying it and resetting it. Keep device choice nearby. |
| Models | The UI exposes model comparison, language selection and rescanning. | Use an in-app download when needed. Let Live Preview select the additional model. Keep storage cleanup in Manage Downloads. |
| Advanced (`AdvancedSettings.tsx`) | Startup, tray, overlay, paste, clipboard, auto-submit, vocabulary, retention and experimental controls share a long surface. | Put recovery in the menu bar. Remove automatic submission and clipboard takeover from the product contract. Keep hardware and VAD tuning out of onboarding. |
| Post Process | Separate controls for shortcut, provider, API format, base URL, key, model and prompt selection. | These steps are a plausible source of setup friction. Basic model installation already works inside Handy. Test a later writing feature with one preset before exposing provider setup. |
| History and About | Both are separately reachable. History content was not inspected. | Offer temporary recovery instead of a permanent transcript collection. Keep version information in About. |

## Settings review tasks

1. With no cached model, show users where to start without naming a model. Success means they understand the download size and can reach a local practice result.
2. Ask what to do when they want text before releasing the key. Success means they can explain the extra model and accuracy trade-off before enabling it.
3. Disconnect the selected microphone. Success means they can identify where sound is coming from and how to retry.
4. Leave a failed draft, close the panel and start a new utterance. Success means the user can continue immediately and later retrieve the latest failed draft without confusing it with a previous success.

5. On a keyboard whose Fn key is unavailable, choose a different gesture, verify it without audio, change it and restart. Success means the saved gesture works and ordinary typing still behaves as expected.

[Return to the macOS Milestone 1 specification](mac-v1-spec.md)
