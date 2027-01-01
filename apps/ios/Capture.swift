/// A single foreground recording. Its owner discards the whole instance on stop.
struct Capture {
    enum Event {
        case granted(active: Bool)
        case becameActive
        case lostFocus
        case background
        case interruption(began: Bool)
        case route(inputChanged: Bool)
        case reset
        case timeout
        case stop
    }

    enum Effect: Equatable {
        case none, wait, start, submit, focusLost, background, interrupted, routeChanged, reset, timedOut
    }

    private enum State { case requesting, waiting, running, closed }
    private var state = State.requesting

    mutating func handle(_ event: Event) -> Effect {
        let effect: Effect
        switch (state, event) {
        case (.closed, _): return .none
        case (_, .background): effect = .background
        case (.requesting, .granted(active: false)):
            state = .waiting
            return .wait
        case (.requesting, .granted(active: true)), (.waiting, .becameActive):
            state = .running
            return .start
        case (.waiting, .timeout), (.running, .timeout): effect = .timedOut
        case (.running, .lostFocus): effect = .focusLost
        case (.running, .interruption(began: true)): effect = .interrupted
        case (.running, .route(inputChanged: true)): effect = .routeChanged
        case (.running, .reset): effect = .reset
        case (.running, .stop): effect = .submit
        default: return .none
        }
        state = .closed
        return effect
    }
}
