import AppKit
import MacDraftCore
import SwiftUI

/// Leaving a field without a change must not round the value.
@MainActor
struct NumberField: View {
    let title: LocalizedStringKey
    let value: Double
    let digits: Int
    /// Adds small arrows that change the value by this much.
    var step: Double?
    let change: (Double) -> Void

    var body: some View {
        if let step {
            LabeledContent(title) {
                HStack(spacing: 4) {
                    field.labelsHidden().multilineTextAlignment(.trailing)
                    Stepper(
                        title, onIncrement: { change(value + step) },
                        onDecrement: { change(value - step) }
                    )
                    .labelsHidden()
                }
            }
        } else {
            field
        }
    }

    private var field: some View {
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

/// The colours of the map, and a free choice. Colours are AARRGGBB.
@MainActor
struct ColorField: View {
    var title: LocalizedStringKey = "Color"
    let palette: [UInt32]
    /// Nothing if several elements have different ones.
    let color: UInt32?
    let change: (UInt32) -> Void

    /// Chosen freely, but not passed on yet.
    @State private var picked: UInt32?

    init(
        _ title: LocalizedStringKey = "Color", palette: [UInt32], color: UInt32?,
        change: @escaping (UInt32) -> Void
    ) {
        self.title = title
        self.palette = palette
        self.color = color
        self.change = change
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ColorPicker(title, selection: binding)
            if !palette.isEmpty {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 18), spacing: 4)], spacing: 4) {
                    ForEach(Array(palette.enumerated()), id: \.offset) { _, entry in
                        swatch(entry)
                    }
                }
            }
        }
        // The colour panel reports every movement, but there should be one step to take back.
        .task(id: picked) {
            guard let picked else { return }
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            change(picked)
            self.picked = nil
        }
    }

    private var binding: Binding<Color> {
        Binding(
            get: { Self.color(picked ?? color ?? 0xffff_ffff) },
            set: { new in
                let number = Self.number(new)
                if number != (picked ?? color) {
                    picked = number
                }
            })
    }

    private func swatch(_ entry: UInt32) -> some View {
        Button {
            picked = nil
            change(entry)
        } label: {
            RoundedRectangle(cornerRadius: 3)
                .fill(Self.color(entry))
                .frame(height: 18)
                .overlay {
                    RoundedRectangle(cornerRadius: 3)
                        .stroke(
                            entry == color ? Color.accentColor : Color.secondary.opacity(0.4),
                            lineWidth: entry == color ? 2 : 1)
                }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: String(format: "#%06x", entry & 0xff_ffff)))
    }

    private static func color(_ number: UInt32) -> Color {
        let part = { (shift: UInt32) in Double((number >> shift) & 0xff) / 255 }
        return Color(.sRGB, red: part(16), green: part(8), blue: part(0), opacity: part(24))
    }

    private static func number(_ color: Color) -> UInt32 {
        guard let color = NSColor(color).usingColorSpace(.sRGB) else { return 0xffff_ffff }
        let parts = [
            color.alphaComponent, color.redComponent, color.greenComponent, color.blueComponent,
        ]
        return parts.reduce(0) { number, part in
            (number << 8) | UInt32((min(max(part, 0), 1) * 255).rounded())
        }
    }
}

func layerTitle(_ layer: LayerName) -> String {
    layer.name.isEmpty ? "\(layer.number)" : "\(layer.name) (\(layer.number))"
}

/// The choices for the corners of walls. The tags need the type of the selection.
@MainActor @ViewBuilder
func jointOptions<Tag: Hashable>(_ tag: (WallJoint) -> Tag) -> some View {
    Text("Pointed").tag(tag(.sharp))
    Text("Beveled").tag(tag(.bevel))
    Text("Round").tag(tag(.round))
}
