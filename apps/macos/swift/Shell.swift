import AVFoundation
import AppKit
import Carbon
import Security

public typealias ShellCallback = @convention(c) (Int32, UInt64) -> Void
public typealias CopyCallback = @convention(c) (Int32, UInt64, Bool) -> Void
public typealias RecorderCallback = @convention(c) (UnsafePointer<CChar>) -> Void

// MARK: - Shared Shortcut Model (matches crates/chimein-core/src/settings.rs)

enum ShortcutKind: String, Codable {
  case soloModifier = "solo_modifier"
  case functionKey = "function_key"
  case chord = "chord"
}

struct ShortcutBinding: Codable, Equatable {
  let kind: ShortcutKind
  let key_code: UInt16
  let modifier_mask: UInt32
  let side: String?
  let label: String

  static let modShift: UInt32 = 1
  static let modControl: UInt32 = 2
  static let modOption: UInt32 = 4
  static let modCommand: UInt32 = 8
  static let modFunction: UInt32 = 16

  static func leftShift() -> Self {
    Self(
      kind: .soloModifier, key_code: UInt16(kVK_Shift), modifier_mask: modShift, side: "left",
      label: "Left ⇧ Shift")
  }
  static func rightShift() -> Self {
    Self(
      kind: .soloModifier, key_code: UInt16(kVK_RightShift), modifier_mask: modShift, side: "right",
      label: "Right ⇧ Shift")
  }
  static func fnKey() -> Self {
    Self(
      kind: .soloModifier, key_code: UInt16(kVK_Function), modifier_mask: modFunction, side: nil,
      label: "Fn (🌐)")
  }

  static func mask(from flags: NSEvent.ModifierFlags) -> UInt32 {
    var m: UInt32 = 0
    if flags.contains(.shift) { m |= modShift }
    if flags.contains(.control) { m |= modControl }
    if flags.contains(.option) { m |= modOption }
    if flags.contains(.command) { m |= modCommand }
    if flags.contains(.function) { m |= modFunction }
    return m
  }

  var nsFlag: NSEvent.ModifierFlags {
    var f: NSEvent.ModifierFlags = []
    if modifier_mask & Self.modShift != 0 { f.insert(.shift) }
    if modifier_mask & Self.modControl != 0 { f.insert(.control) }
    if modifier_mask & Self.modOption != 0 { f.insert(.option) }
    if modifier_mask & Self.modCommand != 0 { f.insert(.command) }
    if modifier_mask & Self.modFunction != 0 { f.insert(.function) }
    return f
  }

  func sideMasks() -> (target: UInt, opposite: UInt)? {
    guard kind == .soloModifier else { return nil }
    switch key_code {
    case UInt16(kVK_Shift): return (UInt(NX_DEVICELSHIFTKEYMASK), UInt(NX_DEVICERSHIFTKEYMASK))
    case UInt16(kVK_RightShift): return (UInt(NX_DEVICERSHIFTKEYMASK), UInt(NX_DEVICELSHIFTKEYMASK))
    case UInt16(kVK_Control): return (UInt(NX_DEVICELCTLKEYMASK), UInt(NX_DEVICERCTLKEYMASK))
    case UInt16(kVK_RightControl): return (UInt(NX_DEVICERCTLKEYMASK), UInt(NX_DEVICELCTLKEYMASK))
    case UInt16(kVK_Option): return (UInt(NX_DEVICELALTKEYMASK), UInt(NX_DEVICERALTKEYMASK))
    case UInt16(kVK_RightOption): return (UInt(NX_DEVICERALTKEYMASK), UInt(NX_DEVICELALTKEYMASK))
    case UInt16(kVK_Command): return (UInt(NX_DEVICELCMDKEYMASK), UInt(NX_DEVICERCMDKEYMASK))
    case UInt16(kVK_RightCommand): return (UInt(NX_DEVICERCMDKEYMASK), UInt(NX_DEVICELCMDKEYMASK))
    default: return nil
    }
  }

  var isDownNow: Bool {
    if kind == .soloModifier && key_code == UInt16(kVK_Function) {
      return CGEventSource.flagsState(.combinedSessionState).contains(.maskSecondaryFn)
    }
    return CGEventSource.keyState(.combinedSessionState, key: key_code)
  }

  func soloPressed(in flags: NSEvent.ModifierFlags) -> Bool {
    guard kind == .soloModifier, flags.contains(nsFlag) else { return false }
    guard let (target, opposite) = sideMasks() else { return true }
    let both = flags.rawValue & (target | opposite)
    if both == 0 { return true }
    return (both & target) != 0 && (both & opposite) == 0
  }

  func matchesKeyDown(keyCode: UInt16, flags: NSEvent.ModifierFlags) -> Bool {
    guard kind != .soloModifier, keyCode == key_code else { return false }
    let actual = Self.mask(from: flags) & ~Self.modFunction
    let expected = modifier_mask & ~Self.modFunction
    return actual == expected
  }

  func validate(other: ShortcutBinding?, isZh: Bool) -> String? {
    if key_code == UInt16(kVK_Return) || key_code == UInt16(kVK_Escape) {
      return isZh ? "Return 和 Esc 不能设为听写快捷键" : "Return and Esc cannot be bound."
    }
    if let other, key_code == other.key_code && modifier_mask == other.modifier_mask && side == other.side {
      return isZh ? "不能与另一项听写快捷键重复" : "Cannot duplicate the other dictation shortcut."
    }
    switch kind {
    case .soloModifier:
      if modifier_mask == 0 {
        return isZh ? "无效修饰键" : "Invalid modifier."
      }
    case .functionKey:
      if !Self.functionKeyNames.keys.contains(key_code) {
        return isZh ? "不支持单独绑定普通字符键" : "Unmodified text keys cannot be bound."
      }
    case .chord:
      if modifier_mask == 0 {
        return isZh ? "请至少配合一个修饰键" : "Combine with at least one modifier key."
      }
      let reserved: Set<UInt16> = [
        UInt16(kVK_ANSI_Q), UInt16(kVK_ANSI_W), UInt16(kVK_ANSI_C), UInt16(kVK_ANSI_V),
        UInt16(kVK_ANSI_X), UInt16(kVK_ANSI_Z), UInt16(kVK_Tab), UInt16(kVK_Space),
      ]
      if modifier_mask == Self.modCommand && reserved.contains(key_code) {
        return isZh ? "这是系统保留快捷键，请换一个组合" : "Reserved system shortcut. Choose another."
      }
    }
    return nil
  }

