import AppKit
import ApplicationServices
import Carbon

private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
    return nil
  }
  return value
}
private func element(_ value: CFTypeRef?) -> AXUIElement? {
  guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
  return (value as! AXUIElement)
}
private func rangeOf(_ field: AXUIElement, _ name: String = kAXSelectedTextRangeAttribute)
  -> NSRange?
{
  guard let v = attribute(field, name),
    CFGetTypeID(v) == AXValueGetTypeID()
  else { return nil }
  var range = CFRange()
  guard AXValueGetValue(v as! AXValue, .cfRange, &range), range.location >= 0,
    range.location < 100_000_000, range.length >= 0
  else { return nil }
  return NSRange(location: range.location, length: range.length)
}
private func writable(_ field: AXUIElement) -> Bool {
  var can = DarwinBoolean(false)
  return AXUIElementIsAttributeSettable(field, kAXSelectedTextAttribute as CFString, &can)
    == .success && can.boolValue
}
private func sensitive(_ field: AXUIElement) -> Bool {
  guard attribute(field, kAXRoleAttribute) as? String != nil else { return true }
  let sub = attribute(field, kAXSubroleAttribute) as? String
  return sub == kAXSecureTextFieldSubrole
    || (attribute(field, "AXProtectedContent") as? Bool) == true
}
private func same(_ object: CFTypeRef?, _ expected: AXUIElement) -> Bool {
  guard let object = element(object) else { return false }
  return CFEqual(object, expected)
}

// AX ranges use UTF-16 units. Keep only the immediate caret neighborhood.
struct InsertionSnapshot: Equatable {
  let count: Int
  let offset: Int
  let start: Int
  let context: String

  init?(count: Int, selection: NSRange, read: (NSRange) -> String?) {
    guard selection.length == 0, (0...100_000_000).contains(count),
      (0...count).contains(selection.location)
    else { return nil }
    let begin = max(0, selection.location - 16)
    let length = min(count, selection.location + 16) - begin
    guard let value = read(NSRange(location: begin, length: length)),
      value.utf16.count == length
    else { return nil }
    self.count = count
    offset = selection.location
    start = begin
    context = value
  }

  func confirms(
    _ text: String, count newCount: Int, selection: NSRange, web: Bool = false,
    read: (NSRange) -> String?
  ) -> Bool {
    let n = text.utf16.count
    guard !text.isEmpty else { return false }
    if web && newCount != count + n {
      // Case A: Virtual prompt with zero-width markers (e.g. Feishu / rich web composers)
      let local = offset - start
      let old = context as NSString
      if local > 0, old.character(at: local - 1) == 10, start + old.length == count,
        selection == NSRange(location: n, length: 0),
        newCount == n + count - offset
      {
        let end = old.substring(from: local)
        if end.hasPrefix("\u{200b}"), end.allSatisfy({ $0 == "\u{200b}" || $0 == "\n" }),
          let actual = read(NSRange(location: 0, length: newCount))
        {
          return actual.utf16.elementsEqual((text + end).utf16)
        }
      }
      // Case B: Empty rich-text web composer exposing placeholder text in kAXValue
      // (e.g. Orca / TipTap / ProseMirror: "Ask anything, @ or /" at offset 0 disappears on input)
      if offset == 0, start == 0, selection == NSRange(location: n, length: 0),
        newCount >= n, newCount <= n + 2,
        !(count == n && context.utf16.elementsEqual(text.utf16)),
        let actual = read(NSRange(location: 0, length: newCount))
      {
        let nsActual = actual as NSString
        let prefix = nsActual.substring(to: n)
        let suffix = nsActual.substring(from: n)
        return prefix.utf16.elementsEqual(text.utf16)
          && suffix.allSatisfy({ $0 == "\u{200b}" || $0 == "\n" })
      }
      return false
    }
    guard newCount == count + n,
      selection == NSRange(location: offset + n, length: 0),
      let actual = read(NSRange(location: start, length: context.utf16.count + n))
    else { return false }
    let expected = (context as NSString).replacingCharacters(
      in: NSRange(location: offset - start, length: 0), with: text)
    return actual.utf16.elementsEqual(expected.utf16)
  }
}

