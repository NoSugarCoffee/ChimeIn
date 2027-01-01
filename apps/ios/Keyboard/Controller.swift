import UIKit

final class Controller: UIInputViewController {
    private let strip = UIButton(type: .system)
    private let rows = UIStackView()
    private var shown: Candidate?
    private var document: UUID?
    private var pressed: (UUID, UUID)?
    private var timer: Timer?
    private var upper = false
    private var numbers = false
    private var chinese: Bool { Locale.preferredLanguages.first?.hasPrefix("zh") == true }
    private var safe: Bool {
        let proxy = textDocumentProxy
        let type = proxy.keyboardType ?? .default
        let sensitive: [UITextContentType] = [.password, .newPassword, .oneTimeCode, .creditCardNumber]
        return proxy.isSecureTextEntry != true && type != .phonePad && type != .namePhonePad &&
            !sensitive.contains(where: { proxy.textContentType == $0 })
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .secondarySystemBackground
        rows.axis = .vertical
        rows.spacing = 6
        rows.distribution = .fillEqually
        strip.titleLabel?.numberOfLines = 2
        strip.titleLabel?.lineBreakMode = .byTruncatingTail
        strip.titleLabel?.font = .systemFont(ofSize: 16, weight: .medium)
        strip.layer.cornerRadius = 14
        strip.backgroundColor = .tertiarySystemBackground
        strip.addTarget(self, action: #selector(arm), for: .touchDown)
        strip.addTarget(self, action: #selector(insert), for: .touchUpInside)
        strip.addTarget(self, action: #selector(cancel), for: [.touchCancel, .touchUpOutside])
        let layout = UIStackView(arrangedSubviews: [strip, rows])
        layout.axis = .vertical
        layout.spacing = 8
        layout.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(layout)
        let height = view.heightAnchor.constraint(equalToConstant: 268)
        height.priority = .defaultHigh
        NSLayoutConstraint.activate([
            height, strip.heightAnchor.constraint(equalToConstant: 54),
            layout.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 6),
            layout.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -6),
            layout.topAnchor.constraint(equalTo: view.topAnchor, constant: 6),
            layout.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -6)
        ])
        buildRows()
    }

    private func buildRows() {
        rows.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let lines = numbers ? ["1234567890", "-/:;()$&@", ".,?!'#+"] : ["qwertyuiop", "asdfghjkl", "zxcvbnm"]
        for (index, line) in lines.enumerated() {
            var keys = Array(upper ? line.uppercased() : line).map(String.init)
            if index == 2 { keys = [numbers ? "ABC" : "⇧"] + keys + ["⌫"] }
            addRow(keys)
        }
        addRow(["🌐", numbers ? "ABC" : "123", chinese ? "空格" : "Space", "，", "。", "↵"])
    }

    private func addRow(_ keys: [String]) {
        let row = UIStackView()
        row.spacing = 4
        row.distribution = .fillEqually
        for key in keys {
            let button = UIButton(type: .system)
            button.setTitle(key, for: .normal)
            button.titleLabel?.font = .systemFont(ofSize: key.count > 1 ? 14 : 19)
            button.layer.cornerRadius = 7
            button.backgroundColor = .systemBackground
            button.tintColor = .label
            if key == "🌐" {
                button.accessibilityLabel = chinese ? "切换键盘" : "Next keyboard"
                button.addTarget(self, action: #selector(handleInputModeList(from:with:)), for: .allTouchEvents)
            } else {
                button.addAction(UIAction { [weak self] _ in self?.type(key) }, for: .touchUpInside)
            }
            row.addArrangedSubview(button)
        }
        rows.addArrangedSubview(row)
    }

    private func type(_ key: String) {
        cancel()
        switch key {
        case "⇧": upper.toggle(); buildRows()
        case "123", "ABC": numbers.toggle(); upper = false; buildRows()
        case "⌫": textDocumentProxy.deleteBackward()
        case "Space", "空格": textDocumentProxy.insertText(" ")
        case "↵":
            if textDocumentProxy.returnKeyType == .default { textDocumentProxy.insertText("\n") }
        default: textDocumentProxy.insertText(key)
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        refresh()
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            self?.refresh()
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        timer?.invalidate()
        clear()
        super.viewWillDisappear(animated)
    }

    override func textWillChange(_ input: UITextInput?) { clear() }
    override func textDidChange(_ input: UITextInput?) { refresh() }
    override func selectionWillChange(_ input: UITextInput?) { cancel() }
    override func selectionDidChange(_ input: UITextInput?) { refresh() }

    private func clear() {
        cancel()
        shown = nil
        document = nil
        strip.isEnabled = false
        strip.setTitle(nil, for: .normal)
    }

    private func refresh() {
        guard isViewLoaded, view.window != nil, safe else { clear(); return }
        let field = textDocumentProxy.documentIdentifier
        do {
            guard let item = try Candidate.read() else {
                clear()
                strip.setTitle(chinese ? "在 ChimeIn 中点「提供给键盘」" : "Tap Share with keyboard in ChimeIn", for: .normal)
                return
            }
            if document != field || shown != item { cancel() }
            document = field
            shown = item
            strip.isEnabled = true
            let label = chinese ? "插入" : "Insert"
            strip.setTitle("\(label) · \(item.remaining)s  \(item.text)", for: .normal)
        } catch {
            clear()
            strip.setTitle(chinese ? "无法读取候选，请返回 ChimeIn 重试" : "Unavailable · Retry in ChimeIn", for: .normal)
        }
    }

    @objc private func arm() {
        guard let id = shown?.id, let document, document == textDocumentProxy.documentIdentifier, safe else { return }
        pressed = (id, document)
    }

    @objc private func cancel() { pressed = nil }

    @objc private func insert() {
        defer { refresh() }
        guard let item = shown, let (id, field) = pressed, id == item.id,
              field == textDocumentProxy.documentIdentifier, safe, view.window != nil else { return }
        clear()
        guard item.claim(), field == textDocumentProxy.documentIdentifier, safe else { return }
        textDocumentProxy.insertText(item.text)
    }
}
