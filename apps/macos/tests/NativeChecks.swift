import AppKit
import Carbon

@main struct NativeChecks {
  static var lastState: Int32 = 0

  static func checkHoldShortcuts() {
    var down = true
    var changes = 0
    var events = [String]()
    let hold = HoldShortcut(
      binding: .fnKey(),
      delay: 0.03, activity: { UInt32(changes) },
      isDown: { down },
      start: {
        events.append("start")
        return true
      },
      stop: { events.append("stop") })
    func key(_ flags: NSEvent.ModifierFlags, _ code: UInt16 = 63) {
      hold.flagsChanged(keyCode: code, flags: flags)
    }
    func wait(_ seconds: Double = 0.06) {
      RunLoop.main.run(until: Date().addingTimeInterval(seconds))
    }

    // Quick Globe tap must pass through
    key(.function)
    key([])
    wait()
    precondition(events.isEmpty, "Globe tap must pass through")

    // Chords and activity during arming must cancel
    key(.function)
    changes += 1
    wait()
    key([])
    precondition(events.isEmpty, "activity during arming cancels hold")

    // Valid hold + release
    key(.function)
    wait()
    precondition(events == ["start"])
    key([])
    precondition(events == ["start", "stop"])

    // Missing key-up recovery
    key(.function)
    wait()
    down = false
    wait(0.22)
    key([])
    precondition(events == ["start", "stop", "start", "stop"], "missing key-up recovery")

    // Side-specific Left/Right Shift isolation
    let left = NSEvent.ModifierFlags(rawValue: NSEvent.ModifierFlags.shift.rawValue | UInt(NX_DEVICELSHIFTKEYMASK))
    let right = NSEvent.ModifierFlags(rawValue: NSEvent.ModifierFlags.shift.rawValue | UInt(NX_DEVICERSHIFTKEYMASK))
    precondition(ShortcutBinding.leftShift().soloPressed(in: left))
    precondition(!ShortcutBinding.leftShift().soloPressed(in: right))
    precondition(ShortcutBinding.rightShift().soloPressed(in: right))
    precondition(!ShortcutBinding.rightShift().soloPressed(in: left))

    print("PASS: HoldShortcut (Fn, Left/Right Shift, tap pass-through, chord cancel, missing key-up)")
  }

  static func checkHandsFreeAndValidation() {
    let chord = ShortcutBinding(
      kind: .chord, key_code: UInt16(kVK_ANSI_D), modifier_mask: ShortcutBinding.modOption,
      side: nil, label: "⌥ D")
    var toggles = 0
    let hf = HandsFreeShortcut(binding: chord) { toggles += 1 }
    hf.keyDown(keyCode: UInt16(kVK_ANSI_D), flags: .option, isRepeat: false)
    hf.keyDown(keyCode: UInt16(kVK_ANSI_D), flags: .option, isRepeat: true)  // repeat ignored
    hf.keyDown(keyCode: UInt16(kVK_ANSI_D), flags: .option, isRepeat: false)
    precondition(toggles == 2, "Hands-free toggles on distinct presses and ignores repeat")

    // Validation checks (M97)
    precondition(chord.validate(other: .leftShift(), isZh: false) == nil)
    precondition(chord.validate(other: chord, isZh: false) != nil)
    let badEsc = ShortcutBinding(
      kind: .chord, key_code: UInt16(kVK_Escape), modifier_mask: ShortcutBinding.modCommand,
      side: nil, label: "⌘ Esc")
    let badCmdQ = ShortcutBinding(
      kind: .chord, key_code: UInt16(kVK_ANSI_Q), modifier_mask: ShortcutBinding.modCommand,
      side: nil, label: "⌘ Q")
    precondition(badEsc.validate(other: nil, isZh: false) != nil)
    precondition(badCmdQ.validate(other: nil, isZh: false) != nil)

    print("PASS: HandsFreeShortcut toggle, key-repeat ignore, and validation rules")
  }

