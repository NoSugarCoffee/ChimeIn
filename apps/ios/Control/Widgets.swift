import WidgetKit
import SwiftUI
import ActivityKit

struct DictationControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.chimein.ios.record") {
            ControlWidgetButton(action: StartDictation()) {
                Label("Record for keyboard", systemImage: "mic")
            }
        }
        .displayName(LocalizedStringResource("ChimeIn", defaultValue: "ChimeIn"))
        .description("Record up to 30s. Stop and share from the Live Activity.")
    }
}

struct RecordingView: View {
    let context: ActivityViewContext<Recording>
    var body: some View {
        VStack {
            Text("ChimeIn · " + context.state.status)
            if context.state.listening {
                HStack {
                    Button("Discard", intent: FinishDictation(context.activityID, share: false))
                    Button("Stop & share · 90s", intent: FinishDictation(context.activityID, share: true))
                        .tint(.blue)
                }.buttonStyle(.bordered)
            }
        }.padding(8)
    }
}

struct RecordingWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: Recording.self) { context in
            RecordingView(context: context)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.center) { RecordingView(context: context) }
            } compactLeading: { Image(systemName: "waveform") }
              compactTrailing: { Text("CI") }
              minimal: { Image(systemName: "waveform") }
        }
    }
}

@main
struct Controls: WidgetBundle {
    var body: some Widget {
        DictationControl()
        RecordingWidget()
    }
}
