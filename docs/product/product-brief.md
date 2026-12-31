# ChimeIn — Product Brief

**Product Brief** · December 2026

Our goal is a local-first, AI-native input method that brings speech, typing, and intelligent editing together. We start with a macOS dictation app that works alongside the keyboard and input method people already use.

## 1. Goal

**Make voice a natural, effortless, and reliable way to input text, anywhere people type.**

People should be able to speak in their own language and style and turn their thoughts into accurate, usable text with minimal effort. Whether they are sending a message, writing a document, capturing an idea, or interacting with AI, voice should be as readily available and dependable as the keyboard.

## 2. Core Experience

### 2.1 Speak Anywhere

Wherever people can type, they should be able to speak. They can dictate directly into the app they are using, without switching windows or moving text between tools.

### 2.2 Speak Naturally

People can pause, hesitate, correct themselves, and switch languages mid-sentence. They should not have to rehearse a sentence or change how they pronounce a name or technical term to be understood.

### 2.3 Get Ready-to-Use Text

Speech becomes readable text that preserves the speaker’s meaning, tone, and terminology. A name stays a name, a number stays accurate, and a phrase like “do not publish” keeps its negation.

### 2.4 Move Seamlessly Between Voice and Typing

People can type the beginning of a sentence, dictate the rest, and make a precise edit with the keyboard, all in the same field. They can choose whichever method suits the moment.

### 2.5 Stay in Control

People control recording, editing, insertion, and sending. Before enabling a cloud feature, they see which text it sends and who receives it. If the input field changes, the original draft remains available.

## 3. Design Philosophy

### 3.1 Simplicity by Default, Powerful by Choice

The first sentence should be easy to dictate. Offer useful defaults and reveal advanced controls when they help someone accomplish a task. A person should be able to start speaking without understanding models, inference engines, or prompts.

### 3.2 Preserve User Intent

Respect the speaker’s language, tone, meaning, and personal style. When early feedback comes at the expense of accuracy, favor a faithful final sentence and make live feedback a choice. Any transformation beyond transcription should be predictable, transparent, and reversible.

### 3.3 Invisible When Idle, Delightful When Active

Stay out of the way until needed. A glance should tell people whether the microphone is listening, the app is working, or their attention is needed. Motion should follow the rhythm of speech, settle during pauses, and withdraw gracefully when the text is ready. A successful insertion needs no extra click.

### 3.4 Local First, Cloud Optional, User Controlled

Audio stays on the device. After model setup, core dictation works offline without an account or API key. Text processing runs locally by default. With Bring Your Own Key (BYOK), users choose a provider and model, supply their own API key, and opt in separately for each cloud feature. Adding a key alone sends no text. A local failure never triggers a cloud request.

### 3.5 Adapt to the User

Accommodate different languages, vocabularies, keyboards, devices, and working habits. Let people choose and change their shortcuts. With permission, learn from corrections and preferences while giving people a way to inspect, edit, or remove what the product remembers.

### 3.6 Reliability Before Intelligence

Make capture, recognition, and insertion dependable before adding more automation. If the app cannot verify where text belongs, preserve a recoverable draft. A missed insertion should never block the next utterance.

## 4. Product Direction

### 4.1 Everyday Voice Input

Make local dictation a daily habit on macOS. People can write directly in existing apps, even offline. Mixed Chinese and English speech is an early test of quality.

**Key capabilities** include system-wide dictation, multilingual recognition, optional real-time preview, offline processing, integration with existing input methods, and customizable shortcuts and input preferences.

### 4.2 Intelligent Text Processing

Users can keep Smart Organization local and opt into cloud translation or English correction. The app sends only the text and instructions needed for that task directly to the chosen provider. Our servers never relay the request. Users can check costs and retention terms, disable access at any time, and recover the original text.

**Key capabilities** include grammar and spelling correction, filler removal, spoken self-corrections, punctuation, formatting, translation, and customizable text-editing prompts.

### 4.3 Personalized Input

Make the product more useful over time by learning the words and writing conventions that matter to each person. Someone who corrects a colleague’s name should be able to teach it once and use it confidently in future messages.

**Key capabilities** include personal dictionaries, custom vocabulary, recognition of names and specialist terminology, learning from corrections, personal writing styles, and context-aware processing with permission.

### 4.4 Unified Input Experience

Bring voice and keyboard input together across desktop and mobile. On a phone, a person should be able to start typing, dictate a passage, and resume editing from the same keyboard without losing their place.

**Key capabilities** include native desktop and mobile experiences, integrated speech and typing, multilingual keyboards, consistent interactions and visual design, and optional synchronization of preferences and personal vocabulary.

### Non-Goals

We will not build a voice AI agent. People can dictate a prompt into any AI app. The input method helps them write it and leaves submission to them.

We do not answer dictated questions, carry on conversations, search for information, or perform tasks on the user’s behalf. “Remind me at three” becomes text. It never creates a reminder. Smart Organization and translation operate on the text alone.

## 5. Success Criteria

### 5.1 Natural Adoption

People reach for voice spontaneously across everyday situations. They can choose speech for a longer thought and typing for a small edit without disrupting their flow.

**Potential metrics** include daily dictation frequency, the share of input made by voice, and the range of tasks and apps in which people use it.

### 5.2 Meaningful Productivity Gains

People spend less time and effort turning an idea into text they are ready to use. Measure the whole task, including waiting, reviewing, correcting, formatting, and retrying. Compare similar tasks with typing and with each person’s current dictation tool.

**Potential metrics** include end-to-end task time, time saved per task, and the amount of manual editing required.

### 5.3 Accuracy and Trust

People trust the app to preserve meaning, insert text in the intended field, and respect their privacy choices. Local dictation must keep working offline. Turning off a cloud feature must stop future requests for that feature.

**Potential metrics** include recognition accuracy, first-pass success, correction and retry rates, and delivery errors. Any unauthorized transmission of audio or text blocks release.

### 5.4 Seamless Experience

The product feels native and responsive across apps and devices. Setup, model management, and system integration require little ongoing attention.

**Potential metrics** include first-use success, time to first visible text, time from release to editable text, and successful insertion across applications.

### 5.5 Long-Term Retention

People keep choosing the product because it makes everyday writing easier. As the product becomes more personal, its value should grow without making it harder to use.

**Potential metrics** include day 1, day 7, and day 30 retention, sustained frequency of use, and the reasons people return to typing or another input tool.

> Would users feel that something is missing if they could no longer use the product?

[Local processing and BYOK](mac-dictation-spec.md#local-first) · [Detailed Mac specification](mac-dictation-spec.md) · [Settings research](../research/mac-settings-study.md) · [Acceptance register](../verification/mac-acceptance-register.csv)
