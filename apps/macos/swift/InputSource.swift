import AppKit
import Carbon
import InputMethodKit

private var currentSession: String?
private var lease: Composition?
private weak var controller: ChimeInInputController?
private var heldTarget: InputTarget?
private var lastUpdate = 0.0

private final class InputTarget: TextTarget {
  let proxy: IMKTextInput
  weak var owner: ChimeInInputController?
  let pid: pid_t

  init(_ proxy: IMKTextInput, _ controller: ChimeInInputController, _ pid: pid_t) {
    self.proxy = proxy
    self.owner = controller
    self.pid = pid
  }

  var stillFocused: Bool {
    guard owner != nil, owner === controller, !IsSecureEventInputEnabled(),
      let app = NSWorkspace.shared.frontmostApplication,
      app.processIdentifier == pid, app.bundleIdentifier == proxy.bundleIdentifier()
    else { return false }
    return true
  }

  var selection: NSRange { proxy.selectedRange() }
  var marked: NSRange { proxy.markedRange() }
  func read(_ range: NSRange) -> String? { proxy.string(from: range, actualRange: nil) }
  func replaceMarked(_ text: String, previous: NSRange) {
    proxy.setMarkedText(
      text, selectionRange: NSRange(location: text.utf16.count, length: 0),
      replacementRange: NSRange(location: NSNotFound, length: 0))
  }
  func commit(_ text: String, previous: NSRange) {
    proxy.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
  }
}

private func invalidateLease() {
  lease?.invalidate()
  lease = nil
  currentSession = nil
  heldTarget = nil
}

private func process(_ req: Payload) -> EditResult {
  guard !IsSecureEventInputEnabled(), let c = controller, let p = c.client() else {
    invalidateLease()
    return .guarded
  }
  if req.op == .begin {
    if lease != nil {
      _ = lease?.finish(nil)
      invalidateLease()
      return .interrupted
    }
    let field = InputTarget(p, c, req.target)
    guard field.stillFocused, let edit = Composition(field) else { return .guarded }
    currentSession = req.session
    heldTarget = field
    lease = edit
    lastUpdate = ProcessInfo.processInfo.systemUptime
    return .applied
  }
  guard req.session == currentSession, let edit = lease, heldTarget?.pid == req.target else {
    return .interrupted
  }
  lastUpdate = ProcessInfo.processInfo.systemUptime
  let result: EditResult
  switch req.op {
  case .update: result = edit.preview(req.text)
  case .finish: result = edit.finish(req.text)
  case .cancel: result = edit.finish(nil)
  case .begin: return .interrupted
  }
  if result != .applied || req.op != .update { invalidateLease() }
  return result
}

@objc(ChimeInInputController)
final class ChimeInInputController: IMKInputController {
  override func activateServer(_ sender: Any!) {
    super.activateServer(sender)
    if controller !== self { invalidateLease() }
    controller = self
  }
  override func deactivateServer(_ sender: Any!) {
    if controller === self {
      invalidateLease()
      controller = nil
    }
    super.deactivateServer(sender)
  }
  override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
    guard controller === self, let active = lease, event?.type == .keyDown else { return false }
    let escape = event?.keyCode == 53
    _ = active.finish(nil)
    invalidateLease()
    return escape
  }
  override func commitComposition(_ sender: Any!) {
    if controller === self { invalidateLease() }
  }
}

@main
struct InputSource {
  static func main() {
    let app = NSApplication.shared
    let name = Bundle.main.object(forInfoDictionaryKey: "InputMethodConnectionName") as! String
    guard let server = IMKServer(name: name, bundleIdentifier: inlineBundleID) else { exit(1) }
    if CommandLine.arguments.contains("--verify-server") {
      guard NSClassFromString("ChimeInInputController") == ChimeInInputController.self else {
        exit(3)
      }
      print("ChimeInInline IMKServer initialized; ChimeInInputController loaded")
      return
    }
    let fd = Wire.makeSocket()
    guard fd >= 0 else { exit(1) }
    var unlimited = timeval()
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &unlimited, socklen_t(MemoryLayout<timeval>.size))
    unlink(inlineSocket)
    guard Wire.address({ Darwin.bind(fd, $0, $1) }) == 0, chmod(inlineSocket, 0o600) == 0,
      listen(fd, 4) == 0
    else { exit(2) }
    DispatchQueue.global(qos: .userInitiated).async {
      while true {
        let incoming = accept(fd, nil, nil)
        if incoming < 0 {
          if errno == EINTR || errno == EAGAIN { continue }
          break
        }
        defer { close(incoming) }
        guard
          Wire.peer(
            incoming, bundle: chimeinHostBundleID,
            executableSuffix: ".app/Contents/MacOS/chimein")
        else {
          continue
        }
        var yes: Int32 = 1
        setsockopt(incoming, SOL_SOCKET, SO_NOSIGPIPE, &yes, 4)
        var timeout = timeval(tv_sec: 0, tv_usec: 500000)
        setsockopt(
          incoming, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        guard let req = Wire.receive(incoming) else { continue }
        let time = ProcessInfo.processInfo.systemUptime
        let result: EditResult = DispatchQueue.main.sync {
          guard ProcessInfo.processInfo.systemUptime - time < 0.4 else { return .interrupted }
          return process(req)
        }
        _ = Wire.writeAll(incoming, Data([result.rawValue]))
      }
    }
    Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
      if let stale = lease, ProcessInfo.processInfo.systemUptime - lastUpdate > 70 {
        _ = stale.finish(nil)
        invalidateLease()
      }
    }
    withExtendedLifetime(server) { app.run() }
  }
}
