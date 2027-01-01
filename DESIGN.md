# ChimeIn — Design System (`DESIGN.md`)

**Visual Direction:** Google Material 3 Expressive — Blue-White Tonal Clarity (Light & Dark)  
**Platforms:** Adaptive across **macOS** (Rust + NSH + AppKit via objc2), **iOS** (Rust + NSH/UIKit), and **Android** (Jetpack Compose Material 3 + IME)
**Seed Reference:** `seed:4869b79ac7ffe4d3` (Google M3 Adaptive)

---

## 1. Design Thesis

**Invisible when idle, calm and unmistakable when active, consistent across every screen you type on.**

ChimeIn adopts **Material 3 Expressive**'s blue-white tonal clarity across desktop and mobile: cool glacier-blue surface elevation steps, crisp white working sheets, a first-class 5-step cobalt-slate Dark Mode, spring-physics capsule morphing, and explicit visual honesty about what runs on-device versus opt-in cloud BYOK.

- **One brand language, native OS ergonomics:** macOS (NSH Canvas + AppKit), iOS (NSH + UIKit), and Android (Jetpack Compose M3) share identical semantic color roles, capsule states, waveform grammar, and brand marks while honoring each platform's native navigation, gestures, and controls.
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

- **Display / Headings:** `Plus Jakarta Sans` (fallback: SF Pro Display / Roboto) + `PingFang SC` / `Noto Sans SC`. Weight `700`, tracking `-0.025em`.
- **UI Body & Dictated Text:** Platform system sans (`SF Pro` on macOS/iOS, `Roboto` on Android, `Inter` on web) + `PingFang SC` / `Noto Sans SC`. Body `14–15px` desktop (`17pt` iOS Dynamic Type, `16sp` Android), line-height `1.55–1.65`.
- **Metrics, Shortcuts & Model IDs:** `JetBrains Mono` / system monospace with `font-variant-numeric: tabular-nums` (`11.5–12.5px`) strictly for real measurements (`179 ms`, `0.6B`), key bindings (`Left ⇧ Shift`), and status codes—never as decorative styling.

---

## 5. Shape, Elevation & Motion (Material 3 Expressive)

### Deliberate Shape Contrast
- **Interactive pills & capsules:** `999px` (full stadium) — floating voice capsule, segmented nav, active sidebar items, switches, primary CTA.
- **Sheets & window panels:** `20–24px` outer containers, `14–16px` inset tiles and model cards, `6–8px` shortcut keycaps.
- **Depth:** Combine tonal surface steps + `1px` micro-borders + subtle offset shadows (`0 10px 24px -10px rgba(11, 87, 208, 0.28)` in Light; `0 12px 28px -10px rgba(0, 0, 0, 0.65)` in Dark). Never use zero-offset colored neon glows.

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
| **Live Caption (Opt-In)** | Pill expands horizontally (`112–288 pt`, single/two-line scroll) | Only active when `capabilities().native_streaming == true` and Live Preview is on. Never fakes interim words for batch models. |
| **Processing (Finishing)** | Waits `160 ms` before expanding | Fast finals (`<160 ms`) skip expansion entirely; slower finals morph smoothly to a compact progress pill (`~154 × 34 pt`). |
| **Done (Verified)** | Quiet exit (`~350 ms` fade/shrink) | No intrusive success toast or checkmark popup. Immediately accepts the next shortcut press even mid-exit. |
| **Failed / Focus Changed** | Non-blocking amber notice + menu bar slot | Preserves draft for 5 minutes without overwriting clipboard; never blocks the next hold-to-talk trigger. |

### 6.2 Settings & "Voice Orca" Architecture

- **Everyday home:** Start with dictation status, the recording action and editable shortcuts. Follow with microphone, local speech model, Live Preview and the current writing route in one vertical list. Align each label with its current value and action. Let controls wrap at narrow widths. Keep the five labeled destinations and the persistent privacy link. Show a recovery slot only when it has a result.
- **First use and help:** Keep Try Sample and Practice together during setup. After Finish Setup the only route back is Dictation Help. Keep Practice out of the status menu and navigation rail. Move the cleanup illustration beside its switch in Writing.
- **Dedicated secondary destinations:** `Models` (catalog, exact byte size, SHA-256 progress, delete), `Writing Tools`, `Personal Dictionary`, `Connections` (BYOK providers & Keychain keys—saving a key transmits nothing), and `Privacy` (always-visible on-device status + per-feature cloud consent switches).

---

## 7. Cross-Platform Adaptation

| Platform | Native Toolkit | Structural Guarantees |
|---|---|---|
| **macOS** | Rust + **NSH** (Canvas HUD & native windows) + AppKit via objc2 | Non-activating floating HUD, menu-bar status item, macOS 14+ compatibility without macOS 26-only private glass dependencies, full keyboard navigation. |
| **iOS** | **NSH + UIKit** app, UIKit keyboard, WidgetKit control | Strict safe-area insets (Dynamic Island / Home Indicator), `44×44 pt` minimum touch targets, Dynamic Type (`SF Pro`), keyboard-aware editing and explicit copy. |
| **Android** | **Jetpack Compose (Material 3)** + `InputMethodService` | Native M3 color roles & Dynamic Color fallback, `48×48 dp` minimum touch targets, edge-to-edge IME insets, predictive Back gesture, long-press spacebar voice trigger. |
