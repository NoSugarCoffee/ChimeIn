import AppKit
import Carbon

typealias DeliveryCallback = @convention(c) (UInt64, Int32) -> Void

enum DeliveryState: Int32 {
  case practice = 1
  case entered = 2
  case draft = 4
  case uncertain = 5
  case denied = 6
  case interrupted = 7
  case caption = 11
  case localResult = 12
  case cancelled = 13
}

// Single-use permit revoked synchronously on Esc / Cancel so queued main-thread
// work can never mutate the host editor after revocation.
final class WritePermit {
  private let lock = NSLock()
  private var current: UInt64?

  func begin(_ ticket: UInt64) {
    lock.lock()
    defer { lock.unlock() }
    current = ticket
  }

  func revoke(_ ticket: UInt64? = nil) {
    lock.lock()
    defer { lock.unlock() }
    if ticket == nil || current == ticket { current = nil }
  }

  func claim(_ ticket: UInt64, before deadline: DispatchTime) -> Bool {
    lock.lock()
    defer { lock.unlock() }
    guard current == ticket else { return false }
    current = nil
    return DispatchTime.now() < deadline
  }
}

private let permit = WritePermit()
func revokeCurrentDelivery() { permit.revoke() }

private struct ClickSnapshot: Equatable {
  let left = CGEventSource.counterForEventType(.combinedSessionState, eventType: .leftMouseDown)
  let right = CGEventSource.counterForEventType(.combinedSessionState, eventType: .rightMouseDown)
  let other = CGEventSource.counterForEventType(.combinedSessionState, eventType: .otherMouseDown)
}

private final class PendingHotkey {
  let external: Bool
  let protected: Bool
  let target: Destination?
  private var invalidated = false
  private let clicks = ClickSnapshot()
  private var keyMonitor: Any?
  private var inputObserver: NSObjectProtocol?
  var changed: Bool { invalidated || clicks != ClickSnapshot() }
  var composing = false
  private var watched: [(AXUIElement, String)] = []
  private var watch: NSObjectProtocol?
  private var focusObserver: AXObserver?

  init() {
    let origin = NSWorkspace.shared.frontmostApplication?.processIdentifier
    external = origin != getpid()
    protected = external && Destination.blocked()
    target = external && !protected ? Destination() : nil
    if let target {
      guard origin == target.pid else {
        invalidated = true
        return
      }
      keyMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard !event.isARepeat else { return }
        self?.invalidated = true
      }
      if keyMonitor == nil { invalidated = true }
      inputObserver = DistributedNotificationCenter.default().addObserver(
        forName: Notification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
        object: nil, queue: .main
      ) { [weak self] _ in self?.invalidated = true }
      var observer: AXObserver?
      let rc = AXObserverCreate(
        target.pid,
        { _, _, name, ref in
          guard let ref else { return }
          let hot = Unmanaged<PendingHotkey>.fromOpaque(ref).takeUnretainedValue()
          if hot.composing
            && [kAXSelectedTextChangedNotification, kAXValueChangedNotification].contains(
              name as String)
          {
            return
          }
          hot.invalidated = true
        }, &observer)
      if rc == .success, let observer {
        let ref = Unmanaged.passUnretained(self).toOpaque()
        for (element, name) in [
          (target.app, kAXFocusedUIElementChangedNotification),
          (target.app, kAXFocusedWindowChangedNotification),
          (target.field, kAXSelectedTextChangedNotification),
          (target.field, kAXValueChangedNotification),
        ] {
          if AXObserverAddNotification(observer, element, name as CFString, ref) == .success {
            watched.append((element, name))
          } else {
            invalidated = true
          }
        }
        CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
        self.focusObserver = observer
      } else {
        invalidated = true
      }
    }
    if external {
      watch = NSWorkspace.shared.notificationCenter.addObserver(
        forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
      ) { [weak self] _ in self?.invalidated = true }
    }
  }

  deinit {
    if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
    if let inputObserver { DistributedNotificationCenter.default().removeObserver(inputObserver) }
    if let observer = focusObserver {
      CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
      for (element, name) in watched {
        AXObserverRemoveNotification(observer, element, name as CFString)
      }
    }
    if let watch { NSWorkspace.shared.notificationCenter.removeObserver(watch) }
  }
}

