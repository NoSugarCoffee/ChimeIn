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

// Unsupported optional attributes are common. A timeout, malformed response or
// denied request must never turn into permission to use a weaker route.
private enum FieldError: Error { case unknown }

private func optionalAttribute<T>(_ field: AXUIElement, _ name: String) throws -> T? {
  var value: CFTypeRef?
  switch AXUIElementCopyAttributeValue(field, name as CFString, &value) {
  case .attributeUnsupported, .noValue: return nil
  case .success:
    guard let typed = value as? T else { throw FieldError.unknown }
    return typed
  default: throw FieldError.unknown
  }
}

private func textRange(_ value: CFTypeRef) throws -> NSRange {
  var range = CFRange()
  guard CFGetTypeID(value) == AXValueGetTypeID(),
    AXValueGetValue(value as! AXValue, .cfRange, &range),
    range.location >= 0, range.length >= 0
  else { throw FieldError.unknown }
  return NSRange(location: range.location, length: range.length)
}

private func selection(_ field: AXUIElement) throws -> NSRange? {
  let single: CFTypeRef? = try optionalAttribute(field, kAXSelectedTextRangeAttribute)
  let ranges: [CFTypeRef]? = try optionalAttribute(field, kAXSelectedTextRangesAttribute)
  var caret = try single.map(textRange)
  if let ranges, !ranges.isEmpty {
    guard ranges.count == 1 else { throw FieldError.unknown }
    let only = try textRange(ranges[0])
    guard caret == nil || caret == only else { throw FieldError.unknown }
    caret = only
  }
  if let caret, caret.location >= 100_000_000 { throw FieldError.unknown }
  return caret
}

private func writable(_ field: AXUIElement, _ name: String) throws -> Bool {
  var can = DarwinBoolean(false)
  switch AXUIElementIsAttributeSettable(field, name as CFString, &can) {
  case .success: return can.boolValue
  case .attributeUnsupported, .noValue: return false
  default: throw FieldError.unknown
  }
}

private func sensitive(_ field: AXUIElement) throws -> Bool {
  let subrole: String? = try optionalAttribute(field, kAXSubroleAttribute)
  if subrole == kAXSecureTextFieldSubrole { return true }
  return try optionalAttribute(field, "AXProtectedContent") == true
}

