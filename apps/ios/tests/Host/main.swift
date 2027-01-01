import UIKit

final class Host: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    func application(_ application: UIApplication,
                     shouldAllowExtensionPointIdentifier point: UIApplication.ExtensionPointIdentifier) -> Bool {
        point != .keyboard || !CommandLine.arguments.contains("--reject-keyboards")
    }

    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        let controller = UIViewController()
        let stack = UIStackView()
        stack.axis = .vertical
        stack.spacing = 20
        stack.frame = CGRect(x: 20, y: 100, width: window.bounds.width - 40, height: 280)
        stack.distribution = .fillEqually
        for name in ["First", "Second", "Secure"] {
            let field = UITextField()
            field.borderStyle = .roundedRect
            field.placeholder = name
            field.accessibilityIdentifier = name
            field.isSecureTextEntry = name == "Secure"
            field.autocorrectionType = .no
            stack.addArrangedSubview(field)
        }
        let editor = UITextView()
        editor.accessibilityIdentifier = "Multiline"
        editor.backgroundColor = .secondarySystemBackground
        editor.font = .preferredFont(forTextStyle: .body)
        stack.addArrangedSubview(editor)
        controller.view.backgroundColor = .systemBackground
        controller.view.addSubview(stack)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        return true
    }
}
if CommandLine.arguments.contains("--check-candidates") {
    precondition(Bundle.main.object(forInfoDictionaryKey: "CandidateGroup") as? String == "SIMCHIMEIN.com.chimein.fixture")
    precondition(Candidate.publish("第一句"))
    let first = try Candidate.read()!
    precondition(Candidate.publish("请 Lisa 确认 API。"))
    precondition(!first.claim())
    let current = try Candidate.read()!
    let lock = NSLock()
    var winners = 0
    DispatchQueue.concurrentPerform(iterations: 12) { _ in
        if current.claim() {
            lock.lock()
            winners += 1
            lock.unlock()
        }
    }
    precondition(winners == 1)
    precondition(Candidate.publish("第三句"))
    let revoked = try Candidate.read()!
    precondition(Candidate.revoke())
    precondition(!revoked.claim())
    precondition(!Candidate.publish("send\n"))
    let empty = try Candidate.read()
    precondition(empty == nil)
    print("PASS replacement, 1 of 12 concurrent claims, revocation and return rejection")
    exit(0)
}

UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(Host.self))
