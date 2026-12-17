import MacDraftCore
import SwiftUI

/// Shows and changes the chosen objects (REQ-018).
@MainActor
struct SelectionInspector: View {
    @ObservedObject var model: MapModel

    private var selection: ChosenObjects { model.selection }

    var body: some View {
        if selection.count == 0 {
            ContentUnavailableView(
                "No object selected", systemImage: "cursorarrow",
                description: Text("Click an object on the map, or drag a frame around several."))
        } else {
            Form {
                Section {
                    if let texture = selection.texture {
                        Text(verbatim: texture.split(separator: "/").last.map(String.init) ?? "")
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .help(Text(verbatim: texture))
                    } else {
                        Text("\(Int(selection.count)) objects selected")
                    }
                }
                if let column = selection.column, let row = selection.row {
                    Section {
                        number("Column", column, digits: 3) { value in
                            place(at: CellPosition(column: value, row: row))
                        }
                        number("Row", row, digits: 3) { value in
                            place(at: CellPosition(column: column, row: value))
                        }
                        if let rotation = selection.rotation {
                            number("Angle in degrees", rotation, digits: 1) { value in
                                place(rotation: value)
                            }
                        }
                        if let scale = selection.scale {
                            number("Size in percent", scale * 100, digits: 1) { value in
                                place(scale: value / 100)
                            }
                        }
                    }
                }
                Section {
                    Picker("Layer", selection: layer) {
                        if selection.layer == nil {
                            Text("Various").tag(Int32?.none)
                        }
                        ForEach(model.layers, id: \.number) { layer in
                            Text(verbatim: title(of: layer)).tag(Optional(layer.number))
                        }
                    }
                    Toggle("Shadow", isOn: shadow)
                    HStack {
                        Button("Bring to Front") { model.edit { $0.bringToFront() } }
                        Button("Send to Back") { model.edit { $0.sendToBack() } }
                    }
                }
                Section {
                    HStack {
                        Button("Mirror") { model.edit { $0.mirrorChosen() } }
                        Button("Duplicate") { model.edit { $0.duplicateChosen() } }
                        Button("Delete", role: .destructive) { model.edit { $0.deleteChosen() } }
                    }
                }
            }
            .formStyle(.grouped)
        }
    }

    private var layer: Binding<Int32?> {
        Binding(
            get: { selection.layer },
            set: { layer in
                if let layer {
                    model.edit { $0.setLayer(layer: layer) }
                }
            })
    }

    private var shadow: Binding<Bool> {
        Binding(
            get: { selection.shadow ?? false },
            set: { shadow in model.edit { $0.setShadow(shadow: shadow) } })
    }

    private func title(of layer: LayerName) -> String {
        layer.name.isEmpty ? "\(layer.number)" : "\(layer.name) (\(layer.number))"
    }

    private func place(
        at position: CellPosition? = nil, rotation: Double? = nil, scale: Double? = nil
    ) {
        model.edit { $0.placeChosen(at: position, rotation: rotation, scale: scale) }
    }

    /// Leaving a field without a change must not round the value.
    private func number(
        _ title: LocalizedStringKey, _ value: Double, digits: Int,
        change: @escaping (Double) -> Void
    ) -> some View {
        let binding = Binding(
            get: { value },
            set: { new in
                if abs(new - value) > 0.5 * pow(10, -Double(digits)) {
                    change(new)
                }
            })
        return TextField(
            title, value: binding, format: .number.precision(.fractionLength(0...digits)))
    }
}