  static let functionKeyNames: [UInt16: String] = [
    UInt16(kVK_F1): "F1", UInt16(kVK_F2): "F2", UInt16(kVK_F3): "F3", UInt16(kVK_F4): "F4",
    UInt16(kVK_F5): "F5", UInt16(kVK_F6): "F6", UInt16(kVK_F7): "F7", UInt16(kVK_F8): "F8",
    UInt16(kVK_F9): "F9", UInt16(kVK_F10): "F10", UInt16(kVK_F11): "F11", UInt16(kVK_F12): "F12",
    UInt16(kVK_F13): "F13", UInt16(kVK_F14): "F14", UInt16(kVK_F15): "F15", UInt16(kVK_F16): "F16",
    UInt16(kVK_F17): "F17", UInt16(kVK_F18): "F18", UInt16(kVK_F19): "F19", UInt16(kVK_F20): "F20",
  ]

  static func fromSoloModifier(keyCode: UInt16) -> ShortcutBinding? {
    switch keyCode {
    case UInt16(kVK_Shift): return leftShift()
    case UInt16(kVK_RightShift): return rightShift()
    case UInt16(kVK_Option):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modOption, side: "left", label: "Left ⌥ Option")
    case UInt16(kVK_RightOption):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modOption, side: "right", label: "Right ⌥ Option")
    case UInt16(kVK_Control):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modControl, side: "left", label: "Left ⌃ Control")
    case UInt16(kVK_RightControl):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modControl, side: "right", label: "Right ⌃ Control")
    case UInt16(kVK_Command):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modCommand, side: "left", label: "Left ⌘ Command")
    case UInt16(kVK_RightCommand):
      return Self(kind: .soloModifier, key_code: keyCode, modifier_mask: modCommand, side: "right", label: "Right ⌘ Command")
    case UInt16(kVK_Function): return fnKey()
    default: return nil
    }
  }

  static func fromKeyDown(keyCode: UInt16, flags: NSEvent.ModifierFlags, chars: String?) -> ShortcutBinding? {
    let mod = mask(from: flags) & ~modFunction
    if mod == 0, let fnName = functionKeyNames[keyCode] {
      return Self(kind: .functionKey, key_code: keyCode, modifier_mask: 0, side: nil, label: fnName)
    }
    guard mod != 0 else { return nil }
    var parts = [String]()
    if mod & modControl != 0 { parts.append("⌃") }
    if mod & modOption != 0 { parts.append("⌥") }
    if mod & modShift != 0 { parts.append("⇧") }
    if mod & modCommand != 0 { parts.append("⌘") }
    let keyStr: String
    if let fnName = functionKeyNames[keyCode] {
      keyStr = fnName
    } else if keyCode == UInt16(kVK_Space) {
      keyStr = "Space"
    } else if let c = chars?.uppercased(), !c.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      keyStr = c
    } else {
      keyStr = "Key\(keyCode)"
    }
    parts.append(keyStr)
    return Self(
      kind: .chord, key_code: keyCode, modifier_mask: mod, side: nil,
      label: parts.joined(separator: " "))
  }
}

struct ShortcutPair: Codable {
  let hold: ShortcutBinding?
  let hands_free: ShortcutBinding?
}

// MARK: - Hold & Hands-Free State Machines

final class HoldShortcut {
  private let binding: ShortcutBinding
  private enum Phase { case idle, pending, listening, ignored }
  private var phase = Phase.idle
  private var timer: Timer?
  private let delay: TimeInterval
  private let activity: () -> UInt32
  private let isDown: () -> Bool
  private let start: () -> Bool
  private let stop: () -> Void

  init(
    binding: ShortcutBinding, delay: TimeInterval = 0.25, activity: @escaping () -> UInt32,
    isDown: @escaping () -> Bool, start: @escaping () -> Bool, stop: @escaping () -> Void
  ) {
    self.binding = binding
    self.delay = delay
    self.activity = activity
    self.isDown = isDown
    self.start = start
    self.stop = stop
  }

  func reset() {
    timer?.invalidate()
    timer = nil
    phase = .idle
  }

  private func released() {
    let wasListening = phase == .listening
    reset()
    if wasListening { stop() }
  }

  func flagsChanged(keyCode: UInt16, flags: NSEvent.ModifierFlags) {
    guard binding.kind == .soloModifier else { return }
    let allMods: NSEvent.ModifierFlags = [.shift, .option, .control, .command, .function]
    let other = allMods.subtracting(binding.nsFlag)
    if phase == .pending && (keyCode != binding.key_code || !flags.intersection(other).isEmpty) {
      timer?.invalidate()
      phase = .ignored
    }
    guard keyCode == binding.key_code else { return }
    guard binding.soloPressed(in: flags) else {
      released()
      return
    }
    guard phase == .idle else { return }
    guard flags.intersection(other).isEmpty else {
      phase = .ignored
      return
    }
    let baseline = activity()
    let observed = isDown()
    phase = .pending
    let arm = Timer(timeInterval: delay, repeats: false) { [weak self] _ in
      guard let self, self.phase == .pending else { return }
      let stillDown = self.isDown()
      if observed && !stillDown {
        self.reset()
        return
      }
      guard self.activity() == baseline, self.start() else {
        self.phase = .ignored
        return
      }
      self.phase = .listening
      if stillDown {
        let check = Timer(timeInterval: 0.08, repeats: true) { [weak self] timer in
          guard let self else {
            timer.invalidate()
            return
          }
          if !self.isDown() { self.released() }
        }
        self.timer = check
        RunLoop.main.add(check, forMode: .common)
      }
    }
    timer = arm
    RunLoop.main.add(arm, forMode: .common)
  }

  func keyDown(keyCode: UInt16, flags: NSEvent.ModifierFlags, isRepeat: Bool) {
    guard binding.kind != .soloModifier, !isRepeat else { return }
    guard binding.matchesKeyDown(keyCode: keyCode, flags: flags), phase == .idle else { return }
    if start() {
      phase = .listening
      let check = Timer(timeInterval: 0.08, repeats: true) { [weak self] timer in
        guard let self else {
          timer.invalidate()
          return
        }
        if !self.isDown() { self.released() }
      }
      timer = check
      RunLoop.main.add(check, forMode: .common)
    }
  }

