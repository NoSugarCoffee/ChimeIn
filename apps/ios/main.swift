import ActivityKit
import Foundation

private enum ControlFailure: LocalizedError {
    case unavailable
    var errorDescription: String? { "Open ChimeIn, allow microphone access and enable Live Activities. Finish any current recording first." }
}

@MainActor func startControlRecording() async throws {
    guard control_available(), ActivityAuthorizationInfo().areActivitiesEnabled else {
        throw ControlFailure.unavailable
    }
    let activity = try Activity.request(attributes: Recording(),
        content: ActivityContent(state: .init(status: "Preparing", listening: false), staleDate: nil), pushType: nil)
    guard control_start(activity.id, activity.activityState == .active) else {
        await activity.end(nil, dismissalPolicy: .immediate)
        throw ControlFailure.unavailable
    }
    Task { @MainActor in
        for await state in activity.activityStateUpdates where state != .active {
            control_finish(activity.id, false)
            break
        }
    }
}

@_cdecl("activity_active")
func active(_ id: UnsafePointer<CChar>) -> Bool {
    Activity<Recording>.activities.contains { $0.id == String(cString: id) && $0.activityState == .active }
}

@_cdecl("activity_status")
func status(_ id: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>, _ listening: Bool, _ end: Bool) {
    guard let activity = Activity<Recording>.activities.first(where: { $0.id == String(cString: id) }) else { return }
    let content = ActivityContent(state: Recording.ContentState(status: String(cString: text), listening: listening),
                                  staleDate: nil)
    Task { @MainActor in
        if end {
            await activity.end(content, dismissalPolicy: .after(Date().addingTimeInterval(5)))
        } else {
            await activity.update(content)
        }
    }
}

launch_chimein()
