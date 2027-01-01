func check(_ steps: [(Capture.Event, Capture.Effect)], line: Int = #line) {
    var take = Capture()
    for (event, expected) in steps {
        let actual = take.handle(event)
        precondition(actual == expected, "line \(line) \(event) gave \(actual), expected \(expected)")
    }
}

check([(.lostFocus, .none), (.granted(active: false), .wait), (.becameActive, .start),
       (.becameActive, .none), (.route(inputChanged: false), .none),
       (.interruption(began: false), .none), (.stop, .submit), (.stop, .none),
       (.interruption(began: true), .none), (.route(inputChanged: true), .none)])
check([(.granted(active: false), .wait), (.background, .background), (.becameActive, .none)])
check([(.background, .background), (.granted(active: true), .none)])
check([(.granted(active: false), .wait), (.timeout, .timedOut), (.becameActive, .none)])
check([(.becameActive, .none), (.granted(active: true), .start), (.stop, .submit)])
let cancellations: [(Capture.Event, Capture.Effect)] = [
    (.lostFocus, .focusLost), (.background, .background), (.interruption(began: true), .interrupted),
    (.route(inputChanged: true), .routeChanged), (.reset, .reset), (.timeout, .timedOut)
]
for cancellation in cancellations {
    check([(.granted(active: true), .start), cancellation, (.stop, .none), (.becameActive, .none)])
}
print("11 capture sequences passed")