private func enabled(_ field: AXUIElement) throws -> Bool {
  try optionalAttribute(field, kAXEnabledAttribute) != false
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

private func readRange(_ field: AXUIElement, _ range: NSRange) -> String? {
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
  guard let count = attribute(field, kAXNumberOfCharactersAttribute) as? Int,
    count <= 128, NSMaxRange(range) <= count,
    let value = attribute(field, kAXValueAttribute) as? String,
    value.utf16.count == count
  else { return nil }
  return (value as NSString).substring(with: range)
}

enum WriteRoute {
  case inputSource, accessibility, webText, unicode, draft

  var postsText: Bool { self == .webText || self == .unicode }

  static func choose(
    role: String, inline: Bool, writable: Bool, readable: Bool,
    selectionLength: Int?, marked: Bool, web: Bool = false, selectedTextLength: Int? = nil,
    focused: Bool? = nil, editable: Bool? = nil, valueWritable: Bool = false
  ) -> Self {
    let standard = [kAXTextAreaRole, kAXTextFieldRole, kAXComboBoxRole].contains(role)
    guard !marked, focused != false, editable != false,
      (selectionLength ?? 0) == 0, (selectedTextLength ?? 0) == 0
    else { return .draft }
    if inline { return standard || writable || editable == true ? .inputSource : .draft }
    guard selectionLength == 0 || selectedTextLength == 0 else { return .draft }
    if selectionLength == 0 && writable && readable && (standard || focused == true) {
      return web ? .webText : .accessibility
    }
    // AXValue is evidence of editability only for a text control. Never replace
    // the field's entire value, even if it advertises a setter.
    guard focused == true, writable || editable == true || (standard && valueWritable)
    else { return .draft }
    return .unicode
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
          || (0xF700...0xF8FF).contains($0.value)  // AppKit function keys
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

// Freeze the route and every available edit invariant, even when a full
// readback snapshot is impossible. Never upgrade or downgrade after arming.
private struct EditorState: Equatable {
  let route: WriteRoute
  let caret: NSRange?
  let count: Int?
  let snapshot: InsertionSnapshot?

  init(_ field: AXUIElement, role: String, inline: Bool, web: Bool) throws {
    let focused: Bool? = try optionalAttribute(field, kAXFocusedAttribute)
    let editable: Bool? = try optionalAttribute(field, "AXEditable")
    var marked = false
    for name in ["AXMarkedTextRange", "AXTextInputMarkedRange"] {
      if let value: CFTypeRef = try optionalAttribute(field, name), try textRange(value).length != 0 {
        marked = true
        break
      }
    }
    caret = try selection(field)
    let selected: String? = caret == nil ? try optionalAttribute(field, kAXSelectedTextAttribute) : nil
    count = try optionalAttribute(field, kAXNumberOfCharactersAttribute)
    if let count, !(0...100_000_000).contains(count) || (caret?.location ?? 0) > count {
      throw FieldError.unknown
    }
    if let count, let caret {
      snapshot = InsertionSnapshot(count: count, selection: caret) { readRange(field, $0) }
    } else {
      snapshot = nil
    }
    let canReplace = try writable(field, kAXSelectedTextAttribute)
    route = try WriteRoute.choose(
      role: role, inline: inline, writable: canReplace, readable: snapshot != nil,
      selectionLength: caret?.length, marked: marked, web: web,
      selectedTextLength: selected?.utf16.count, focused: focused, editable: editable,
      valueWritable: !canReplace && writable(field, kAXValueAttribute))
    guard route != .draft else { throw FieldError.unknown }
  }
}

struct Destination {
  let pid: pid_t
  let app: AXUIElement
  let window: AXUIElement
  let field: AXUIElement
  private let state: EditorState
  var route: WriteRoute { state.route }
  var canReadBack: Bool { state.snapshot != nil }
  private let source: String
  private let doc: String?
  private let identifier: String?
  private let title: String?
  private let process: NSRunningApplication
  private let role: String
  private let web: Bool

  static func blocked(requireFocus: Bool = false) -> Bool {
    if IsSecureEventInputEnabled() { return true }
    guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication else {
      return false
    }
    let app = AXUIElementCreateApplication(front.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.35)
    if let field = element(attribute(app, kAXFocusedUIElementAttribute)) {
      return (try? sensitive(field)) == true
    }
    return requireFocus
  }

  init?() {
    guard AXIsProcessTrusted(), !IsSecureEventInputEnabled(),
      let front = NSWorkspace.shared.frontmostApplication, let inputID = inputSourceID()
    else { return nil }
    let a = AXUIElementCreateApplication(front.processIdentifier)
    AXUIElementSetMessagingTimeout(a, 0.35)
    guard let w = element(attribute(a, kAXFocusedWindowAttribute)),
      let f = element(attribute(a, kAXFocusedUIElementAttribute)),
      (try? sensitive(f)) == false, let role = attribute(f, kAXRoleAttribute) as? String,
      role != kAXSecureTextFieldSubrole, same(attribute(f, kAXWindowAttribute), w),
      (try? enabled(f)) == true
    else { return nil }
    let inline = inputID == inlineBundleID + ".voice" || inputID == inlineBundleID
    let web = Self.isWebEditor(f)
    guard let state = try? EditorState(f, role: role, inline: inline, web: web) else { return nil }
    self.web = web
    self.state = state
    self.process = front
    self.role = role
    source = inputID
    pid = front.processIdentifier
    app = a
    window = w
    field = f
    doc = attribute(w, kAXDocumentAttribute) as? String
    title = attribute(w, kAXTitleAttribute) as? String
    identifier = attribute(f, kAXIdentifierAttribute) as? String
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

  func matches(original: Bool) -> Bool {
    guard AXIsProcessTrusted(), !IsSecureEventInputEnabled(),
      inputSourceID() == source,
      !process.isTerminated, NSWorkspace.shared.frontmostApplication == process,
      same(attribute(field, kAXWindowAttribute), window),
      attribute(field, kAXRoleAttribute) as? String == role,
      (try? enabled(field)) == true,
      same(attribute(app, kAXFocusedWindowAttribute), window),
      same(attribute(app, kAXFocusedUIElementAttribute), field),
      (try? sensitive(field)) == false,
      (attribute(window, kAXTitleAttribute) as? String) == title,
      (attribute(window, kAXDocumentAttribute) as? String) == doc,
      (attribute(field, kAXIdentifierAttribute) as? String) == identifier
    else { return false }
    if !original { return true }
    let current = try? EditorState(field, role: role, inline: route == .inputSource, web: web)
    return current == state
  }

  func insertOnce(_ text: String, unchanged: () -> Bool, claim: () -> Bool) -> EditResult {
    guard route == .accessibility || route.postsText, !text.isEmpty else { return .unavailable }
    let event = route.postsText ? WebText(text) : nil
    if route.postsText && (event == nil || !CGPreflightPostEventAccess()) { return .unavailable }
    guard matches(original: true), AXIsProcessTrusted(),
      NSWorkspace.shared.frontmostApplication == process,
      same(attribute(app, kAXFocusedWindowAttribute), window),
      same(attribute(app, kAXFocusedUIElementAttribute), field),
      (try? sensitive(field)) == false, !IsSecureEventInputEnabled(), unchanged()
    else { return .interrupted }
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
    guard let before = state.snapshot, matches(original: false), let after = try? selection(field),
      let count = attribute(field, kAXNumberOfCharactersAttribute) as? Int,
      before.confirms(
        text, count: count, selection: after, web: web, read: { readRange(field, $0) })
    else { return .uncertain }
    return .applied
  }
}