  func keyUp(keyCode: UInt16) {
    guard binding.kind != .soloModifier, keyCode == binding.key_code else { return }
    released()
  }
}

final class HandsFreeShortcut {
  private let binding: ShortcutBinding
  private var armed = false
  private let toggle: () -> Void

  init(binding: ShortcutBinding, toggle: @escaping () -> Void) {
    self.binding = binding
    self.toggle = toggle
  }

  func reset() { armed = false }

  func flagsChanged(keyCode: UInt16, flags: NSEvent.ModifierFlags) {
    guard binding.kind == .soloModifier, keyCode == binding.key_code else { return }
    let allMods: NSEvent.ModifierFlags = [.shift, .option, .control, .command, .function]
    let other = allMods.subtracting(binding.nsFlag)
    if binding.soloPressed(in: flags) && flags.intersection(other).isEmpty {
      armed = true
    } else if armed {
      armed = false
      toggle()
    }
  }

  func keyDown(keyCode: UInt16, flags: NSEvent.ModifierFlags, isRepeat: Bool) {
    guard binding.kind != .soloModifier, !isRepeat else { return }
    if binding.matchesKeyDown(keyCode: keyCode, flags: flags) {
      toggle()
    }
  }
}

// MARK: - Global Shell State & Menu Bar

var shellIsZh = false
private var send: ShellCallback?
private var activeHold: HoldShortcut?
private var activeHandsFree: HandsFreeShortcut?
private var currentPair = ShortcutPair(hold: nil, hands_free: nil)
private var choosingKey = false
private var escapeHotKey: EventHotKeyRef?
private var globalFlags: Any?
private var globalKeys: Any?
private var globalKeyUp: Any?
private var localMonitor: Any?
private var sleepObserver: NSObjectProtocol?
private var lockObserver: NSObjectProtocol?
private var terminateObserver: NSObjectProtocol?
private var deviceDisconnectObserver: NSObjectProtocol?
private var appearanceObserver: NSKeyValueObservation?
private var statusItem: NSStatusItem?
private var menuController: MenuBarController?
private let escSignature: OSType = 0x4348_494D  // 'CHIM'

private let darkModeLock = NSLock()
private var cachedDarkMode: Bool = {
  UserDefaults.standard.string(forKey: "AppleInterfaceStyle") == "Dark"
}()

private func refreshDarkModeOnMain() {
  let dark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
  darkModeLock.lock()
  cachedDarkMode = dark
  darkModeLock.unlock()
}

func currentHoldLabel(zh: Bool) -> String {
  if let label = currentPair.hold?.label { return label }
  if let label = currentPair.hands_free?.label { return label }
  return zh ? "按钮或已设置的快捷键" : "the button or your shortcut"
}

private func emit(_ code: Int32, _ token: UInt64 = 0) {
  if code == 3 || code == 15 {
    activeHold?.reset()
    activeHandsFree?.reset()
    revokeCurrentDelivery()
  }
  send?(code, token)
}

func finishPractice() { emit(12) }
func practiceSample() { emit(13) }

func listenEsc(_ active: Bool) {
  guard send != nil else { return }
  if ProcessInfo.processInfo.arguments.contains("--showcase")
    || ProcessInfo.processInfo.arguments.contains("--inline-demo")
  {
    return
  }
  if active && escapeHotKey == nil {
    RegisterEventHotKey(
      UInt32(kVK_Escape), 0, EventHotKeyID(signature: escSignature, id: 2),
      GetApplicationEventTarget(), 0, &escapeHotKey)
  } else if !active, let e = escapeHotKey {
    UnregisterEventHotKey(e)
    escapeHotKey = nil
  }
}

private func startExternalCapture(eventCode: Int32) -> Bool {
  if IsSecureEventInputEnabled() {
    emit(9)
    return false
  }
  if NSWorkspace.shared.frontmostApplication?.processIdentifier != getpid()
    && !AXIsProcessTrusted()
  {
    emit(10)
    return false
  }
  guard let token = snapshotHotkey() else {
    emit(9)
    return false
  }
  emit(eventCode, token)
  return true
}

private func installShortcuts(_ pair: ShortcutPair) {
  currentPair = pair
  activeHold?.reset()
  activeHandsFree?.reset()
  if let hold = pair.hold {
    activeHold = HoldShortcut(
      binding: hold,
      activity: {
        CGEventSource.counterForEventType(.combinedSessionState, eventType: .keyDown)
          &+ CGEventSource.counterForEventType(.combinedSessionState, eventType: .leftMouseDown)
          &+ CGEventSource.counterForEventType(.combinedSessionState, eventType: .rightMouseDown)
      },
      isDown: { hold.isDownNow },
      start: { startExternalCapture(eventCode: 1) },
      stop: { emit(2) })
  } else {
    activeHold = nil
  }
  if let hf = pair.hands_free {
    activeHandsFree = HandsFreeShortcut(binding: hf) {
      if IsSecureEventInputEnabled() {
        emit(9)
        return
      }
      if NSWorkspace.shared.frontmostApplication?.processIdentifier != getpid()
        && !AXIsProcessTrusted()
      {
        emit(10)
        return
      }
      let token = snapshotHotkey() ?? 0
      emit(4, token)
    }
  } else {
    activeHandsFree = nil
  }
}

// MARK: - Menu Bar Controller

struct MenuStatePayload: Codable {
  let is_zh: Bool
  let status_line: String
  let recording: Bool
  let failed_gen: UInt64?
  let failed_preview: String?
  let failed_uncertain: Bool?
  let success_gen: UInt64?
  let success_preview: String?
}

private final class MenuBarController: NSObject {
  var failedGen: UInt64 = 0
  var successGen: UInt64 = 0

