import Foundation

enum EditResult: UInt8 {
  case unavailable, applied, interrupted, uncertain, guarded
}

protocol TextTarget: AnyObject {
  var selection: NSRange { get }
  var marked: NSRange { get }
  var stillFocused: Bool { get }
  func read(_ range: NSRange) -> String?
  func replaceMarked(_ text: String, previous: NSRange)
  func commit(_ text: String, previous: NSRange)
}

/// Only the current composition can be changed. An interruption permanently
/// invalidates the lease, even if the user subsequently returns to this field.
final class Composition {
  private let client: TextTarget
  private let start: Int
  private let context: NSRange
  private let prefix: String
  private var draft = ""
  private(set) var active = true
  private var range: NSRange { NSRange(location: start, length: draft.utf16.count) }

  init?(_ client: TextTarget) {
    guard client.stillFocused else { return nil }
    let s = client.selection
    guard s.location >= 0, s.location < 100_000_000, s.length == 0, client.marked.length == 0 else {
      return nil
    }
    self.client = client
    start = s.location
    let n = min(12, start)
    context = NSRange(location: start - n, length: n)
    guard let str = n > 0 ? client.read(context) : "" else { return nil }
    prefix = str
  }

  private func matches() -> Bool {
    guard active, client.stillFocused else { return false }
    let caret = client.selection
    let m = client.marked
    guard caret == NSRange(location: NSMaxRange(range), length: 0),
      context.length == 0 || client.read(context) == prefix
    else { return false }
    if draft.isEmpty { return m.length == 0 }
    return m == range && client.read(m) == draft
  }

  func invalidate() { active = false }

  func preview(_ text: String) -> EditResult {
    guard text.utf16.count < 16384, matches() else {
      invalidate()
      return .interrupted
    }
    guard draft != text else { return .applied }
    client.replaceMarked(text, previous: range)
    draft = text
    guard matches() else {
      invalidate()
      return .uncertain
    }
    return .applied
  }

  func finish(_ final: String?) -> EditResult {
    guard matches() else {
      invalidate()
      return .interrupted
    }
    invalidate()
    if let text = final, !text.isEmpty {
      client.commit(text, previous: range)
      let inserted = NSRange(location: start, length: text.utf16.count)
      guard client.stillFocused, client.marked.length == 0, client.read(inserted) == text else {
        return .uncertain
      }
    } else if !draft.isEmpty {
      client.replaceMarked("", previous: range)
      guard client.marked.length == 0, client.selection == NSRange(location: start, length: 0)
      else { return .uncertain }
    }
    return .applied
  }
}