private final class Delivery {
  let ticket: UInt64
  let callback: DeliveryCallback
  let keyboard: PendingHotkey?
  let live: Bool
  let run = UUID().uuidString
  var local: Composition?
  var remote = false
  var ended = false
  var blocked = false
  var unsafeWrite = false
  var changed = false
  var timer: Timer?
  var wrote = false
  var previous = ""
  var fieldOwnsPreview: Bool { live && (remote || local != nil) }

  init(_ id: UInt64, _ reply: @escaping DeliveryCallback, _ hotkey: PendingHotkey?, _ live: Bool) {
    ticket = id
    callback = reply
    self.live = live
    self.keyboard = hotkey
  }

  func transmit(_ op: Op, _ text: String = "") -> EditResult {
    guard let target = keyboard?.target else { return .unavailable }
    let fd = Wire.makeSocket()
    guard fd >= 0 else { return .unavailable }
    defer { close(fd) }
    let exe = helperInstall.appendingPathComponent("Contents/MacOS/ChimeInInline")
    guard Wire.address({ connect(fd, $0, $1) }) == 0,
      Wire.peer(fd, bundle: inlineBundleID, executable: exe)
    else { return .unavailable }
    return Wire.request(fd, Payload(op: op, session: run, target: target.pid, text: text))
  }

  func inform(_ s: DeliveryState) { callback(ticket, s.rawValue) }

  func start(_ practiceSample: Bool) {
    if let hot = keyboard, hot.external {
      if hot.protected || Destination.blocked(requireFocus: false) {
        blocked = true
        cancel()
        inform(.denied)
        return
      }
      if hot.target == nil || hot.changed || hot.target?.matches(original: true) != true {
        changed = true
      }
      if !changed, let target = hot.target, target.route == .inputSource {
        switch transmit(.begin) {
        case .applied:
          remote = true
          if target.route.isInlinePreview(live: live) { inform(.practice) }
        case .unavailable, .interrupted, .guarded, .uncertain:
          changed = true
        }
      }
      timer = Timer.scheduledTimer(withTimeInterval: 0.14, repeats: true) { [weak self] _ in
        self?.verify()
      }
      return
    }
    if practiceSample && pad == nil { practicePad().present(visible: false, zh: shellIsZh) }
    guard let pad, pad.window.isVisible, pad.field.stillFocused,
      practiceSample || (keyboard != nil && pad.window.isKeyWindow)
    else { return }
    guard let edit = Composition(pad.field) else {
      pad.status.stringValue =
        pad.isZh
        ? "请先取消选区或确认其他输入法的候选。"
        : "Clear selection or active IME composition first."
      return
    }
    local = edit
    pad.field.interrupt = { [weak self] in
      guard let self, !self.ended else { return }
      self.cancel()
      self.inform(.interrupted)
    }
    pad.status.stringValue =
      pad.isZh
      ? (live ? "正在听 · 下划线为实时预览，Esc 取消" : "正在听 · 停止后一次写入，Esc 取消")
      : (live ? "Listening · Underlined live preview, Esc to cancel" : "Listening · Single commit on release, Esc to cancel")
    if live { inform(.practice) }
  }

  func verify(finalizing: Bool = false) {
    guard !ended, let hot = keyboard, hot.external else { return }
    if !blocked && Destination.blocked(requireFocus: false) {
      blocked = true
      cancel()
      // Do not capture protected input. A completed transcript from the
      // original editor can still be recovered if focus changed at commit.
      inform(finalizing ? (wrote || unsafeWrite ? .uncertain : .draft) : .denied)
    } else if !changed && (hot.changed || hot.target?.matches(original: !wrote) != true) {
      changed = true
    }
  }

  func preview(_ text: String) {
    guard !ended && fieldOwnsPreview, previous != text else { return }
    verify()
    guard !blocked && !changed && !unsafeWrite else { return }
    previous = text
    if let edit = local {
      if edit.preview(text) != .applied {
        cancel()
        inform(.interrupted)
      }
    } else if remote {
      keyboard?.composing = true
      let result = transmit(.update, text)
      if result == .applied {
        wrote = true
      } else {
        unsafeWrite = true
      }
    }
  }

  func cancel() {
    guard !ended else { return }
    ended = true
    timer?.invalidate()
    if let edit = local {
      let result = edit.finish(nil)
      let p = practicePad()
      p.field.interrupt = nil
      p.status.stringValue =
        p.isZh
        ? (result == .applied ? "已取消 · 已保留原文" : "请检查输入位置")
        : (result == .applied ? "Cancelled · Original text preserved" : "Check original field")
    } else if remote {
      _ = transmit(.cancel)
    }
  }