  static func checkCompositionAndDelivery() {
    let pad = Practice()
    let input = pad.field
    pad.present(visible: false, zh: true)
    let message = "🌙 今天开会\n"
    let tail = "\n保留这里的文字。"
    let old = message + tail
    let drafts = [
      "还", "还没", "还没有确认", "还没确认 👩🏽‍💻", "还没确认 Lisa 的 API。", "Don't replace me.", "还没确认 API。",
      "还没确认 API。请等等。",
    ]
    func reset(_ index: Int) {
      input.string = old
      input.setSelectedRange(NSRange(location: index, length: 0))
      pad.window.makeFirstResponder(input)
    }
    let middle = message.utf16.count
    for index in [0, middle, old.utf16.count] {
      for n in 1...drafts.count {
        reset(index)
        let c = Composition(input)!
        for d in drafts.prefix(n) {
          precondition(c.preview(d) == .applied)
          precondition(input.hasMarkedText() && input.markedRange().length == d.utf16.count)
        }
        precondition(c.finish(nil) == .applied)
        precondition(c.preview("late") == .interrupted)
        precondition(c.finish("late") == .interrupted)
        precondition(
          !input.hasMarkedText() && input.string == old && input.selectedRange().location == index)
      }
    }

    reset(middle)
    let done = Composition(input)!
    for d in drafts { precondition(done.preview(d) == .applied) }
    precondition(done.finish("请明天确认 API。") == .applied)
    precondition(input.string == message + "请明天确认 API。" + tail && !input.hasMarkedText())
    precondition(done.finish("repeat") == .interrupted)
    pad.window.close()

    func drain() {
      var finished = false
      DispatchQueue.main.async { finished = true }
      let deadline = Date().addingTimeInterval(2)
      while !finished && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      precondition(finished)
    }

    let captureState: DeliveryCallback = { _, state in NativeChecks.lastState = state }
    // Ensure global practicePad() exists first
    chimeinDeliveryStart(299, true, 0, true, captureState)
    chimeinDeliveryEvent(299, 2, "", 0)
    drain()

    let board = NSPasteboard.general.changeCount
    lastState = 0
    chimeinDeliveryStart(300, false, 0, false, captureState)
    chimeinDeliveryEvent(300, 1, "仅本地", 5000)
    drain()
    precondition(lastState == DeliveryState.localResult.rawValue)

    let practice = NSApp.windows.compactMap { $0.isVisible ? ($0.firstResponder as? PracticeField) : nil }.first!
    let original = practice.string
    let location = practice.selectedRange().location
    chimeinDeliveryStart(301, false, 0, true, captureState)
    chimeinDeliveryEvent(301, 1, "拒绝", 5000)
    chimeinDeliveryEvent(301, 2, "", 0)
    drain()
    precondition(lastState == DeliveryState.cancelled.rawValue && practice.string == original)

    chimeinDeliveryStart(302, false, 0, true, captureState)
    chimeinDeliveryEvent(302, 1, "逾期", 0)
    drain()
    precondition(lastState == DeliveryState.draft.rawValue && practice.string == original)

    chimeinDeliveryStart(304, false, 0, true, captureState)
    chimeinDeliveryEvent(304, 1, "", 5000)
    drain()
    precondition(lastState == DeliveryState.draft.rawValue && practice.string == original)

    chimeinDeliveryStart(303, false, 0, true, captureState)
    chimeinDeliveryEvent(302, 2, "", 0)
    chimeinDeliveryEvent(302, 1, "迟到", 5000)
    chimeinDeliveryEvent(303, 1, "三点", 5000)
    chimeinDeliveryEvent(303, 1, "重复", 5000)
    drain()
    let expected = (original as NSString).replacingCharacters(
      in: NSRange(location: location, length: 0), with: "三点")
    precondition(practice.string == expected && lastState == DeliveryState.entered.rawValue)
    precondition(NSPasteboard.general.changeCount == board, "Clipboard untouched")

    print("PASS: 24/24 composition cancel, single commit, queued cancel, expiry, stale ticket, clipboard")
  }

  static func checkRoutes() {
    func route(
      _ role: String = kAXTextAreaRole, inline: Bool = false, writable: Bool = true,
      readable: Bool = true, selection: Int? = 0, selectedText: Int? = nil,
      marked: Bool = false, web: Bool = false, focused: Bool? = true,
      editable: Bool? = nil, valueWritable: Bool = false
    ) -> WriteRoute {
      WriteRoute.choose(
        role: role, inline: inline, writable: writable, readable: readable,
        selectionLength: selection, marked: marked, web: web, selectedTextLength: selectedText,
        focused: focused, editable: editable, valueWritable: valueWritable)
    }

    precondition(route() == .accessibility)
    precondition(route(kAXTextFieldRole, web: true) == .webText)
    precondition(route(inline: true, writable: false, readable: false, selection: nil) == .inputSource)
    precondition(route(inline: true, marked: true) == .draft)
    precondition(route(inline: true, selection: 3) == .draft)
    precondition(route(readable: false) == .unicode, "Missing count or context")
    precondition(route(writable: false, valueWritable: true) == .unicode, "Text input with no range setter")
    precondition(route(writable: false, web: true, editable: true) == .unicode)
    precondition(route(selection: nil, selectedText: 0) == .unicode)
    precondition(
      route(kAXGroupRole, writable: false, readable: false, selection: nil,
        selectedText: 0, editable: true) == .unicode, "Custom editable surface")
    precondition(route(kAXGroupRole, writable: false, valueWritable: true) == .draft)
    precondition(route(kAXButtonRole, writable: false) == .draft)
    precondition(route(writable: false) == .draft)
    precondition(route(readable: false, focused: nil) == .draft)
    precondition(route(focused: false) == .draft)
    precondition(route(editable: false) == .draft)
    precondition(route(selection: nil) == .draft)
    precondition(route(selection: nil, selectedText: 2) == .draft)
    precondition(route(selection: 1) == .draft)
    precondition(route(marked: true) == .draft)

    // Only an exact UTF-16 readback can promote an event to a verified insertion.
    let text = "确认 API 🌙 👩🏽‍💻"
    let before = InsertionSnapshot(count: 0, selection: NSRange(location: 0, length: 0)) { _ in "" }!
    let after = NSRange(location: text.utf16.count, length: 0)
    precondition(before.confirms(text, count: after.location, selection: after) { _ in text })
    precondition(!before.confirms(text, count: after.location, selection: after) { _ in nil })
    precondition(!before.confirms(text, count: after.location, selection: after) { _ in "other" })
    let permit = WritePermit()
    permit.begin(123)
    precondition(permit.claim(123, before: .now() + 1))
    precondition(!permit.claim(123, before: .now() + 1))
    print("PASS: AX, web, IMK, focused Unicode fallback, unsafe targets, readback and single permit")
  }

