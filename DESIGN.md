# ChimeIn — Design System (`DESIGN.md`)

**Visual Direction:** Google Material 3 Expressive — Blue-White Tonal Clarity (Light & Dark)  
**Platforms:** Adaptive across **macOS** (Rust + NSH + AppKit via objc2), **iOS** (Rust + NSH/UIKit), and **Android** (Rust + NSH + IME)
**Seed Reference:** `seed:4869b79ac7ffe4d3` (Google M3 Adaptive)

---

## 1. Design Thesis

**Invisible when idle, calm and unmistakable when active, consistent across every screen you type on.**

ChimeIn adopts **Material 3 Expressive**'s blue-white tonal clarity across desktop and mobile: cool glacier-blue surface elevation steps, crisp white working sheets, a first-class 5-step cobalt-slate Dark Mode, spring-physics capsule morphing, and explicit visual honesty about what runs on-device versus opt-in cloud BYOK.

- **One brand language, native OS ergonomics:** macOS (NSH Canvas + AppKit), iOS (NSH + UIKit), and Android (NSH with M3 styling) share identical semantic color roles, capsule states, waveform grammar, and brand marks while honoring each platform's native navigation, gestures, and controls.
- **No decorative clutter:** Zero retro hardware knobs, zero fake glassmorphism over unreadable backgrounds, zero blocking modals on failed insertion, and zero unverified live-text promises.

---

## 2. Brand Mark & Logo Assets

The **G-M3 B compact icon (03)** and the **B2 wordmark** share an open blue C and three rounded sound bars. The left bar is shortest, the teal middle bar is tallest, and the right bar is in between. Use the masters in [`assets/brand/`](assets/brand/) across platforms.

| Asset | File | Use Case |
|---|---|---|
| **App Icon (Light)** | [`chimein-mark-light.svg`](assets/brand/chimein-mark-light.svg) · [`chimein-icon-512.png`](assets/brand/chimein-icon-512.png) · [`chimein-icon-1024.png`](assets/brand/chimein-icon-1024.png) | macOS/iOS/Android app icon, light surfaces, documentation |
| **App Icon (Dark)** | [`chimein-mark-dark.svg`](assets/brand/chimein-mark-dark.svg) · [`chimein-icon-dark-512.png`](assets/brand/chimein-icon-dark-512.png) · [`chimein-icon-dark-1024.png`](assets/brand/chimein-icon-dark-1024.png) | Dark-mode surfaces, dark launcher themes |
| **Menu Bar / Template Icon** | [`chimein-mark-mono.svg`](assets/brand/chimein-mark-mono.svg) | macOS menu bar template icon (`currentColor`), monochrome badges |
| **B2 Wordmark** | [`chimein-wordmark-light.svg`](assets/brand/chimein-wordmark-light.svg) · [`chimein-wordmark-dark.svg`](assets/brand/chimein-wordmark-dark.svg) | README heading, with the open C as the first letter |
| **Horizontal Lockups** | [`chimein-lockup-light.svg`](assets/brand/chimein-lockup-light.svg) · [`chimein-lockup-dark.svg`](assets/brand/chimein-lockup-dark.svg) | Compact icon beside the B2 wordmark |

### Mark Anatomy & Rules

- **Full color.** Keep the 64 × 64 viewBox, 17.3-unit corner radius, 5.7-unit C stroke and 5.3-unit bars at heights 12, 22.8 and 16.6. Center all three at y = 32. The icon has no dot. Use the matching 512 px PNG in Settings.
- **Lettering.** The colored strokes in h, i and m measure 18.42, 33.42 and 25.32 units including round caps. These proportions preserve the letter shapes. The dot above i matches the text color and is separate from the sound bar.
- **Menu bar.** Keep the transparent `6 6 52 52` viewBox and `currentColor` in the master. Render a black alpha mask at 36 × 36 px for AppKit to tint at 18 pt. Check that the C and all three bars stay distinct at 16 pt.
- **Clear space.** Leave at least 25% of the icon width around standalone marks. Use at least 24 pt for full-color in-app marks.

To refresh the PNGs from the masters on macOS, run from the repository root

```bash
for size in 512 1024; do
  sips -s format png -z "$size" "$size" assets/brand/chimein-mark-light.svg --out "assets/brand/chimein-icon-$size.png"
  sips -s format png -z "$size" "$size" assets/brand/chimein-mark-dark.svg --out "assets/brand/chimein-icon-dark-$size.png"
done
./apps/macos/generate-icons.sh
```

---

## 3. Semantic Color Tokens (Light & Dark)