  func buildMenu(_ state: MenuStatePayload) -> NSMenu {
    let menu = NSMenu()
    let zh = state.is_zh

    let header = NSMenuItem(title: "ChimeIn · \(state.status_line)", action: nil, keyEquivalent: "")
    header.isEnabled = false
    menu.addItem(header)
    menu.addItem(.separator())

    let toggleTitle =
      state.recording
      ? (zh ? "停止录音" : "Stop Dictation")
      : (zh ? "开始录音" : "Start Dictation")
    let toggleItem = NSMenuItem(title: toggleTitle, action: #selector(onToggle), keyEquivalent: "")
    toggleItem.target = self
    menu.addItem(toggleItem)

    let practiceItem = NSMenuItem(
      title: zh ? "打开练习输入框" : "Open Practice Window",
      action: #selector(onPractice), keyEquivalent: "")
    practiceItem.target = self
    menu.addItem(practiceItem)

    if let fg = state.failed_gen, let preview = state.failed_preview {
      failedGen = fg
      menu.addItem(.separator())
      let title =
        (state.failed_uncertain == true)
        ? (zh ? "待核对草稿：\(preview)" : "Check Field Draft: \(preview)")
        : (zh ? "未写入草稿：\(preview)" : "Failed Draft: \(preview)")
      let label = NSMenuItem(title: title, action: nil, keyEquivalent: "")
      label.isEnabled = false
      menu.addItem(label)

      let copyItem = NSMenuItem(
        title: zh ? "复制草稿" : "Copy Failed Draft",
        action: #selector(onCopyFailed), keyEquivalent: "")
      copyItem.target = self
      menu.addItem(copyItem)

      let dismissItem = NSMenuItem(
        title: zh ? "清除草稿" : "Dismiss Failed Draft",
        action: #selector(onDismissFailed), keyEquivalent: "")
      dismissItem.target = self
      menu.addItem(dismissItem)
    }

    if let sg = state.success_gen, let preview = state.success_preview {
      successGen = sg
      menu.addItem(.separator())
      let label = NSMenuItem(
        title: (zh ? "最近成功：\(preview)" : "Recent Result: \(preview)"),
        action: nil, keyEquivalent: "")
      label.isEnabled = false
      menu.addItem(label)

      let copyItem = NSMenuItem(
        title: zh ? "复制最近结果" : "Copy Recent Result",
        action: #selector(onCopySuccess), keyEquivalent: "")
      copyItem.target = self
      menu.addItem(copyItem)

      let dismissItem = NSMenuItem(
        title: zh ? "清除最近结果" : "Dismiss Recent Result",
        action: #selector(onDismissSuccess), keyEquivalent: "")
      dismissItem.target = self
      menu.addItem(dismissItem)
    }

    menu.addItem(.separator())
    let settingsItem = NSMenuItem(
      title: zh ? "打开 ChimeIn 设置…" : "Open ChimeIn Settings…",
      action: #selector(onShowMain), keyEquivalent: ",")
    settingsItem.target = self
    menu.addItem(settingsItem)

    let quitItem = NSMenuItem(
      title: zh ? "退出 ChimeIn" : "Quit ChimeIn",
      action: #selector(onQuit), keyEquivalent: "q")
    quitItem.target = self
    menu.addItem(quitItem)

    return menu
  }

  @objc func onToggle() { emit(20) }
  @objc func onPractice() { emit(21) }
  @objc func onShowMain() {
    chimeinShowMainWindow()
    emit(22)
  }
  @objc func onCopyFailed() { emit(23, failedGen) }
  @objc func onDismissFailed() { emit(24, failedGen) }
  @objc func onCopySuccess() { emit(25, successGen) }
  @objc func onDismissSuccess() { emit(26, successGen) }
  @objc func onQuit() {
    emit(15)
    emit(27)
    NSApp.terminate(nil)
  }
}

// MARK: - Native Bilingual Shortcut Recorder Modal (M93-M102)

private final class ShortcutRecorderPanel {
  static func run(
    isHandsFree: Bool, isZh: Bool, current: ShortcutBinding?, other: ShortcutBinding?
  ) -> (saved: Bool, binding: ShortcutBinding?) {
    let alert = NSAlert()
    alert.messageText =
      isHandsFree
      ? (isZh ? "设置免提切换快捷键" : "Set Hands-Free Shortcut")
      : (isZh ? "设置长按听写快捷键" : "Set Hold-to-Speak Shortcut")
    alert.informativeText =
      isZh
      ? "点击「开始录制」后按下目标按键（支持左/右修饰键、Fn、F 功能键或组合键）。可在下方试按确认，不开启麦克风。按 Esc 取消录制。"
      : "Click Record, then press a side-specific modifier, Fn, function key, or chord. Test press below without opening the microphone. Press Esc to stop recording."

    let container = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 112))
    let display = NSTextField(
      labelWithString: current?.label ?? (isZh ? "未绑定" : "Not set"))
    display.frame = NSRect(x: 0, y: 78, width: 205, height: 26)
    display.font = .monospacedSystemFont(ofSize: 13, weight: .semibold)
    container.addSubview(display)

    let recordBtn = NSButton(
      title: isZh ? "开始录制" : "Record", target: nil, action: nil)
    recordBtn.bezelStyle = .rounded
    recordBtn.frame = NSRect(x: 210, y: 76, width: 110, height: 28)
    container.addSubview(recordBtn)

    let feedback = NSTextField(
      labelWithString: isZh
        ? "试按区域：按下已选快捷键会显示按下/松开状态"
        : "Test area: press your shortcut to see Down / Up feedback")
    feedback.frame = NSRect(x: 0, y: 42, width: 320, height: 28)
    feedback.font = .systemFont(ofSize: 11.5)
    feedback.textColor = .secondaryLabelColor
    feedback.lineBreakMode = .byWordWrapping
    container.addSubview(feedback)

    let presets = NSPopUpButton(frame: NSRect(x: 0, y: 4, width: 320, height: 26))
    presets.addItems(withTitles: [
      isZh ? "快速预设（或直接点击上方录制任意键）…" : "Quick presets (or click Record above)…",
      "Left ⇧ Shift",
      "Right ⇧ Shift",
      "Fn (🌐)",
    ])
    container.addSubview(presets)

    alert.accessoryView = container
    alert.addButton(withTitle: isZh ? "保存" : "Save")
    alert.addButton(withTitle: isZh ? "清除绑定" : "Clear")
    alert.addButton(withTitle: isZh ? "取消" : "Cancel")

    var candidate = current
    var recording = false
    var pendingSolo: ShortcutBinding?

    final class Helper: NSObject {
      var onRecord: (() -> Void)?
      var onPreset: (() -> Void)?
      @objc func recordClicked() { onRecord?() }
      @objc func presetChanged() { onPreset?() }
    }
    let helper = Helper()
    helper.onRecord = {
      recording.toggle()
      pendingSolo = nil
      recordBtn.title =
        recording
        ? (isZh ? "请按键…" : "Press key…")
        : (isZh ? "开始录制" : "Record")
      if recording {
        feedback.textColor = .systemBlue
        feedback.stringValue =
          isZh ? "请按下并松开想绑定的键（Esc 退出录制）" : "Press and release your shortcut (Esc to cancel)"
      }
    }
    helper.onPreset = {
      let chosen: ShortcutBinding? = switch presets.indexOfSelectedItem {
      case 1: ShortcutBinding.leftShift()
      case 2: ShortcutBinding.rightShift()
      case 3: ShortcutBinding.fnKey()
      default: nil
      }
      guard let chosen else { return }
      if let err = chosen.validate(other: other, isZh: isZh) {
        feedback.textColor = .systemRed
        feedback.stringValue = err
        return
      }
      candidate = chosen
      display.stringValue = chosen.label
      feedback.textColor = .systemGreen
      feedback.stringValue =
        isZh ? "已选择 \(chosen.label)（可用此键试按）" : "Selected \(chosen.label) — test press now"
    }
    recordBtn.target = helper
    recordBtn.action = #selector(Helper.recordClicked)
    presets.target = helper
    presets.action = #selector(Helper.presetChanged)

    let monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) {
      event in
      if recording {
        if event.type == .keyDown && event.keyCode == UInt16(kVK_Escape) {
          recording = false
          pendingSolo = nil
          recordBtn.title = isZh ? "开始录制" : "Record"
          feedback.textColor = .secondaryLabelColor
          feedback.stringValue = isZh ? "已取消录制" : "Recording cancelled"
          return nil
        }
        if event.type == .flagsChanged {
          if let solo = ShortcutBinding.fromSoloModifier(keyCode: event.keyCode) {
            if solo.soloPressed(in: event.modifierFlags) {
              pendingSolo = solo
            } else if let captured = pendingSolo, captured.key_code == event.keyCode {
              pendingSolo = nil
              recording = false
              recordBtn.title = isZh ? "开始录制" : "Record"
              if let err = captured.validate(other: other, isZh: isZh) {
                feedback.textColor = .systemRed
                feedback.stringValue = err
              } else {
                candidate = captured
                display.stringValue = captured.label
                feedback.textColor = .systemGreen
                feedback.stringValue =
                  isZh
                  ? "已捕获 \(captured.label) · 外部冲突未核验，请试按确认"
                  : "Captured \(captured.label) · Test press to confirm"
              }
            }
          }
          return nil
        }
        if event.type == .keyDown {
          pendingSolo = nil
          recording = false
          recordBtn.title = isZh ? "开始录制" : "Record"
          let parsed = ShortcutBinding.fromKeyDown(
            keyCode: event.keyCode, flags: event.modifierFlags,
            chars: event.charactersIgnoringModifiers)
          if let captured = parsed {
            if let err = captured.validate(other: other, isZh: isZh) {
              feedback.textColor = .systemRed
              feedback.stringValue = err
            } else {
              candidate = captured
              display.stringValue = captured.label
              feedback.textColor = .systemGreen
              feedback.stringValue =
                isZh
                ? "已捕获 \(captured.label) · 请试按确认"
                : "Captured \(captured.label) · Test press to confirm"
            }
          } else {
            feedback.textColor = .systemRed
            feedback.stringValue =
              isZh ? "不支持单独绑定普通字符键" : "Unmodified text keys cannot be bound."
          }
          return nil
        }
        return nil
      }

      // Not recording: live test press feedback without opening mic
      if let cand = candidate {
        if cand.kind == .soloModifier && event.type == .flagsChanged && event.keyCode == cand.key_code {
          let down = cand.soloPressed(in: event.modifierFlags)
          feedback.textColor = down ? .systemBlue : .systemGreen
          feedback.stringValue =
            down
            ? (isZh ? "试按：已按下 \(cand.label)" : "Test: Pressed \(cand.label)")
            : (isZh ? "试按：已松开 \(cand.label) ✓" : "Test: Released \(cand.label) ✓")
        } else if cand.kind != .soloModifier {
          if event.type == .keyDown && cand.matchesKeyDown(keyCode: event.keyCode, flags: event.modifierFlags) {
            feedback.textColor = .systemBlue
            feedback.stringValue = isZh ? "试按：已按下 \(cand.label)" : "Test: Pressed \(cand.label)"
            return nil
          } else if event.type == .keyUp && event.keyCode == cand.key_code {
            feedback.textColor = .systemGreen
            feedback.stringValue = isZh ? "试按：已松开 \(cand.label) ✓" : "Test: Released \(cand.label) ✓"
            return nil
          }
        }
      }
      return event
    }
    defer {
      if let monitor { NSEvent.removeMonitor(monitor) }
    }

    let response = withExtendedLifetime(helper) { alert.runModal() }
    if response == .alertFirstButtonReturn {
      return (true, candidate)
    } else if response == .alertSecondButtonReturn {
      return (true, nil)
    }
    return (false, current)
  }
}

// MARK: - C-ABI Entry Points

@_cdecl("chimein_setup_mac")
public func chimeinSetupMac(
  _ callback: @escaping ShellCallback, _ menuIconPath: UnsafePointer<CChar>, _ isZh: Bool
) {
  let iconPath = String(cString: menuIconPath)
  DispatchQueue.main.async {
    send = callback
    shellIsZh = isZh

    // Menu bar status item (Balanced Arch Chime template icon)
    let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    if let button = item.button {
      if !iconPath.isEmpty, let img = NSImage(contentsOfFile: iconPath) {
        img.size = NSSize(width: 18, height: 18)
        img.isTemplate = true
        button.image = img
      } else {
        button.title = "C"
      }
      button.toolTip = "ChimeIn"
    }
    let controller = MenuBarController()
    menuController = controller
    statusItem = item
    item.menu = controller.buildMenu(
      MenuStatePayload(
        is_zh: isZh, status_line: isZh ? "载入中…" : "Loading…", recording: false,
        failed_gen: nil, failed_preview: nil, failed_uncertain: nil,
        success_gen: nil, success_preview: nil))

    // Carbon Esc hotkey
    var escapeDown = EventTypeSpec(
      eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    InstallEventHandler(
      GetApplicationEventTarget(),
      { _, event, _ in
        guard let event else { return OSStatus(eventNotHandledErr) }
        var id = EventHotKeyID()
        GetEventParameter(
          event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
          nil, MemoryLayout<EventHotKeyID>.size, nil, &id)
        guard id.signature == escSignature && id.id == 2 else { return OSStatus(eventNotHandledErr) }
        emit(3)
        return noErr
      }, 1, &escapeDown, nil, nil)

    if ProcessInfo.processInfo.arguments.contains("--showcase")
      || ProcessInfo.processInfo.arguments.contains("--inline-demo")
    {
      return
    }

    globalFlags = NSEvent.addGlobalMonitorForEvents(matching: .flagsChanged) { event in
      guard !choosingKey else { return }
      activeHold?.flagsChanged(keyCode: event.keyCode, flags: event.modifierFlags)
      activeHandsFree?.flagsChanged(keyCode: event.keyCode, flags: event.modifierFlags)
    }
    globalKeys = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { event in
      guard !choosingKey else { return }
      activeHold?.keyDown(
        keyCode: event.keyCode, flags: event.modifierFlags, isRepeat: event.isARepeat)
      activeHandsFree?.keyDown(
        keyCode: event.keyCode, flags: event.modifierFlags, isRepeat: event.isARepeat)
    }
    globalKeyUp = NSEvent.addGlobalMonitorForEvents(matching: .keyUp) { event in
      guard !choosingKey else { return }
      activeHold?.keyUp(keyCode: event.keyCode)
    }
    if globalFlags == nil { emit(5) }

    localMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { e in
      if choosingKey { return e }
      if e.type == .flagsChanged {
        activeHold?.flagsChanged(keyCode: e.keyCode, flags: e.modifierFlags)
        activeHandsFree?.flagsChanged(keyCode: e.keyCode, flags: e.modifierFlags)
      } else if e.type == .keyDown {
        if e.keyCode == UInt16(kVK_Escape) {
          emit(3)
          return nil
        }
        activeHold?.keyDown(keyCode: e.keyCode, flags: e.modifierFlags, isRepeat: e.isARepeat)
        activeHandsFree?.keyDown(keyCode: e.keyCode, flags: e.modifierFlags, isRepeat: e.isARepeat)
      } else if e.type == .keyUp {
        activeHold?.keyUp(keyCode: e.keyCode)
      }
      return e
    }

    sleepObserver = NSWorkspace.shared.notificationCenter.addObserver(
      forName: NSWorkspace.willSleepNotification, object: nil, queue: .main
    ) { _ in emit(3) }

    lockObserver = DistributedNotificationCenter.default().addObserver(
      forName: Notification.Name("com.apple.screenIsLocked"), object: nil, queue: .main
    ) { _ in emit(15) }

    terminateObserver = NotificationCenter.default.addObserver(
      forName: NSApplication.willTerminateNotification, object: nil, queue: .main
    ) { _ in emit(15) }

    deviceDisconnectObserver = NotificationCenter.default.addObserver(
      forName: AVCaptureDevice.wasDisconnectedNotification, object: nil, queue: .main
    ) { _ in emit(16) }

    refreshDarkModeOnMain()
    appearanceObserver = NSApp.observe(\.effectiveAppearance, options: [.new]) { _, _ in
      DispatchQueue.main.async { refreshDarkModeOnMain() }
    }
  }
}

@_cdecl("chimein_apply_shortcuts")
public func chimeinApplyShortcuts(_ jsonPtr: UnsafePointer<CChar>) {
  let raw = String(cString: jsonPtr)
  DispatchQueue.main.async {
    guard let data = raw.data(using: .utf8),
      let pair = try? JSONDecoder().decode(ShortcutPair.self, from: data)
    else { return }
    installShortcuts(pair)
  }
}

@_cdecl("chimein_open_shortcut_recorder")
public func chimeinOpenShortcutRecorder(
  _ isHandsFree: Bool, _ isZh: Bool, _ currentPairJson: UnsafePointer<CChar>,
  _ onSave: @escaping RecorderCallback
) {
  let raw = String(cString: currentPairJson)
  DispatchQueue.main.async {
    activeHold?.reset()
    activeHandsFree?.reset()
    choosingKey = true
    defer { choosingKey = false }

    let pair =
      raw.data(using: .utf8).flatMap { try? JSONDecoder().decode(ShortcutPair.self, from: $0) }
      ?? currentPair
    let current = isHandsFree ? pair.hands_free : pair.hold
    let other = isHandsFree ? pair.hold : pair.hands_free
    let res = ShortcutRecorderPanel.run(
      isHandsFree: isHandsFree, isZh: isZh, current: current, other: other)
    guard res.saved else { return }
    let encoded: String
    if let b = res.binding, let data = try? JSONEncoder().encode(b),
      let str = String(data: data, encoding: .utf8)
    {
      encoded = str
    } else {
      encoded = ""
    }
    encoded.withCString { ptr in onSave(ptr) }
  }
}

@_cdecl("chimein_update_menu_state")
public func chimeinUpdateMenuState(_ jsonPtr: UnsafePointer<CChar>) {
  let raw = String(cString: jsonPtr)
  DispatchQueue.main.async {
    guard let data = raw.data(using: .utf8),
      let state = try? JSONDecoder().decode(MenuStatePayload.self, from: data),
      let controller = menuController
    else { return }
    shellIsZh = state.is_zh
    statusItem?.menu = controller.buildMenu(state)
  }
}

@_cdecl("chimein_mic_permission")
public func chimeinMicPermission() -> Int32 {
  switch AVCaptureDevice.authorizationStatus(for: .audio) {
  case .authorized: return 1
  case .notDetermined:
    DispatchQueue.main.async {
      AVCaptureDevice.requestAccess(for: .audio) { allowed in emit(allowed ? 6 : 7) }
    }
    return 0
  default: return -1
  }
}

@_cdecl("chimein_ax_trusted")
public func chimeinAxTrusted() -> Bool {
  AXIsProcessTrusted()
}

@_cdecl("chimein_open_system_settings")
public func chimeinOpenSystemSettings(_ pane: Int32) {
  DispatchQueue.main.async {
    let urlString: String
    switch pane {
    case 0: urlString = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
    case 1: urlString = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
    default: urlString = "x-apple.systempreferences:com.apple.Keyboard-Settings.extension"
    }
    if let url = URL(string: urlString) {
      NSWorkspace.shared.open(url)
    }
  }
}

struct MicDeviceInfo: Codable {
  let id: String
  let name: String
  let is_default: Bool
}

@_cdecl("chimein_list_microphones")
public func chimeinListMicrophones() -> UnsafeMutablePointer<CChar>? {
  let defaultID = AVCaptureDevice.default(for: .audio)?.uniqueID
  let discovery = AVCaptureDevice.DiscoverySession(
    deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified)
  let list = discovery.devices.map { dev in
    MicDeviceInfo(
      id: dev.uniqueID, name: dev.localizedName, is_default: dev.uniqueID == defaultID)
  }
  guard let data = try? JSONEncoder().encode(list),
    let str = String(data: data, encoding: .utf8)
  else { return strdup("[]") }
  return strdup(str)
}

@_cdecl("chimein_system_locale")
public func chimeinSystemLocale() -> UnsafeMutablePointer<CChar>? {
  let tag = Locale.preferredLanguages.first ?? "en"
  return strdup(tag)
}

@_cdecl("chimein_is_dark_mode")
public func chimeinIsDarkMode() -> Bool {
  darkModeLock.lock()
  let dark = cachedDarkMode
  darkModeLock.unlock()
  return dark
}

func writeTranscript(_ text: String, to pasteboard: NSPasteboard) -> Bool {
  guard !text.isEmpty else { return false }
  pasteboard.clearContents()
  return pasteboard.setString(text, forType: .string)
}

@_cdecl("chimein_copy_text")
public func chimeinCopyText(
  _ ptr: UnsafePointer<CChar>, _ slot: Int32, _ generation: UInt64,
  _ result: @escaping @convention(c) (Int32, UInt64, Bool) -> Void
) {
  let value = String(cString: ptr)
  DispatchQueue.main.async {
    result(slot, generation, writeTranscript(value, to: .general))
  }
}

@_cdecl("chimein_pointer_location")
public func chimeinPointerLocation(
  _ x: UnsafeMutablePointer<Float>, _ y: UnsafeMutablePointer<Float>
) -> Bool {
  guard let point = CGEvent(source: nil)?.location else { return false }
  x.pointee = Float(point.x)
  y.pointee = Float(point.y)
  return true
}

@_cdecl("chimein_show_main_window")
public func chimeinShowMainWindow() {
  DispatchQueue.main.async {
    // Only activate the app here; the real NSH "main" window is shown and focused
    // via Message::ShowMainWindow (`main_window().show(); main_window().focus()`),
    // avoiding the hidden blank NSH v2 host window.
    NSApp.activate(ignoringOtherApps: true)
  }
}

@_cdecl("chimein_free_string")
public func chimeinFreeString(_ ptr: UnsafeMutablePointer<CChar>?) {
  free(ptr)
}

// MARK: - macOS Keychain (BYOK API Keys — never written to JSON or logs)

private let keychainService = "com.chimein.macos.byok"

func keychainSet(account: String, secret: String) -> Bool {
  guard !account.isEmpty, let data = secret.data(using: .utf8) else { return false }
  let query: [String: Any] = [
    kSecClass as String: kSecClassGenericPassword,
    kSecAttrService as String: keychainService,
    kSecAttrAccount as String: account,
  ]
  SecItemDelete(query as CFDictionary)
  var add = query
  add[kSecValueData as String] = data
  add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlocked
  return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
}

func keychainGet(account: String) -> String? {
  guard !account.isEmpty else { return nil }
  let query: [String: Any] = [
    kSecClass as String: kSecClassGenericPassword,
    kSecAttrService as String: keychainService,
    kSecAttrAccount as String: account,
    kSecReturnData as String: true,
    kSecMatchLimit as String: kSecMatchLimitOne,
  ]
  var item: CFTypeRef?
  let status = SecItemCopyMatching(query as CFDictionary, &item)
  guard status == errSecSuccess, let data = item as? Data else { return nil }
  return String(data: data, encoding: .utf8)
}

func keychainDelete(account: String) -> Bool {
  guard !account.isEmpty else { return false }
  let query: [String: Any] = [
    kSecClass as String: kSecClassGenericPassword,
    kSecAttrService as String: keychainService,
    kSecAttrAccount as String: account,
  ]
  let status = SecItemDelete(query as CFDictionary)
  return status == errSecSuccess || status == errSecItemNotFound
}

@_cdecl("chimein_keychain_set")
public func chimeinKeychainSet(
  _ accountPtr: UnsafePointer<CChar>, _ secretPtr: UnsafePointer<CChar>
) -> Bool {
  keychainSet(account: String(cString: accountPtr), secret: String(cString: secretPtr))
}

@_cdecl("chimein_keychain_get")
public func chimeinKeychainGet(_ accountPtr: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
  guard let val = keychainGet(account: String(cString: accountPtr)) else { return nil }
  return strdup(val)
}

@_cdecl("chimein_keychain_has")
public func chimeinKeychainHas(_ accountPtr: UnsafePointer<CChar>) -> Bool {
  keychainGet(account: String(cString: accountPtr)) != nil
}

@_cdecl("chimein_keychain_delete")
public func chimeinKeychainDelete(_ accountPtr: UnsafePointer<CChar>) -> Bool {
  keychainDelete(account: String(cString: accountPtr))
}

// MARK: - Native Bilingual Connection Editor & Dictionary Editor Modals

private struct ConnectionEditorResult: Codable {
  let id: String
  let name: String
  let kind: String
  let base_url: String
  let model: String
}

private struct DictionaryEditorResult: Codable {
  let preferred: String
  let aliases: [String]
}

@_cdecl("chimein_open_connection_editor")
public func chimeinOpenConnectionEditor(
  _ isZh: Bool, _ existingJsonPtr: UnsafePointer<CChar>, _ onSave: @escaping RecorderCallback
) {
  let raw = String(cString: existingJsonPtr)
  DispatchQueue.main.async {
    let existing = raw.data(using: .utf8).flatMap {
      try? JSONDecoder().decode(ConnectionEditorResult.self, from: $0)
    }
    let alert = NSAlert()
    alert.messageText =
      existing != nil
      ? (isZh ? "编辑模型连接" : "Edit Model Connection")
      : (isZh ? "添加模型连接 (BYOK / 本地 LLM)" : "Add Connection (BYOK / Local LLM)")
    alert.informativeText =
      isZh
      ? "API Key 仅保存在本机 macOS 钥匙串中。保存或测试连接不会自动开启云端权限，需前往「隐私」按功能单独授权。"
      : "API keys are stored exclusively in macOS Keychain. Saving or testing a connection never enables cloud transmission—authorize features separately in Privacy."

    let container = NSView(frame: NSRect(x: 0, y: 0, width: 356, height: 176))
    func addLabel(_ title: String, y: CGFloat) {
      let l = NSTextField(labelWithString: title)
      l.frame = NSRect(x: 0, y: y, width: 92, height: 22)
      l.font = .systemFont(ofSize: 12, weight: .medium)
      container.addSubview(l)
    }

    addLabel(isZh ? "名称" : "Name", y: 146)
    let nameField = NSTextField(frame: NSRect(x: 96, y: 144, width: 256, height: 24))
    nameField.stringValue = existing?.name ?? "OpenAI / Custom"
    container.addSubview(nameField)

    addLabel(isZh ? "服务商协议" : "Provider", y: 112)
    let kindPopup = NSPopUpButton(frame: NSRect(x: 96, y: 110, width: 256, height: 26))
    kindPopup.addItems(withTitles: [
      isZh ? "OpenAI 兼容接口 (BYOK)" : "OpenAI-Compatible (BYOK)",
      "Anthropic Claude (BYOK)",
      isZh ? "本地 Ollama / LM Studio" : "Local Ollama / LM Studio",
    ])
    let initialKindIndex = switch existing?.kind {
    case "anthropic": 1
    case "local_ollama": 2
    default: 0
    }
    kindPopup.selectItem(at: initialKindIndex)
    container.addSubview(kindPopup)

    addLabel("Base URL", y: 78)
    let urlField = NSTextField(frame: NSRect(x: 96, y: 76, width: 256, height: 24))
    urlField.stringValue = existing?.base_url ?? "https://api.openai.com/v1"
    container.addSubview(urlField)

    addLabel(isZh ? "模型名" : "Model", y: 44)
    let modelField = NSTextField(frame: NSRect(x: 96, y: 42, width: 256, height: 24))
    modelField.stringValue = existing?.model ?? "gpt-4o-mini"
    container.addSubview(modelField)

    addLabel("API Key", y: 10)
    let keyField = NSSecureTextField(frame: NSRect(x: 96, y: 8, width: 256, height: 24))
    keyField.placeholderString =
      existing != nil
      ? (isZh ? "留空保持钥匙串中已有 Key" : "Leave blank to keep Keychain key")
      : (isZh ? "本地 Ollama 可留空" : "Optional for local Ollama")
    container.addSubview(keyField)

    alert.accessoryView = container
    alert.addButton(withTitle: isZh ? "保存" : "Save")
    alert.addButton(withTitle: isZh ? "取消" : "Cancel")
    guard alert.runModal() == .alertFirstButtonReturn else { return }

    let id = existing?.id ?? UUID().uuidString.lowercased()
    let kindStr = switch kindPopup.indexOfSelectedItem {
    case 1: "anthropic"
    case 2: "local_ollama"
    default: "open_ai_compatible"
    }
    let secret = keyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
    if !secret.isEmpty {
      _ = keychainSet(account: id, secret: secret)
    }

    let result = ConnectionEditorResult(
      id: id,
      name: nameField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines),
      kind: kindStr,
      base_url: urlField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines),
      model: modelField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
    )
    if let data = try? JSONEncoder().encode(result), let json = String(data: data, encoding: .utf8) {
      json.withCString { onSave($0) }
    }
  }
}

@_cdecl("chimein_open_dictionary_editor")
public func chimeinOpenDictionaryEditor(
  _ isZh: Bool, _ onSave: @escaping RecorderCallback
) {
  DispatchQueue.main.async {
    let alert = NSAlert()
    alert.messageText = isZh ? "添加个人词典词条" : "Add Personal Dictionary Entry"
    alert.informativeText =
      isZh
      ? "输入期望拼写（如 ChimeIn、NebulaGraph）及常见误识别别名（逗号分隔）。别名按词边界替换，不会误改更长的无关单词。"
      : "Enter preferred spelling (e.g., ChimeIn, NebulaGraph) and optional comma-separated aliases. Aliases match on word boundaries only."

    let container = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: 74))
    let l1 = NSTextField(labelWithString: isZh ? "首选拼写" : "Preferred")
    l1.frame = NSRect(x: 0, y: 44, width: 84, height: 22)
    container.addSubview(l1)
    let prefField = NSTextField(frame: NSRect(x: 88, y: 42, width: 248, height: 24))
    prefField.placeholderString = "ChimeIn"
    container.addSubview(prefField)

    let l2 = NSTextField(labelWithString: isZh ? "别名（可选）" : "Aliases")
    l2.frame = NSRect(x: 0, y: 10, width: 84, height: 22)
    container.addSubview(l2)
    let aliasField = NSTextField(frame: NSRect(x: 88, y: 8, width: 248, height: 24))
    aliasField.placeholderString = isZh ? "菜明, chime in" : "chime in, chime-in"
    container.addSubview(aliasField)

    alert.accessoryView = container
    alert.addButton(withTitle: isZh ? "添加" : "Add")
    alert.addButton(withTitle: isZh ? "取消" : "Cancel")
    guard alert.runModal() == .alertFirstButtonReturn else { return }

    let preferred = prefField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !preferred.isEmpty else { return }
    let aliases = aliasField.stringValue
      .split(whereSeparator: { $0 == "," || $0 == "，" })
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
      .filter { !$0.isEmpty }
    let res = DictionaryEditorResult(preferred: preferred, aliases: aliases)
    if let data = try? JSONEncoder().encode(res), let json = String(data: data, encoding: .utf8) {
      json.withCString { onSave($0) }
    }
  }
}
