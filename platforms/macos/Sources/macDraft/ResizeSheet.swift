import MacDraftCore
import SwiftUI

/// Adds cells on each side of the map or takes them away (REQ-041).
@MainActor
struct ResizeSheet: View {
    @ObservedObject var model: MapModel
    @Environment(\.dismiss) private var dismiss

    @State private var top = 0
    @State private var bottom = 0
    @State private var left = 0
    @State private var right = 0
    @State private var problem: String?

    private static let limits = mapSizeLimits().map { Int($0) }
    private var least: Int { Self.limits.first ?? 8 }
    private var most: Int { Self.limits.last ?? 128 }

    private var width: Int { Int(model.info.width) + left + right }
    private var height: Int { Int(model.info.height) + top + bottom }
    private var isPossible: Bool { (least...most).contains(width) && (least...most).contains(height) }
    private var isChange: Bool { top != 0 || bottom != 0 || left != 0 || right != 0 }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Change Map Size").font(.headline)
            Form {
                LabeledContent("Current Size") {
                    Text(verbatim: "\(model.info.width) × \(model.info.height)")
                }
                side("Top", $top, other: bottom, along: Int(model.info.height))
                side("Bottom", $bottom, other: top, along: Int(model.info.height))
                side("Left", $left, other: right, along: Int(model.info.width))
                side("Right", $right, other: left, along: Int(model.info.width))
                LabeledContent("New Size") {
                    Text(verbatim: "\(width) × \(height)")
                        .foregroundStyle(isPossible ? .primary : Color.red)
                }
            }
            Text(
                "Cells are added on each side, negative numbers take them away; the map stays between \(Int(least)) and \(Int(most)) cells wide and high. Elements move along and are kept even outside of the map, while floors, terrain, caves and materials that are taken away are lost. The change cannot be undone; Revert to Saved brings the saved map back."
            )
            .font(.caption).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            if let problem {
                Text(verbatim: problem).font(.caption).foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Change Size") {
                    problem = model.resize(top: top, bottom: bottom, left: left, right: right)
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!isPossible || !isChange)
            }
        }
        .padding(20)
        .frame(width: 420)
    }

    /// Cells for one side; the other side of the same direction limits it, as in the original.
    private func side(
        _ name: LocalizedStringKey, _ value: Binding<Int>, other: Int, along: Int
    ) -> some View {
        let range = (least - along - other)...(most - along - other)
        return LabeledContent(name) {
            Stepper(value: value, in: range) {
                TextField(name, value: value, format: .number)
                    .labelsHidden()
                    .multilineTextAlignment(.trailing)
                    .frame(width: 60)
            }
        }
    }
}
