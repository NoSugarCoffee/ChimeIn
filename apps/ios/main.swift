import AVFAudio
import UIKit
import UniformTypeIdentifiers

@_cdecl("copy_local")
func copyLocal(_ bytes: UnsafePointer<UInt8>, _ count: Int) {
    let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    #if targetEnvironment(simulator)
    if fixtureMode {
        let board = UIPasteboard.withUniqueName()
        board.setItems([[UTType.utf8PlainText.identifier: text]], options: [.localOnly: true])
        print("Fixture pasteboard matches editor: \(board.string == text)")
        return
    }
    #endif
    UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: text]], options: [.localOnly: true])
}

private struct InputRoute: Equatable {
    let inputs: [String]
    let rate: Double
    let channels: Int

    init(_ session: AVAudioSession) {
        inputs = session.currentRoute.inputs.map(\.uid)
        rate = session.sampleRate
        channels = session.inputNumberOfChannels
    }
}

private final class Audio {
    private let lock = NSLock()
    private var samples = [Float]()
    private var rate = 0.0

    func append(_ buffer: AVAudioPCMBuffer) -> Bool {
        guard let channels = buffer.floatChannelData, buffer.frameLength > 0 else { return false }
        lock.lock()
        defer { lock.unlock() }
        let first = samples.isEmpty
        if first {
            rate = buffer.format.sampleRate
            samples.reserveCapacity(Int(rate * 30))
        }
        let frames = min(Int(buffer.frameLength), Int(rate * 30) - samples.count)
        guard frames > 0, rate == buffer.format.sampleRate else { return false }
        let count = Int(buffer.format.channelCount)
        if count == 1 {
            samples.append(contentsOf: UnsafeBufferPointer(start: channels[0], count: frames))
        } else {
            for frame in 0..<frames {
                var mono: Float = 0
                for channel in 0..<count {
                    mono += channels[channel][frame * buffer.stride]
                }
                samples.append(mono / Float(count))
            }
        }
        return first
    }

    func submit() {
        lock.lock()
        let audio = samples
        let sampleRate = rate
        lock.unlock()
        convert(audio, rate: sampleRate)
    }
}

private final class Take {
    private var capture = Capture()
    private var engine: AVAudioEngine?
    private var activated = false
    private var deadline: Timer?
    private var limit: Timer?
    private var observers = [NSObjectProtocol]()
    private let audio = Audio()

    private func observe(_ name: Notification.Name, _ event: @escaping (Notification) -> Capture.Event) {
        observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
            [weak self] note in
            guard let self, current === self else { return }
            self.handle(event(note))
        })
    }

    func request() {
        observe(UIApplication.didEnterBackgroundNotification) { _ in .background }
        observe(UIApplication.willResignActiveNotification) { _ in .lostFocus }
        observe(UIApplication.didBecomeActiveNotification) { _ in .becameActive }
        AVAudioApplication.requestRecordPermission { [weak self] granted in
            DispatchQueue.main.async {
                guard let self, current === self else { return }
                guard granted else { self.close(); capture_state(2); return }
                let state = UIApplication.shared.applicationState
                self.handle(state == .background ? .background : .granted(active: state == .active))
            }
        }
    }

    private func armDeadline() {
        deadline?.invalidate()
        deadline = Timer.scheduledTimer(withTimeInterval: 4, repeats: false) { [weak self] _ in
            self?.handle(.timeout)
        }
    }

    func handle(_ event: Capture.Event) {
        guard current === self else { return }
        switch capture.handle(event) {
        case .none: break
        case .wait: armDeadline()
        case .start:
            do { try start() }
            catch { close(); capture_state(0) }
        case .submit:
            close()
            DispatchQueue.global(qos: .userInitiated).async { [audio] in audio.submit() }
        case .focusLost: close(); capture_state(3)
        case .background: close(); capture_state(4)
        case .interrupted: close(); capture_state(5)
        case .routeChanged: close(); capture_state(6)
        case .reset: close(); capture_state(7)
        case .timedOut: close(); capture_state(8)
        }
    }

    private func start() throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .default)
        try session.setActive(true)
        activated = true
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
              format.commonFormat == .pcmFormatFloat32 else { throw CocoaError(.featureUnsupported) }
        self.engine = engine
        let original = InputRoute(session)
        observe(AVAudioSession.routeChangeNotification) { _ in
            .route(inputChanged: original != InputRoute(session))
        }
        observe(AVAudioSession.interruptionNotification) { note in
            let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            return .interruption(began: kind != AVAudioSession.InterruptionType.ended.rawValue)
        }
        observe(AVAudioSession.mediaServicesWereResetNotification) { _ in .reset }
        input.installTap(onBus: 0, bufferSize: 1024, format: nil) { [weak self] buffer, _ in
            if self?.audio.append(buffer) == true {
                DispatchQueue.main.async { [weak self] in
                    guard let self, current === self else { return }
                    self.deadline?.invalidate()
                    capture_state(1)
                }
            }
        }
        try engine.start()
        armDeadline()
        limit = Timer.scheduledTimer(withTimeInterval: 30, repeats: false) { [weak self] _ in
            self?.handle(.stop)
        }
    }

    private func close() {
        current = nil
        deadline?.invalidate()
        limit?.invalidate()
        observers.forEach(NotificationCenter.default.removeObserver)
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        if activated {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }
}

private func convert(_ audio: [Float], rate: Double) {
    guard !audio.isEmpty,
          let source = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1),
          let target = AVAudioFormat(standardFormatWithSampleRate: 16000, channels: 1),
          let converter = AVAudioConverter(from: source, to: target),
          let input = AVAudioPCMBuffer(pcmFormat: source, frameCapacity: AVAudioFrameCount(audio.count)),
          let output = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: 480000) else {
        captured(nil, 0)
        return
    }
    input.frameLength = input.frameCapacity
    input.floatChannelData![0].update(from: audio, count: audio.count)
    var sent = false
    var error: NSError?
    let status = converter.convert(to: output, error: &error) { _, state in
        if sent {
            state.pointee = .endOfStream
            return nil
        }
        sent = true
        state.pointee = .haveData
        return input
    }
    if status == .error { captured(nil, 0) }
    else { captured(output.floatChannelData![0], Int(output.frameLength)) }
}

@_cdecl("read_sample")
func readSample(_ index: Int32) {
    let name = index == 0 ? "Chinese" : "Mixed"
    guard let url = Bundle.main.url(forResource: name, withExtension: "aiff"),
          let file = try? AVAudioFile(forReading: url),
          let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length)),
          (try? file.read(into: buffer)) != nil else {
        captured(nil, 0)
        return
    }
    let audio = Audio()
    _ = audio.append(buffer)
    audio.submit()
}

#if targetEnvironment(simulator)
private let fixtureMode = CommandLine.arguments.contains("--fixture-input")
private var fixture: Int32 = 0
#endif

private var current: Take?

@_cdecl("begin_capture")
func beginCapture() {
    #if targetEnvironment(simulator)
    if fixtureMode {
        capture_state(1)
        return
    }
    #endif
    let take = Take()
    current = take
    take.request()
}

@_cdecl("stop_capture")
func stopCapture() {
    #if targetEnvironment(simulator)
    if fixtureMode {
        readSample(fixture)
        fixture = 1 - fixture
        return
    }
    #endif
    current?.handle(.stop)
}

launch_chimein()
