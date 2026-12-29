import AppKit
import MacDraftCore
import SwiftUI

/// The window that makes a new map (REQ-026). There is only one.
@MainActor
enum NewMapWindow {
    private static var window: NSWindow?

    static func show() {
        if let window {
            window.makeKeyAndOrderFront(nil)
            return
        }
        let view = NewMapForm { NewMapWindow.close() }
        let controller = NSHostingController(rootView: view)
        let window = NSWindow(contentViewController: controller)
        window.title = String(localized: "New Map")
        window.isReleasedWhenClosed = false
        window.setContentSize(NSSize(width: 820, height: 560))
        window.center()
        self.window = window
        window.makeKeyAndOrderFront(nil)
    }

    static func close() {
        window?.close()
        window = nil
    }

    /// Opens a new map as an untitled document; nothing is written until it is saved.
    static func create(_ choice: NewMapChoice) throws {
        let core = PackLibrary.shared.core
        core.setNewMapDefaults(choice: choice)
        let content = try MapContent.newMap(core: core, choice: choice, created: .now)
        let document = MapDocument(content: content)
        NSDocumentController.shared.addDocument(document)
        document.makeWindowControllers()
        document.showWindows()
        if choice.mapWizard {
            // As in the original, the new map starts with the wizard (REQ-044).
            document.showMapWizard(nil)
        }
    }
}

extension CreationDate {
    static var now: CreationDate {
        let date = Date()
        let parts = Calendar.current.dateComponents(
            [.year, .month, .day, .weekday, .hour, .minute, .second], from: date)
        let number = { (value: Int?) in UInt32(clamping: value ?? 0) }
        return CreationDate(
            year: Int32(clamping: parts.year ?? 0), month: number(parts.month),
            day: number(parts.day), weekday: number((parts.weekday ?? 1) - 1),
            dst: TimeZone.current.isDaylightSavingTime(for: date), hour: number(parts.hour),
            minute: number(parts.minute), second: number(parts.second))
    }
}

/// A size of the original, or one of the user's.
private struct Template: Hashable {
    let name: String?
    let width: UInt32
    let height: UInt32

    static let fixed = [(35, 20), (48, 27), (11, 8), (16, 11)].map {
        Template(name: nil, width: UInt32($0.0), height: UInt32($0.1))
    }

    var title: String {
        let size = "\(width) × \(height)"
        return name.map { "\($0) (\(size))" } ?? size
    }
}

@MainActor
private struct NewMapForm: View {
    let close: () -> Void

    @ObservedObject private var library = PackLibrary.shared
    @State private var choice = PackLibrary.shared.core.newMapDefaults()
    @State private var templateName = ""
    @State private var asksForName = false
    @State private var problem: String?

    @State private var search = ""
    @State private var found: TextureChoices?
    @State private var shown: [TextureChoice] = []

    private static let sides = 1...500

    init(close: @escaping () -> Void) {
        self.close = close
    }

    private var own: [Template] {
        choice.templates.map { Template(name: $0.name, width: $0.width, height: $0.height) }
    }

