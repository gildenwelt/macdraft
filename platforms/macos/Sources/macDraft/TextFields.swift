import AppKit
import MacDraftCore
import SwiftUI

/// The fonts of the map first, then those installed, one entry or submenu per family (REQ-028).
@MainActor
struct FontPicker: View {
    let model: MapModel
    /// Nothing if several texts have different ones.
    let font: String?
    let change: (String) -> Void

    @State private var ofMap: [String] = []
    @State private var families: [FontFamily] = []

    init(model: MapModel, font: String?, change: @escaping (String) -> Void) {
        self.model = model
        self.font = font
        self.change = change
    }

    var body: some View {
        LabeledContent("Font") {
            Menu {
                if !ofMap.isEmpty {
                    Section("On this map") {
                        ForEach(ofMap, id: \.self) { name in
                            Button(name) { change(name) }
                        }
                    }
                }
                Section("Installed") {
                    ForEach(families) { family in
                        if family.faces.count == 1, let face = family.faces.first {
                            Button(face.name) { change(face.name) }
                        } else {
                            Menu(family.name) {
                                ForEach(family.faces, id: \.name) { face in
                                    Button(face.style) { change(face.name) }
                                }
                            }
                        }
                    }
                }
            } label: {
                if let font {
                    Text(verbatim: font)
                } else {
                    Text("Various")
                }
            }
        }
        .task(id: model.edits) {
            let session = model.session
            let names = await Task.detached { session.fontNames() }.value
            ofMap = names.ofMap
            families = FontFamily.installed(names.installed)
        }
    }
}

/// The faces of one family that macOS has installed and macDraft can draw.
struct FontFamily: Identifiable {
    let name: String
    let faces: [FontFace]

    var id: String { name }

    /// Only fonts that macOS reports as active: those it would download first are left out, and so
    /// are the hidden ones of the system.
    @MainActor
    static func installed(_ faces: [FontFace]) -> [FontFamily] {
        let active = Set(NSFontManager.shared.availableFonts)
        let usable = faces.filter { active.contains($0.postScript) && !$0.family.hasPrefix(".") }
        var order: [String] = []
        var byFamily: [String: [FontFace]] = [:]
        for face in usable {
            if byFamily[face.family] == nil {
                order.append(face.family)
            }
            byFamily[face.family, default: []].append(face)
        }
        return order.map { FontFamily(name: $0, faces: byFamily[$0] ?? []) }
    }
}

/// The box around texts. Missing values differ between the chosen texts.
@MainActor
struct TextBoxFields: View {
    let palette: [UInt32]
    let hasBox: Bool?
    let rounded: Bool?
    let width: Int32?
    let background: UInt32?
    let border: UInt32?
    /// Nothing takes the box away.
    let change: (TextBoxValues?) -> Void

    /// The values of the box with everything known, those of the original where not.
    private var values: TextBoxValues {
        TextBoxValues(
            rounded: rounded ?? false, width: width ?? 4, background: background ?? 0xffff_ffff,
            border: border ?? 0xff00_0000)
    }

    var body: some View {
        Toggle(
            "Text Box",
            isOn: Binding(get: { hasBox ?? false }, set: { on in change(on ? values : nil) }))
        if hasBox == true {
            Picker(
                "Shape",
                selection: Binding(
                    get: { rounded },
                    set: { new in
                        if let new {
                            var values = values
                            values.rounded = new
                            change(values)
                        }
                    })
            ) {
                if rounded == nil {
                    Text("Various").tag(Bool?.none)
                }
                Text("Square").tag(Bool?.some(false))
                Text("Rounded").tag(Bool?.some(true))
            }
            NumberField(
                title: "Border width", value: Double(width ?? 4), digits: 0, step: 1
            ) { new in
                var values = values
                values.width = Int32(max(0, min(16, new.rounded())))
                change(values)
            }
            ColorField("Background", palette: palette, color: background) { color in
                var values = values
                values.background = color
                change(values)
            }
            ColorField("Border", palette: palette, color: border) { color in
                var values = values
                values.border = color
                change(values)
            }
        }
    }
}

/// A box around a text. Colours are AARRGGBB.
struct TextBoxValues {
    var rounded: Bool
    var width: Int32
    var background: UInt32
    var border: UInt32
}
