import AVFAudio
import UIKit
import ActivityKit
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

    func pcm() -> [Float] {
        lock.lock()
        let audio = samples
        let sampleRate = rate
        lock.unlock()
        return convert(audio, rate: sampleRate)
    }

    func submit() {
        let data = pcm()
        data.withUnsafeBufferPointer { captured($0.baseAddress, $0.count) }
    }
}

private final class Take {
    let activity: Activity<Recording>?
    init(activity: Activity<Recording>? = nil) { self.activity = activity }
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
        if let activity {
            observe(UIApplication.protectedDataWillBecomeUnavailableNotification) { _ in .background }
            Task { @MainActor [weak self] in
                for await state in activity.activityStateUpdates {
                    if state != .active {
                        self?.handle(.background)
                        break
                    }
                }
            }
            handle(.granted(active: true))
            return
        }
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
        let effect = capture.handle(event)
        if let activity, effect != .none, effect != .start {
            close()
            if effect == .submit {
                finishWithCandidate(audio, activity)
            } else {
                end(activity, "Discarded")
            }
            return
        }
        switch effect {
        case .none: break
        case .wait: armDeadline()
        case .start:
            do { try start() }
            catch {
                close()
                if let activity { end(activity, "Open ChimeIn and retry") }
                else { capture_state(0) }
            }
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
                    if let activity = self.activity {
                        Task { await activity.update(ActivityContent(state: .init(status: "Listening"), staleDate: nil)) }
                    } else { capture_state(1) }
                }
            }
        }
        try engine.start()
        armDeadline()
        limit = Timer.scheduledTimer(withTimeInterval: 30, repeats: false) { [weak self] _ in
            self?.handle(self?.activity == nil ? .stop : .background)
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

private func convert(_ audio: [Float], rate: Double) -> [Float] {
    guard !audio.isEmpty,
          let source = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1),
          let target = AVAudioFormat(standardFormatWithSampleRate: 16000, channels: 1),
          let converter = AVAudioConverter(from: source, to: target),
          let input = AVAudioPCMBuffer(pcmFormat: source, frameCapacity: AVAudioFrameCount(audio.count)),
          let output = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: 480000) else {
        return []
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
    guard status != .error else { return [] }
    return Array(UnsafeBufferPointer(start: output.floatChannelData![0], count: Int(output.frameLength)))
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
private var finishing: String?

private enum ControlFailure: LocalizedError {
    case unavailable
    var errorDescription: String? { "Open ChimeIn, allow microphone access and enable Live Activities. Finish any current recording first." }
}

@MainActor func startControlRecording() async throws {
    guard current == nil, finishing == nil, UIApplication.shared.isProtectedDataAvailable,
          AVAudioApplication.shared.recordPermission == .granted,
          ActivityAuthorizationInfo().areActivitiesEnabled else { throw ControlFailure.unavailable }
    let activity = try Activity.request(attributes: Recording(),
        content: ActivityContent(state: .init(status: "Preparing"), staleDate: nil), pushType: nil)
    guard Candidate.revoke(), activity.activityState == .active else {
        end(activity, "Open ChimeIn and retry")
        throw ControlFailure.unavailable
    }
    let take = Take(activity: activity)
    current = take
    take.request()
}

@MainActor func finishControlRecording(_ id: String, share: Bool) {
    guard let take = current, let activity = take.activity, activity.id == id else { return }
    take.handle(share && activity.activityState == .active ? .stop : .background)
}

private func end(_ activity: Activity<Recording>, _ status: String) {
    Task { await activity.end(ActivityContent(state: .init(status: status), staleDate: nil),
                              dismissalPolicy: .after(Date().addingTimeInterval(5))) }
}

private func finishWithCandidate(_ audio: Audio, _ activity: Activity<Recording>) {
    finishing = activity.id
    let app = UIApplication.shared
    var task = UIBackgroundTaskIdentifier.invalid
    task = app.beginBackgroundTask(withName: "Local dictation") {
        guard finishing == activity.id else { return }
        finishing = nil
        end(activity, "Time expired · Retry in ChimeIn")
        app.endBackgroundTask(task)
    }
    guard task != .invalid else {
        finishing = nil
        end(activity, "Open ChimeIn and retry")
        return
    }
    Task { await activity.update(ActivityContent(state: .init(status: "Transcribing"), staleDate: nil)) }
    DispatchQueue.global(qos: .userInitiated).async {
        let pcm = audio.pcm()
        var bytes = [UInt8](repeating: 0, count: 4096)
        let length = recognize_for_keyboard(pcm, pcm.count, &bytes, 4096)
        let text = String(decoding: bytes.prefix(length), as: UTF8.self)
        DispatchQueue.main.async {
            guard finishing == activity.id else { return }
            finishing = nil
            let success = app.isProtectedDataAvailable && activity.activityState == .active &&
                !text.isEmpty && Candidate.publish(text)
            end(activity, success ? "Ready in keyboard · 90s" : "Open ChimeIn and retry")
            app.endBackgroundTask(task)
        }
    }
}

@_cdecl("begin_capture")
func beginCapture() {
    guard current == nil, finishing == nil else { capture_state(0); return }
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

@_cdecl("offer_candidate")
func offerCandidate(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard finishing == nil, current?.activity == nil else { return -1 }
    guard let bytes else { return Candidate.revoke() ? 0 : -1 }
    let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    return Candidate.publish(text) ? 90 : -1
}

@_cdecl("candidate_seconds")
func candidateSeconds() -> Int32 {
    do { return try Candidate.read()?.remaining ?? 0 }
    catch { return -1 }
}
