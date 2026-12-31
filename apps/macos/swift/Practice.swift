import AppKit

final class PracticeField: NSTextView, TextTarget {
  var interrupt: (() -> Void)?
  var selection: NSRange { selectedRange() }
  var marked: NSRange { markedRange() }
  var stillFocused: Bool { window?.firstResponder === self }

  func read(_ range: NSRange) -> String? {
    let text = string as NSString
    guard NSMaxRange(range) <= text.length else { return nil }
    return text.substring(with: range)
  }

  func replaceMarked(_ text: String, previous: NSRange) {
    setMarkedText(
      text, selectedRange: NSRange(location: text.utf16.count, length: 0),
      replacementRange: previous)
    if text.isEmpty {
      if hasMarkedText() { unmarkText() }
      setSelectedRange(NSRange(location: previous.location, length: 0))
    }
  }

  func commit(_ text: String, previous: NSRange) { insertText(text, replacementRange: previous) }

  override func keyDown(with event: NSEvent) {
    let wasActive = interrupt != nil
    interrupt?()
    if !wasActive || event.keyCode != 53 { super.keyDown(with: event) }
  }

  override func mouseDown(with event: NSEvent) {
    interrupt?()
    super.mouseDown(with: event)
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if event.modifierFlags.contains(.command) { interrupt?() }
    return super.performKeyEquivalent(with: event)
  }
}

final class Practice: NSObject, NSWindowDelegate {
  let window = NSWindow(
    contentRect: NSMakeRect(0, 0, 640, 300), styleMask: [.titled, .closable, .resizable],
    backing: .buffered, defer: false)
  let field = PracticeField(frame: NSMakeRect(0, 0, 580, 177))
  let status = NSTextField(labelWithString: "")
  private let title = NSTextField(labelWithString: "")
  private let sampleBtn = NSButton(title: "", target: nil, action: nil)
  private let doneBtn = NSButton(title: "", target: nil, action: nil)
  private let cancelBtn = NSButton(title: "", target: nil, action: nil)
  var isZh = false

  static let initialZh = "大家早上好，\n\n辛苦大家了。"
  static let initialEn = "Hi team,\n\nThanks everyone."
  static let initial = initialZh

  override init() {
    super.init()
    window.isReleasedWhenClosed = false
    window.minSize = NSMakeSize(580, 300)
    window.delegate = self
    let root = window.contentView!

    title.frame = NSMakeRect(23, 245, 220, 32)
    title.font = .systemFont(ofSize: 18, weight: .semibold)
    title.autoresizingMask = [.minYMargin]
    root.addSubview(title)

    sampleBtn.target = self
    sampleBtn.action = #selector(playSample)
    sampleBtn.bezelStyle = .rounded
    sampleBtn.frame = NSMakeRect(256, 244, 130, 32)
    sampleBtn.autoresizingMask = [.minXMargin, .minYMargin]
    root.addSubview(sampleBtn)

    doneBtn.target = self
    doneBtn.action = #selector(doneInput)
    doneBtn.bezelStyle = .rounded
    doneBtn.frame = NSMakeRect(392, 244, 120, 32)
    doneBtn.autoresizingMask = [.minXMargin, .minYMargin]
    root.addSubview(doneBtn)

    cancelBtn.target = self
    cancelBtn.action = #selector(cancelInput)
    cancelBtn.bezelStyle = .rounded
    cancelBtn.frame = NSMakeRect(518, 244, 98, 32)
    cancelBtn.autoresizingMask = [.minXMargin, .minYMargin]
    root.addSubview(cancelBtn)

    let clip = NSScrollView(frame: NSMakeRect(21, 52, 598, 178))
    clip.hasVerticalScroller = true
    clip.autohidesScrollers = true
    clip.scrollerStyle = .overlay
    clip.wantsLayer = true
    clip.layer?.cornerRadius = 12
    clip.layer?.borderWidth = 1
    clip.layer?.borderColor = NSColor.separatorColor.cgColor
    clip.autoresizingMask = [.width, .height]

    let para = NSMutableParagraphStyle()
    para.lineSpacing = 4
    para.paragraphSpacing = 6
    field.textContainerInset = NSSize(width: 14, height: 15)
    field.isRichText = false
    field.defaultParagraphStyle = para
    field.isVerticallyResizable = true
    field.isHorizontallyResizable = false
    field.autoresizingMask = [.width]
    field.textContainer?.widthTracksTextView = true
    field.isAutomaticTextReplacementEnabled = false
    field.isAutomaticSpellingCorrectionEnabled = false
    field.isContinuousSpellCheckingEnabled = false
    field.allowsUndo = true
    field.string = Self.initialZh
    field.font = .systemFont(ofSize: 18)
    field.textColor = .textColor
    field.markedTextAttributes = [
      .font: NSFont.systemFont(ofSize: 18),
      .underlineStyle: NSUnderlineStyle.single.rawValue,
      .foregroundColor: NSColor.secondaryLabelColor,
      .paragraphStyle: para,
    ]
    let inset = "大家早上好，\n".utf16.count
    field.setSelectedRange(NSRange(location: inset, length: 0))
    clip.documentView = field
    root.addSubview(clip)

    status.frame = NSMakeRect(23, 14, 594, 24)
    status.font = .systemFont(ofSize: 13)
    status.textColor = .secondaryLabelColor
    status.autoresizingMask = [.width]
    root.addSubview(status)
    window.center()
    applyLocale(zh: false)
  }

  func applyLocale(zh: Bool) {
    isZh = zh
    window.title = zh ? "ChimeIn · 听写练习" : "ChimeIn · Practice"
    title.stringValue = zh ? "本地听写练习" : "Local Practice"
    sampleBtn.title = zh ? "样音试听" : "Try Sample"
    doneBtn.title = zh ? "结束并定稿" : "Finish"
    cancelBtn.title = zh ? "取消" : "Cancel"
  }

  func present(visible: Bool, zh: Bool = false) {
    applyLocale(zh: zh)
    if visible {
      window.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
    } else {
      window.orderFrontRegardless()
    }
    window.makeFirstResponder(field)
    let shortcut = currentHoldLabel(zh: zh)
    status.stringValue =
      zh
      ? "将光标放进文本框，点击「样音试听」或使用 \(shortcut) 开始练习。"
      : "Place the caret in the field, click Try Sample, or use \(shortcut)."
  }

  @objc func playSample() {
    guard field.interrupt == nil else { return }
    window.makeFirstResponder(field)
    practiceSample()
  }

  @objc func doneInput() { if field.interrupt != nil { finishPractice() } }
  @objc func cancelInput() { field.interrupt?() }
  func windowWillClose(_ notification: Notification) { field.interrupt?() }
  func windowDidResignKey(_ notification: Notification) { field.interrupt?() }
  func windowWillMiniaturize(_ notification: Notification) { field.interrupt?() }
}