private func readRange(_ field: AXUIElement, _ range: NSRange, web: Bool) -> String? {
  if range.length == 0 { return "" }
  var r = CFRange(location: range.location, length: range.length)
  guard let request = AXValueCreate(.cfRange, &r) else { return nil }
  var result: CFTypeRef?
  if AXUIElementCopyParameterizedAttributeValue(
    field, kAXStringForRangeParameterizedAttribute as CFString, request, &result) == .success,
    let value = result as? String, value.utf16.count == range.length
  {
    return value
  }
  guard web, let count = attribute(field, kAXNumberOfCharactersAttribute) as? Int,
    count <= 128, NSMaxRange(range) <= count,
    let value = attribute(field, kAXValueAttribute) as? String,
    value.utf16.count == count
  else { return nil }
  return (value as NSString).substring(with: range)
}

enum WriteRoute {
  case inputSource, accessibility, webText, draft

  static func isEditor(_ role: String) -> Bool {
    [kAXTextAreaRole, kAXTextFieldRole, kAXComboBoxRole].contains(role)
  }

  static func choose(
    role: String, inline: Bool, writable: Bool, readable: Bool,
    selectionLength: Int?, marked: Bool, web: Bool = false
  ) -> Self {
    guard !marked, selectionLength == nil || selectionLength == 0,
      isEditor(role)
    else { return .draft }
    if inline { return .inputSource }
    guard selectionLength == 0, writable, readable else { return .draft }
    return web ? .webText : .accessibility
  }

  func isInlinePreview(live: Bool) -> Bool { live && self == .inputSource }
}

private func inputSourceID() -> String? {
  guard let source = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
    let raw = TISGetInputSourceProperty(source, kTISPropertyInputSourceID)
  else { return nil }
  return Unmanaged<CFString>.fromOpaque(raw).takeUnretainedValue() as String
}

struct WebText {
  let down: CGEvent
  let up: CGEvent

  init?(_ text: String) {
    let units = Array(text.utf16)
    guard !units.isEmpty, units.count <= 8192,
      !text.unicodeScalars.contains(where: {
        $0.properties.generalCategory == .control || CharacterSet.newlines.contains($0)
      }),
      let down = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: true),
      let up = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: false)
    else { return nil }
    for event in [down, up] {
      event.flags = []
      event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
      var n = 0
      event.keyboardGetUnicodeString(maxStringLength: 0, actualStringLength: &n, unicodeString: nil)
      guard n == units.count else { return nil }
    }
    self.down = down
    self.up = up
  }
}

struct Destination {
  let pid: pid_t
  let app: AXUIElement
  let window: AXUIElement
  let field: AXUIElement
  let caret: NSRange?
  let route: WriteRoute
  private let source: String
  private let doc: String?
  private let identifier: String?
  private let title: String?
  private let before: InsertionSnapshot?
  private let role: String
  private let web: Bool

  static func blocked(requireFocus: Bool = true) -> Bool {
    if IsSecureEventInputEnabled() { return true }
    guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication else {
      return true
    }
    let app = AXUIElementCreateApplication(front.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.18)
    if let field = element(attribute(app, kAXFocusedUIElementAttribute)) { return sensitive(field) }
    return requireFocus
  }