  static func checkVirtualPromptAndWebText() {
    let prompt = "This is a long temporary prompt\n"
    let marks = "\u{200b}\n\u{200b}\n\u{200b}"
    let text = "今天确认 API 👩🏽‍💻"
    func accepts(
      _ prefix: String, _ suffix: String, _ result: String, web: Bool = true, delta: Int = 0
    ) -> Bool {
      let old = (prefix + suffix) as NSString
      let pos = NSRange(location: prefix.utf16.count, length: 0)
      let snap = InsertionSnapshot(
        count: old.length, selection: pos, read: { old.substring(with: $0) })!
      return snap.confirms(
        text, count: result.utf16.count,
        selection: NSRange(location: text.utf16.count + delta, length: 0), web: web,
        read: { range in
          guard NSMaxRange(range) <= result.utf16.count else { return nil }
          return (result as NSString).substring(with: range)
        })
    }
    precondition(accepts(prompt, marks, text + marks))
    precondition(!accepts(prompt, marks, text + marks, web: false))
    precondition(!accepts(prompt, marks, text + marks, delta: 1))
    precondition(!accepts(prompt, marks, text + text + marks))

    // Empty web composer placeholder cleared on insert (e.g. Orca "Ask anything, @ or /")
    let orcaPlaceholder = "Ask anything, @ or /"
    precondition(accepts("", orcaPlaceholder, text))
    precondition(accepts("", orcaPlaceholder, text + "\n"))
    precondition(!accepts("", orcaPlaceholder, text, web: false))
    precondition(!accepts("", orcaPlaceholder, orcaPlaceholder))
    precondition(!accepts("", orcaPlaceholder, text + "extra"))

    // Missing AX focus or non-secure app state must not falsely report Secure Input Active
    if !IsSecureEventInputEnabled() {
      precondition(!Destination.blocked())
    }

    for bad in [
      "", "hello\r", "提交\n", "a\r\nb", "Tab\t", "\u{0}", "\u{1b}", "\u{7f}", "\u{85}",
      "\u{2028}", "\u{2029}", "\u{f700}", String(repeating: "x", count: 8193),
    ] {
      precondition(WebText(bad) == nil)
    }
    let mixed = "明天 12:30 确认 👩🏽‍💻 Lisa 的 API。"
    let packet = WebText(mixed)!
    var units = [UInt16](repeating: 0, count: mixed.utf16.count)
    var n = 0
    packet.down.keyboardGetUnicodeString(
      maxStringLength: units.count, actualStringLength: &n, unicodeString: &units)
    precondition(n == units.count && units == Array(mixed.utf16) && packet.down.flags.isEmpty)

    let scratch = NSPasteboard.withUniqueName()
    defer { scratch.releaseGlobally() }
    precondition(writeTranscript("ChimeIn temp sample", to: scratch))
    precondition(scratch.string(forType: .string) == "ChimeIn temp sample")
    precondition(!writeTranscript("", to: scratch))

    // Isolated Keychain round-trip & cleanup check
    let testAcct = "chimein-unit-test-\(UUID().uuidString)"
    defer { _ = keychainDelete(account: testAcct) }
    precondition(keychainSet(account: testAcct, secret: "sk-test-isolated-key"))
    precondition(keychainGet(account: testAcct) == "sk-test-isolated-key")
    precondition(keychainDelete(account: testAcct))
    precondition(keychainGet(account: testAcct) == nil)

    print("PASS: Virtual prompt readback, WebText Unicode, isolated NSPasteboard, and Keychain")
  }

  static func main() {
    _ = NSApplication.shared
    checkHoldShortcuts()
    checkHandsFreeAndValidation()
    checkCompositionAndDelivery()
    checkRoutes()
    checkVirtualPromptAndWebText()
    print("ALL SWIFT NATIVE CHECKS PASSED")
  }
}