Never hardcode raw hex values inside UI views; bind every surface, border, text label, and waveform bar to semantic Material 3 roles. All foreground/background pairings meet **WCAG AA ≥ 4.5:1** for body copy and **≥ 3:1** for large text and controls.

### Surface & Elevation Hierarchy

| Role | Light Mode | Dark Mode | Purpose |
|---|---|---|---|
| `surface.canvas` | `#eef3fa` | `#0b0f18` | Outer app backdrop / window canvas (never harsh `#000000`) |
| `surface.rail` | `#f4f7fc` | `#111724` | Sidebar navigation rail and top chrome |
| `surface.card` | `#ffffff` | `#151d2b` | Primary working sheets, settings groups, note previews |
| `surface.cardElevated` | `#f8fafd` | `#1b2436` | Secondary inset tiles, model cards, practice editor box |
| `surface.containerHigh` | `#edf4ff` | `#152c4d` | Selected model slot, active tonal card |
| `border.subtle` | `#e1e8f2` | `#202b40` | Hairline 1px section dividers |
| `border.card` | `#d5e0f0` | `#273650` | Crisp 1px micro-borders around sheets and tiles |
| `border.focus` | `#0b57d0` | `#8ab4f8` | Active focus ring (`2px`, `2px` offset) |

### Brand, Text & Semantic States

| Role | Light Mode | Dark Mode | Purpose |
|---|---|---|---|
| `text.primary` | `#182436` | `#f1f5fb` | Headings, primary labels, dictated body text |
| `text.secondary` | `#4b5b73` | `#9fb0c9` | Helper copy, model subtitles, timestamps |
| `accent.primary` | `#0b57d0` | `#8ab4f8` | Primary buttons, active switches, highlighted English terms |
| `accent.onPrimary` | `#ffffff` | `#0b254a` | Text/icons placed directly on `accent.primary` |
| `accent.tonalContainer` | `#d3e3fd` | `#12386b` | Active nav pill, selected keyboard spacebar, live caption pill |
| `accent.onTonalContainer` | `#0842a0` | `#c2e0ff` | Text/icons inside `accent.tonalContainer` |
| `status.local` (Acoustic Teal) | `#0d9488` | `#2dd4bf` | On-device audio badge, verified insertion, waveform harmonic peak |
| `status.localBg` | `#e8f5ef` | `rgba(45,212,191,0.12)` | On-device trust badge background |
| `status.recovery` (Amber) | `#b45309` | `#fbbf24` | Non-blocking 5-minute failed-draft recovery indicator |
| `status.recoveryBg` | `#fefce8` | `rgba(251,191,36,0.12)` | Recovery notice surface |
| `status.error` | `#b91c1c` | `#f87171` | Permission denied, corrupted download, BYOK auth failure |

---

## 4. Typography & Bilingual Rhythm

ChimeIn displays mixed Chinese and English continuously; font pairing prioritizes clean baseline alignment between CJK glyphs, Latin technical terms, and tabular latency/size figures.

### macOS settings

Use the system sans family with PingFang SC for Chinese. Keep four sizes across all pages and widths:

| Role | Points | Weight |
|---|---:|---|
| Page title | 20 | Bold |
| Row label, body, transcript | 14 | Regular; semibold for model names and the app name |
| Control, current value, shortcut | 13 | Regular; semibold for the primary action and selected options |
| Group title, navigation, explanation, footer | 12 | Semibold for titles and navigation; regular for explanations and footer |

Use system monospace on keycaps. Let bilingual text wrap without changing its size. Keep the selected value and the control’s accessible name distinct.

### Other surfaces

- **Display / Headings:** `Plus Jakarta Sans` (fallback: SF Pro Display / Roboto) + `PingFang SC` / `Noto Sans SC`. Weight `700`, tracking `-0.025em`.
- **UI Body & Dictated Text:** Platform system sans (`SF Pro` on macOS/iOS, `Roboto` on Android, `Inter` on web) + `PingFang SC` / `Noto Sans SC`. Body `14–15px` desktop (`17pt` iOS Dynamic Type, `16sp` Android), line-height `1.55–1.65`.
- **Metrics, Shortcuts & Model IDs:** `JetBrains Mono` / system monospace with `font-variant-numeric: tabular-nums` (`11.5–12.5px`) strictly for real measurements (`179 ms`, `0.6B`), key bindings (`Left ⇧ Shift`), and status codes—never as decorative styling.

---

## 5. Shape, Elevation & Motion

