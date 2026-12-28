import AppKit
import MacDraftCore
import SwiftUI
import UniformTypeIdentifiers

/// The picture over the map to draw after (REQ-040). It belongs to the window: the map does not
/// change because of it, and exports never show it.
@MainActor
struct TraceControls: View {
    @ObservedObject var model: MapModel
    /// The value of a slider while it moves.
    @State private var scale: Double?
    @State private var opacity: Double?

    private var trace: TraceInfo { model.trace }

    var body: some View {
        Form {
            Section {
                if let file = trace.file {
                    LabeledContent("Image") {
                        Text(verbatim: URL(fileURLWithPath: file).lastPathComponent)
                            .lineLimit(1).truncationMode(.middle)
                            .help(file)
                    }
                }
                HStack {
                    Button(trace.file == nil ? "Choose Image…" : "Other Image…") { choose() }
                    if trace.file != nil {
                        Button("Center") { model.session.centerTrace() }
                        Button("Remove") { model.session.removeTrace() }
                    }
                    if trace.isLoading {
                        ProgressView().controlSize(.small)
                    }
                }
                if let problem = trace.problem {
                    Text(verbatim: problem)
                        .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }
            if trace.file != nil {
                Section {
                    Toggle(
                        "Show Trace Image",
                        isOn: Binding(
                            get: { trace.visible },
                            set: { model.session.setTraceVisible(visible: $0) }))
                    LabeledContent("Scale") {
                        // Logarithmic, so that small images can be scaled as finely as large ones.
                        Slider(
                            value: Binding(
                                get: { log10(scale ?? trace.scale) },
                                set: { value in
                                    scale = pow(10, value)
                                    model.session.setTraceScale(scale: pow(10, value))
                                }),
                            in: -1...1,
                            onEditingChanged: { editing in
                                if !editing { scale = nil }
                            })
                        Text(verbatim: String(format: "%.2f", scale ?? trace.scale))
                            .monospacedDigit().frame(width: 40, alignment: .trailing)
                    }
                    LabeledContent("Opacity") {
                        Slider(
                            value: Binding(
                                get: { opacity ?? trace.opacity },
                                set: { value in
                                    opacity = value
                                    model.session.setTraceOpacity(opacity: value)
                                }),
                            in: 0.01...1,
                            onEditingChanged: { editing in
                                if !editing { opacity = nil }
                            })
                        Text(verbatim: "\(Int(((opacity ?? trace.opacity) * 100).rounded())) %")
                            .monospacedDigit().frame(width: 40, alignment: .trailing)
                    }
                }
            }
            Text(
                "Drag the image on the map to move it; Control and the mouse wheel change its size. T shows or hides it. It is kept with this map in macDraft, never written into the map and never exported."
            )
            .font(.caption).foregroundStyle(.secondary)
        }
        .formStyle(.grouped)
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = [.png, .jpeg]
        if panel.runModal() == .OK, let url = panel.url {
            model.session.setTraceFile(file: url.path)
        }
    }
}
