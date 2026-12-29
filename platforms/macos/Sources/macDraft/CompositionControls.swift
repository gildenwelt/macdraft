import MacDraftCore
import SwiftUI

/// Chooses a level below the current one and the colours of the picture (REQ-006, REQ-007, REQ-010).
/// Used for the window and for the export, inside a form.
@MainActor
struct CompositionControls: View {
    let model: MapModel
    let level: UInt32?
    @Binding var below: UInt32?
    /// Whether `below` is chosen here. Otherwise several levels have one each.
    var choosesBelow = true
    /// Whether there is any level underneath.
    var hasBelow: Bool
    @Binding var composition: Composition

    var body: some View {
        if choosesBelow && model.info.levels.count > 1 {
            Picker("Level underneath", selection: $below) {
                Text("None").tag(UInt32?.none)
                ForEach(model.info.levels.filter { $0.index != level }, id: \.index) { level in
                    Text(model.title(of: level)).tag(Optional(level.index))
                }
            }
        }
        if hasBelow {
            slider("Brightness underneath", $composition.brightness)
            slider("Blur underneath", $composition.blur)
            slider("Opacity of this level", $composition.opacity)
            Toggle("Light underneath", isOn: $composition.lightBelow)
        }
        Toggle("Light on this level", isOn: $composition.light)
        Picker("Camera filter", selection: $composition.filter) {
            Text("No filter").tag(ColorFilter.none)
            Text("Printer-friendly").tag(ColorFilter.printer)
            Text("Sepia").tag(ColorFilter.sepia)
        }
    }

    private func slider(_ title: LocalizedStringKey, _ value: Binding<Double>) -> some View {
        LabeledContent(title) {
            HStack {
                Slider(value: value, in: 0...1)
                    .labelsHidden()
                    .frame(minWidth: 120)
                Text(value.wrappedValue, format: .percent.precision(.fractionLength(0)))
                    .monospacedDigit()
                    .frame(width: 44, alignment: .trailing)
            }
        }
    }
}