- **macOS settings:** Use a single canvas and one flat card surface per group. Give panels and selected rail destinations a 12 pt radius. Separate rows with inset 1 pt rules; keep 14 pt horizontal insets, 44 pt minimum row height, 6 pt between heading and panel and 16 pt between groups. No nested sheets, shadows or tinted model panels.
- **Controls:** Buttons, keycaps and menu triggers have a 7 pt radius and 28 pt height (minimum for menus). Use 11 pt horizontal padding for solid and secondary actions and keycaps, 4 pt for text actions and 8 pt for menus. Only switch tracks and thumbs are fully rounded. Show visible keyboard focus without changing layout.
- **Other surfaces:** Keep the stadium shape for the floating voice capsule and segmented navigation. Use 20–24 pt sheet corners, 14–16 pt inset tiles, 1 pt borders and subtle offset shadows. Never use zero-offset colored glows.

### Spring Morphing & Motion Contract
- **One signature motion:** The floating voice capsule morphs smoothly between states using critically damped spring physics (Material 3 Expressive spatial spring: stiffness ~`380`, damping ~`30`, settling within `220–280 ms`).
- **Waveform cadence:** Real microphone RMS energy drives 5–7 rounded bars (`2.5px` wide, `1.25px` radius, `2.5–3px` gap) with the center harmonic peak accented in `status.local` (`#0d9488` / `#2dd4bf`). Bars settle cleanly to a quiet baseline during speech pauses.
- **Reduce Motion:** When OS Reduce Motion / Remove Animations is enabled, replace morphing and wave motion with crisp `120 ms` crossfades and a static acoustic meter indicator.

---

## 6. Core Surface Specifications

### 6.1 Floating Voice Capsule (The 200×/Day Surface)

Never steals keyboard focus (`NSWindow` non-activating panel on macOS). Displays live captions in **at most one place** (inline caret OR floating capsule, never both).

| State | Visual Form | Behavior & Contrast |
|---|---|---|
| **Idle** | Hidden (`0px`) | Completely invisible; menu bar shows monochrome `chimein-mark-mono.svg`. |
| **Listening (Wave Only)** | Compact pill (`~96 × 34 pt`) | Light editors: crisp white pill (`#ffffff`, `1px #bfd6fa`, cobalt/teal bars) OR optional high-contrast dark navy pill. Dark IDEs: cobalt-slate pill (`#182234`, `1px #3c5d91`, luminous sky/teal bars). |
| **Live Caption** | Pill expands horizontally (`112–288 pt`, single/two-line scroll) | Only active when `capabilities().supports_live_preview() == true` (`Nemotron 3.5` native streaming, or `Qwen3-ASR 0.6B` incremental streaming) and Live Preview is on. A clean `Qwen3-ASR 0.6B` profile starts with Live Preview on, and the switch can turn it off. Nemotron Live Preview stays off until enabled. Never fakes interim words for batch-only models. |
| **Processing (Finishing)** | Waits `160 ms` before expanding | Fast finals (`<160 ms`) skip expansion entirely; slower finals morph smoothly to a compact progress pill (`~154 × 34 pt`). |
| **Done (Verified)** | Quiet exit (`~350 ms` fade/shrink) | No intrusive success toast or checkmark popup. Immediately accepts the next shortcut press even mid-exit. |
| **Failed / Focus Changed** | Non-blocking amber notice + menu bar slot | Preserves draft for 5 minutes without overwriting clipboard; never blocks the next hold-to-talk trigger. |

### 6.2 macOS settings

The ChimeIn mark and five labeled SVG destinations (**Voice Input**, **Smart Organization**, **Dictionary**, **Models**, and **Permissions & Privacy**; in Simplified Chinese: **语音输入**, **智能整理**, **词典**, **模型**, **权限与隐私**) stay visible beside the current page. Start each page with its title on the left and at most one primary action on the right. Place small group headings outside panels. Rows have a left label and optional explanation with the value or control aligned right. Use an SVG chevron for a row that opens another page. Keep the footer outside the scroll area, even at 480 × 420 pt. Align its only content, `v` plus the full app version in 12 pt secondary text, with the right edge of the panels above. Use the rail for Permissions & Privacy.

Use blue for the primary action, selected navigation, on switches, links and keyboard focus. Use neutral secondary ink for status, metadata and values, amber for action needed, red for errors and destructive actions, and teal only for the local-processing mark. Use `border.card` switch tracks with `text.secondary` outlines and `surface.card` thumbs when off, `accent.primary` tracks when on, and reduced opacity (with `surface.card` off tracks) when disabled. Keep the track outline and thumb distinguishable at 3:1 or better in both appearances. Show the active connection and model with a check and label. Use NSH switches, popup selectors with paired chevrons, and menus. Tab traverses enabled controls; Space or Return activates, arrows navigate choices and Escape dismisses.