  func finish(_ text: String, before deadline: DispatchTime) {
    guard !ended else { return }
    verify(finalizing: true)
    guard !ended else { return }
    guard !text.isEmpty else {
      cancel()
      inform(wrote || unsafeWrite ? .uncertain : .draft)
      return
    }
    let claim = { permit.claim(self.ticket, before: deadline) }
    if !blocked && (keyboard?.target == nil || remote) {
      guard claim() else {
        cancel()
        inform(DispatchTime.now() >= deadline ? .draft : .cancelled)
        return
      }
    }
    ended = true
    timer?.invalidate()
    if let edit = local {
      let ok = edit.finish(text) == .applied
      let p = practicePad()
      p.field.interrupt = nil
      p.status.stringValue =
        p.isZh
        ? (ok ? "已确认 · 可以继续打字" : "输入位置已变，请核对草稿")
        : (ok ? "Inserted · Keep typing" : "Target changed · Check draft")
      inform(ok ? .entered : .uncertain)
      return
    }
    guard let hot = keyboard, hot.external else {
      inform(.localResult)
      return
    }
    if changed || unsafeWrite || hot.changed {
      if remote { _ = transmit(.cancel) }
      if unsafeWrite || wrote { inform(.uncertain) } else { inform(.draft) }
      return
    }
    guard let target = hot.target else {
      inform(.draft)
      return
    }
    let result: EditResult
    if remote {
      result = transmit(.finish, text)
    } else {
      result = target.insertOnce(text, unchanged: { !hot.changed }, claim: claim)
    }
    if !remote && target.route.postsText && target.canReadBack && result == .uncertain {
      // AX can lag event delivery. Poll for evidence without ever writing again.
      func pollReadback(_ delays: [TimeInterval]) {
        guard let next = delays.first else {
          inform(.uncertain)
          return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + next) { [self] in
          if target.readback(text) == .applied {
            inform(.entered)
          } else {
            pollReadback(Array(delays.dropFirst()))
          }
        }
      }
      pollReadback([0.09, 0.13, 0.16])
      return
    }
    switch result {
    case .applied: inform(.entered)
    case .uncertain: inform(.uncertain)
    case .interrupted: inform(remote ? .uncertain : .draft)
    case .guarded:
      inform(remote ? .uncertain : (DispatchTime.now() >= deadline ? .draft : .cancelled))
    case .unavailable: if wrote { inform(.uncertain) } else { inform(.draft) }
    }
  }
}

private var pad: Practice?
private func practicePad() -> Practice {
  if let pad { return pad }
  let panel = Practice()
  pad = panel
  return panel
}
private var pressed: PendingHotkey?
private var pressToken: UInt64 = 0
private var delivery: Delivery?

@_cdecl("chimein_open_practice")
public func chimeinOpenPractice(_ isZh: Bool) {
  DispatchQueue.main.async {
    guard delivery == nil else { return }
    practicePad().present(visible: true, zh: isZh)
  }
}

func snapshotHotkey() -> UInt64? {
  pressToken += 1
  let hot = PendingHotkey()
  pressed = hot
  DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak hot] in
    if pressed === hot { pressed = nil }
  }
  return hot.protected ? nil : pressToken
}

@_cdecl("chimein_delivery_start")
public func chimeinDeliveryStart(
  _ ticket: UInt64, _ live: Bool, _ token: UInt64, _ practiceSample: Bool,
  _ callback: @escaping @convention(c) (UInt64, Int32) -> Void
) {
  permit.begin(ticket)
  DispatchQueue.main.async {
    delivery?.cancel()
    delivery = nil
    let hot = token != 0 && token == pressToken ? pressed : nil
    if hot != nil { pressed = nil }
    if token != 0 && hot == nil {
      callback(ticket, DeliveryState.interrupted.rawValue)
      return
    }
    let d = Delivery(ticket, callback, hot, live)
    delivery = d
    listenEsc(true)
    d.start(practiceSample)
    if live && !d.blocked && !d.fieldOwnsPreview { d.inform(.caption) }
  }
}

