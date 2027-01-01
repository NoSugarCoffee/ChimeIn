import ActivityKit
import AppIntents

struct Recording: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        let status: String
        let listening: Bool
    }
}

struct StartDictation: AudioRecordingIntent, LiveActivityIntent {
    static let title: LocalizedStringResource = "Record for ChimeIn Keyboard"
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresLocalDeviceAuthentication

    @MainActor func perform() async throws -> some IntentResult {
        #if !WIDGET
        try await startControlRecording()
        #endif
        return .result()
    }
}

struct FinishDictation: AudioRecordingIntent, LiveActivityIntent {
    static let title: LocalizedStringResource = "Finish ChimeIn recording"
    static let isDiscoverable = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresLocalDeviceAuthentication
    @Parameter(title: "Recording") var recording: String
    @Parameter(title: "Share with keyboard") var share: Bool

    init() {}
    init(_ id: String, share: Bool) {
        recording = id
        self.share = share
    }

    @MainActor func perform() async throws -> some IntentResult {
        #if !WIDGET
        control_finish(recording, share)
        #endif
        return .result()
    }
}