- **Voice Input:** Leave the title row free of actions. Keep failed drafts above **Shortcuts & Microphone**. Give each shortcut a keycap row and list the system default and devices under Microphone. Under **Speech Recognition**, list installed speech models only (plus a catalog link) and the Live Preview switch—no redundant jump row to Smart Organization. Under **Test & Cross-App**, give Try dictation a secondary Start button that becomes Finish while recording, reveal the microphone result and any matching original directly below it without moving keyboard focus, keep Cross-app input (`Cross-App Setup`) and Dictation Help separate, and offer Play Sample and Practice during setup or when Help is open.
- **Smart Organization:** Use two clean sections plus one footer note. Lead with a compact **Text Engine** card showing the active destination (cloud BYOK provider + URL with `Switch Model →`, legacy loopback offline status with `Switch Model →` if present in older profiles, or `Local rules only` with `Add Text Model →`). Follow with a single **Formatting & Translation** card combining each feature toggle (**Smart Organization**, **English Proofreading** keeping Chinese verbatim, and **Translate on request** with indented **Target language**) directly with its indented runtime/consent sub-row: cloud BYOK shows an inline default-off `Allow sending text to cloud` switch with live status; unconfigured profiles show `Local rules only` (Smart Organization using ChimeIn's native local rules) or `Requires a cloud text model` with inline `Configure` (Proofreading / Translation). End with one unboxed footnote stating that audio stays on this Mac and cloud consent defaults off per feature and resets on destination change.
- **Dictionary:** Separate built-in and personal terms. Preview imports before committing new entries; show aliases and removal on each saved row.
- **Models:** Unify **Speech Models** and **Text Models · Cloud BYOK** in two cohesive areas. Split the five curated speech models into flat card groups: **Speech Models · On this Mac** (installed copies) and, while any models remain missing or corrupted, **Speech Models · Available to download**. Separate models inside each panel with inset 1 pt dividers. Start each speech row with the model name at row-label size and compact pill badges (language scope, role tag, a waveform `Live Preview` tonal badge on native streaming models such as `Nemotron 3.5`, and a non-waveform `Live Preview` badge on `Qwen3-ASR 0.6B`; batch-only models show neither badge), followed by a full-width aligned comparison chart row showing proportional **Quality** and **Speed** progress bars (`accent.primary` fill on `border.card` track with compact accuracy and latency readouts) plus a storage icon and decimal size. Keep license attribution quiet beside the header badges on downloadable rows and paired with installation origin in a compact footer with low-chrome file links (`Redownload`, managed-only `Uninstall` with inline confirmation) on installed rows, while keeping activation (`Active` check or `Use Model`) and `Download` / `Cancel` / `Retry Download` in consistent right-hand positions. Follow with **Text Models · Cloud BYOK** (`Add Connection` beside the heading, an inline NSH cloud BYOK editor with **OpenRouter** first-class preset and one-click recommended low-latency model chips alongside OpenAI, DeepSeek, Gemini, and Custom OpenAI-Compatible presets plus OpenAI-Compatible / Anthropic protocol selection, and one row per saved connection with active checkmark and `Manage…` menu for selection, editing, testing and deletion). Keys live in Keychain; saving a key sends nothing, while testing sends only a fixed connectivity-check sample and grants no consent.
- **Permissions & Privacy:** Focus on transparency and control. Place **System permissions** first with `Recheck Permissions` beside the heading and visually equivalent system settings links for Microphone and Accessibility. Follow with the **Local-first boundary** summary (`Audio stays on this Mac`, local dictionary, per-feature destination-bound cloud consent) and **Cloud text authorization overview** showing read-only status, a link to Smart Organization, and one-click `Revoke All Cloud Authorizations`.

---

## 7. Cross-Platform Adaptation

| Platform | Native Toolkit | Structural Guarantees |
|---|---|---|
| **macOS** | Rust + **NSH** (Canvas HUD & native windows) + AppKit via objc2 | Non-activating floating HUD, menu-bar status item, macOS 14+ compatibility without macOS 26-only private glass dependencies, full keyboard navigation. |
| **iOS** | **Rust + NSH** app, UIKit keyboard via objc2, WidgetKit control | Strict safe-area insets (Dynamic Island / Home Indicator), `44×44 pt` minimum touch targets, Dynamic Type (`SF Pro`), keyboard-aware editing and explicit copy. |
| **Android** | **Rust + NSH** + `InputMethodService` | Native M3 color roles & Dynamic Color fallback, `48×48 dp` minimum touch targets, edge-to-edge IME insets, predictive Back gesture, long-press spacebar voice trigger. |