@_cdecl("chimein_delivery_event")
public func chimeinDeliveryEvent(
  _ ticket: UInt64, _ event: Int32, _ ptr: UnsafePointer<CChar>, _ budgetMs: UInt64
) {
  if event == 2 { permit.revoke(ticket) }
  let deadline = DispatchTime.now() + .milliseconds(Int(min(budgetMs, 5000)))
  let text = String(cString: ptr)
  DispatchQueue.main.async {
    guard let d = delivery, d.ticket == ticket else { return }
    if event == 0 {
      d.preview(text)
      return
    }
    listenEsc(false)
    if event == 1 {
      d.finish(text, before: deadline)
    } else {
      d.cancel()
      d.inform(.cancelled)
    }
    permit.revoke(ticket)
    delivery = nil
  }
}

@_cdecl("chimein_open_cross_app_settings")
public func chimeinOpenCrossAppSettings(_ isZh: Bool) {
  DispatchQueue.main.async {
    let alert = NSAlert()
    let shortcut = currentHoldLabel(zh: isZh)
    let trusted = AXIsProcessTrusted()
    if isZh {
      alert.messageText = "跨应用听写设置"
      alert.informativeText = """
        在任意聊天或文档输入框内使用 \(shortcut) 听写。常规听写保留你当前的输入法，只需开启「辅助功能」权限。

        若焦点切换导致未写入，草稿会保留在菜单栏 5 分钟，不会覆盖剪贴板，也不会阻塞下一次听写。

        如需在支持的应用里体验框内实时预览，可安装并选用可选输入源「ChimeIn Inline」。

        当前辅助功能权限：\(trusted ? "已开启" : "未开启")
        """
      alert.addButton(withTitle: "完成")
      alert.addButton(withTitle: "打开辅助功能")
      alert.addButton(withTitle: "安装 ChimeIn Inline")
      alert.addButton(withTitle: "取消")
    } else {
      alert.messageText = "Cross-App Dictation Setup"
      alert.informativeText = """
        Use \(shortcut) inside any chat or document editor. Ordinary dictation keeps your current keyboard and only requires Accessibility permission.

        If focus changes before delivery, your draft stays recoverable from the menu bar for 5 minutes without overwriting the clipboard or blocking your next dictation.

        For optional inline caret previews in compatible apps, install and select the optional input source "ChimeIn Inline".

        Current Accessibility status: \(trusted ? "Granted" : "Not Granted")
        """
      alert.addButton(withTitle: "Done")
      alert.addButton(withTitle: "Open Accessibility")
      alert.addButton(withTitle: "Install ChimeIn Inline")
      alert.addButton(withTitle: "Cancel")
    }
    let response = alert.runModal()
    if response == .alertSecondButtonReturn {
      NSWorkspace.shared.open(
        URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")!
      )
    } else if response == .alertThirdButtonReturn {
      installInlineInputSource(isZh: isZh)
    }
  }
}

private func installInlineInputSource(isZh: Bool) {
  let info = NSAlert()
  do {
    let fm = FileManager.default
    guard let source = Bundle.main.resourceURL?.appendingPathComponent("ChimeIn Inline.app"),
      fm.fileExists(atPath: source.path)
    else {
      throw NSError(
        domain: "ChimeIn", code: 1,
        userInfo: [
          NSLocalizedDescriptionKey: isZh
            ? "当前安装包内未找到 ChimeIn Inline.app"
            : "ChimeIn Inline.app not found inside app bundle",
        ])
    }
    try fm.createDirectory(
      at: helperInstall.deletingLastPathComponent(), withIntermediateDirectories: true)
    if fm.fileExists(atPath: helperInstall.path) {
      try fm.removeItem(at: helperInstall)
    }
    try fm.copyItem(at: source, to: helperInstall)
    let status = TISRegisterInputSource(helperInstall as CFURL)
    info.messageText = isZh ? "ChimeIn Inline 已安装" : "ChimeIn Inline Installed"
    info.informativeText =
      isZh
      ? "请在「系统设置 → 键盘 → 输入法 → 编辑 → ＋」中添加 ChimeIn Inline（状态码：\(status)）。"
      : "Add ChimeIn Inline in System Settings → Keyboard → Input Sources → Edit → + (status: \(status))."
    info.addButton(withTitle: isZh ? "打开键盘设置" : "Open Keyboard Settings")
    info.addButton(withTitle: isZh ? "稍后" : "Later")
    if info.runModal() == .alertFirstButtonReturn {
      NSWorkspace.shared.open(
        URL(string: "x-apple.systempreferences:com.apple.Keyboard-Settings.extension")!)
    }
  } catch {
    info.messageText = isZh ? "安装未完成" : "Installation Incomplete"
    info.informativeText = error.localizedDescription
    info.runModal()
  }
}