    /// The template that has the current size, the user's first.
    private var template: Template? {
        (own + Template.fixed).first { $0.width == choice.width && $0.height == choice.height }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                form.frame(width: 320)
                Divider()
                terrain
            }
            Divider()
            buttons.padding(12)
        }
        .alert("Save as Template", isPresented: $asksForName) {
            TextField("Name", text: $templateName)
            Button("Save") { saveTemplate() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The size \(Int(choice.width)) × \(Int(choice.height)) can be chosen under this name.")
        }
        .task(id: search + library.packs.map(\.file).joined()) { await load() }
    }

    private var form: some View {
        Form {
            Section("Size in Cells") {
                Picker("Template", selection: templateBinding) {
                    if template == nil {
                        Text("Custom").tag(Template?.none)
                    }
                    ForEach(Template.fixed, id: \.self) { template in
                        Text(verbatim: template.title).tag(Optional(template))
                    }
                    if !own.isEmpty {
                        Divider()
                        ForEach(own, id: \.self) { template in
                            Text(verbatim: template.title).tag(Optional(template))
                        }
                    }
                }
                side("Width", \.width)
                side("Height", \.height)
                HStack {
                    Button("Save as Template…") {
                        templateName = ""
                        asksForName = true
                    }
                    Button("Remove Template") { removeTemplate() }
                        .disabled(template?.name == nil)
                }
            }
            Section("Shadows and Wear") {
                Toggle("Wall Shadows", isOn: $choice.wallShadow)
                Toggle("Object Shadows", isOn: $choice.objectShadow)
                Toggle("Building Wear", isOn: $choice.buildingWear)
            }
            Section {
                Toggle("Map Wizard", isOn: $choice.mapWizard)
            } footer: {
                Text("Rolls a dungeon or a cave for the new map.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Terrain") {
                LabeledContent("Brush 1") {
                    if let terrain = choice.terrain {
                        Text(verbatim: fileName(terrain)).lineLimit(1).truncationMode(.middle)
                    } else {
                        Text("None").foregroundStyle(.secondary)
                    }
                }
                Button("No Terrain Texture") { choice.terrain = nil }
                    .disabled(choice.terrain == nil)
                Text("Covers the whole map. Without one, the map names the first terrain texture of the original.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
    }

    private var templateBinding: Binding<Template?> {
        Binding(
            get: { template },
            set: { template in
                guard let template else { return }
                choice.width = template.width
                choice.height = template.height
            })
    }

    private func side(_ title: LocalizedStringKey, _ key: WritableKeyPath<NewMapChoice, UInt32>)
        -> some View
    {
        let value = Binding(
            get: { Int(choice[keyPath: key]) },
            set: { choice[keyPath: key] = UInt32(Self.sides.clamp($0)) })
        return LabeledContent(title) {
            HStack(spacing: 4) {
                TextField(title, value: value, format: .number)
                    .labelsHidden()
                    .multilineTextAlignment(.trailing)
                    .frame(width: 70)
                Stepper(title, value: value, in: Self.sides).labelsHidden()
            }
        }
    }

    private var terrain: some View {
        VStack(spacing: 0) {
            TextField("Search terrain textures", text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            Divider()
            if let found {
                if shown.isEmpty {
                    ContentUnavailableView(
                        "No fitting textures", systemImage: "photo.on.rectangle.angled")
                } else {
                    TextureGrid(title: "\(Int(found.count())) textures", choices: found, shown: $shown) {
                        choice in
                        TextureTile(choice: choice, isChosen: choice.path == self.choice.terrain) {
                            self.choice.terrain = choice.path
                        }
                    }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private var buttons: some View {
        HStack {
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle").font(.caption)
            }
            Spacer()
            Button("Cancel", role: .cancel) { close() }
                .keyboardShortcut(.cancelAction)
            Button("Create") { create() }
                .keyboardShortcut(.defaultAction)
        }
    }

    private func create() {
        do {
            try NewMapWindow.create(choice)
            close()
        } catch {
            problem = error.localizedDescription
        }
    }

    private func saveTemplate() {
        let name = templateName.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        choice.templates.removeAll { $0.name == name }
        choice.templates.append(SizeTemplate(name: name, width: choice.width, height: choice.height))
        PackLibrary.shared.core.setNewMapDefaults(choice: choice)
    }

    private func removeTemplate() {
        guard let name = template?.name else { return }
        choice.templates.removeAll { $0.name == name }
        PackLibrary.shared.core.setNewMapDefaults(choice: choice)
    }

    private func load() async {
        // Not for every letter.
        if found != nil {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else { return }
        let (core, words) = (PackLibrary.shared.core, search)
        let result = await Task.detached { core.terrainTextures(search: words, pack: nil) }.value
        guard !Task.isCancelled else { return }
        found = result
        shown = result.part(start: 0, count: UInt64(textureGridPart))
    }
}

extension ClosedRange where Bound == Int {
    fileprivate func clamp(_ value: Int) -> Int {
        Swift.min(Swift.max(value, lowerBound), upperBound)
    }
}