  init?() {
    guard AXIsProcessTrusted(), !IsSecureEventInputEnabled(),
      let front = NSWorkspace.shared.frontmostApplication, let inputID = inputSourceID()
    else { return nil }
    let a = AXUIElementCreateApplication(front.processIdentifier)
    AXUIElementSetMessagingTimeout(a, 0.22)
    guard let w = element(attribute(a, kAXFocusedWindowAttribute)),
      let f = element(attribute(a, kAXFocusedUIElementAttribute)), !sensitive(f),
      let role = attribute(f, kAXRoleAttribute) as? String,
      WriteRoute.isEditor(role), same(attribute(f, kAXWindowAttribute), w),
      (attribute(f, kAXEnabledAttribute) as? Bool) != false
    else { return nil }
    let s = rangeOf(f)
    let inline = inputID == inlineBundleID + ".voice" || inputID == inlineBundleID
    let web = Self.isWebEditor(f)
    let snapshot = s.flatMap { Self.snapshot(f, $0, web: web) }
    let route = WriteRoute.choose(
      role: role, inline: inline, writable: writable(f),
      readable: snapshot != nil, selectionLength: s?.length,
      marked: (rangeOf(f, "AXMarkedTextRange")?.length ?? 0) > 0,
      web: web)
    self.web = web
    guard route != .draft else { return nil }
    self.route = route
    self.role = role
    source = inputID
    pid = front.processIdentifier
    app = a
    window = w
    field = f
    caret = s
    doc = attribute(w, kAXDocumentAttribute) as? String
    title = attribute(w, kAXTitleAttribute) as? String
    identifier = attribute(f, kAXIdentifierAttribute) as? String
    before = snapshot
  }

  private static func isWebEditor(_ field: AXUIElement) -> Bool {
    if attribute(field, "AXDOMIdentifier") != nil { return true }
    var node = field
    for _ in 0..<32 {
      guard let parent = element(attribute(node, kAXParentAttribute)) else { break }
      let role = attribute(parent, kAXRoleAttribute) as? String
      if role == "AXWebArea" { return true }
      if role == kAXWindowRole { break }
      node = parent
    }
    return false
  }

  private static func snapshot(_ field: AXUIElement, _ selection: NSRange, web: Bool)
    -> InsertionSnapshot?
  {
    guard let n = attribute(field, kAXNumberOfCharactersAttribute) as? Int else { return nil }
    return InsertionSnapshot(count: n, selection: selection) { readRange(field, $0, web: web) }
  }

  func matches(original: Bool) -> Bool {
    guard AXIsProcessTrusted(), !IsSecureEventInputEnabled(),
      inputSourceID() == source,
      NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
      same(attribute(field, kAXWindowAttribute), window),
      attribute(field, kAXRoleAttribute) as? String == role,
      (attribute(field, kAXEnabledAttribute) as? Bool) != false,
      same(attribute(app, kAXFocusedWindowAttribute), window),
      same(attribute(app, kAXFocusedUIElementAttribute), field),
      !sensitive(field),
      (attribute(window, kAXTitleAttribute) as? String) == title,
      (attribute(window, kAXDocumentAttribute) as? String) == doc,
      (attribute(field, kAXIdentifierAttribute) as? String) == identifier
    else { return false }
    if !original { return true }
    guard rangeOf(field) == caret, (rangeOf(field, "AXMarkedTextRange")?.length ?? 0) == 0 else {
      return false
    }
    guard let caret, let before else { return route == .inputSource }
    return before == Self.snapshot(field, caret, web: web)
  }

  func insertOnce(_ text: String, unchanged: () -> Bool, claim: () -> Bool) -> EditResult {
    guard route == .accessibility || route == .webText, before != nil, !text.isEmpty,
      writable(field)
    else {
      return .unavailable
    }
    let event = route == .webText ? WebText(text) : nil
    if route == .webText && event == nil { return .unavailable }
    guard matches(original: true), unchanged() else { return .interrupted }
    guard claim() else { return .guarded }
    if let event {
      event.down.postToPid(pid)
      event.up.postToPid(pid)
      return .uncertain
    }
    guard
      AXUIElementSetAttributeValue(field, kAXSelectedTextAttribute as CFString, text as CFString)
        == .success
    else { return .uncertain }
    return readback(text)
  }

  func readback(_ text: String) -> EditResult {
    guard let before, matches(original: false), let after = rangeOf(field),
      let count = attribute(field, kAXNumberOfCharactersAttribute) as? Int,
      before.confirms(
        text, count: count, selection: after, web: web, read: { readRange(field, $0, web: web) })
    else { return .uncertain }
    return .applied
  }
}
