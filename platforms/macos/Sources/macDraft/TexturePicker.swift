import AppKit
import MacDraftCore
import SwiftUI

/// Chooses a texture for a missing one (REQ-017). It is next to the map, which shows every choice at once.
@MainActor
struct TexturePicker: View {
    @ObservedObject var model: MapModel
    /// The missing texture.
    let path: String

    @State private var search = ""
    @State private var pack: String?
    @State private var packs: [ChoicePack] = []
    @State private var choices: TextureChoices?
    @State private var shown: [TextureChoice] = []
    @State private var count = 0

    private struct Request: Equatable {
        let path: String
        let search: String
        let pack: String?
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Replacement for \(fileName(path))")
                    .font(.headline)
                    .lineLimit(2)
                    .help(Text(verbatim: path))
                TextField("Search by name, folder or pack", text: $search)
                    .textFieldStyle(.roundedBorder)
                Picker("Pack", selection: $pack) {
                    Text("All packs").tag(String?.none)
                    ForEach(packs, id: \.id) { pack in
                        Text(verbatim: pack.name).tag(Optional(pack.id))
                    }
                }
            }
            .padding(12)
            Divider()
            grid
            Divider()
            HStack {
                Button("Cancel") { model.cancelReplacing() }
                    .keyboardShortcut(.cancelAction)
                    // The key belongs to the choice of a part of the map.
                    .disabled(model.isChoosing)
                Spacer()
                Button("Use Texture") { model.finishReplacing() }
                    .disabled(model.chosen == nil)
            }
            .padding(12)
        }
        .task(id: Request(path: path, search: search, pack: pack)) { await load() }
    }

    @ViewBuilder private var grid: some View {
        if let choices {
            if shown.isEmpty {
                ContentUnavailableView(
                    "No fitting textures", systemImage: "photo.on.rectangle.angled")
            } else {
                TextureGrid(title: "\(count) textures", choices: choices, shown: $shown) { choice in
                    TextureTile(choice: choice, isChosen: choice.path == model.chosen) {
                        model.choose(choice.path)
                    }
                }
            }
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func load() async {
        // Not for every letter.
        if choices != nil {
            try? await Task.sleep(for: .milliseconds(200))
        }
        guard !Task.isCancelled else { return }
        let (session, missing, words, id) = (model.session, self.path, self.search, self.pack)
        let found = await Task.detached {
            session.choices(missing: missing, search: words, pack: id)
        }.value
        guard !Task.isCancelled else { return }
        choices = found
        count = Int(found.count())
        packs = found.packs()
        shown = found.part(start: 0, count: UInt64(textureGridPart))
    }
}

/// Number of textures that a grid asks for at once.
let textureGridPart = 200

/// Textures side by side. The part of them that the grid knows grows while scrolling.
@MainActor
struct TextureGrid<Tile: View>: View {
    let title: LocalizedStringKey
    let choices: TextureChoices
    @Binding var shown: [TextureChoice]
    @ViewBuilder let tile: (TextureChoice) -> Tile

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text(title).font(.caption).foregroundStyle(.secondary)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 96), alignment: .top)], spacing: 12) {
                    ForEach(shown, id: \.path) { choice in
                        tile(choice)
                            .onAppear {
                                Timing.tileAppeared()
                                if choice.path == shown.last?.path {
                                    more()
                                }
                            }
                    }
                }
            }
            .padding(12)
        }
    }

    private func more() {
        guard shown.count < Int(choices.count()) else { return }
        shown += choices.part(start: UInt64(shown.count), count: UInt64(textureGridPart))
    }
}

@MainActor
struct TextureTile: View {
    let choice: TextureChoice
    let isChosen: Bool
    /// Shows a mark, for example on materials the layer has (REQ-033).
    let isMarked: Bool
    let action: () -> Void

    @State private var image: NSImage?
    @State private var isUnreadable = false

    init(
        choice: TextureChoice, isChosen: Bool, isMarked: Bool = false,
        action: @escaping () -> Void
    ) {
        self.choice = choice
        self.isChosen = isChosen
        self.isMarked = isMarked
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            VStack(spacing: 4) {
                picture
                    .frame(width: 88, height: 88)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
                    .overlay {
                        RoundedRectangle(cornerRadius: 6)
                            .stroke(isChosen ? Color.accentColor : .clear, lineWidth: 3)
                    }
                    .overlay(alignment: .bottomLeading) {
                        if isMarked {
                            Image(systemName: "checkmark.circle.fill")
                                .foregroundStyle(.white, Color.accentColor)
                                .padding(4)
                        }
                    }
                Text(verbatim: fileName(choice.path)).font(.caption).lineLimit(2)
                Text(verbatim: choice.pack).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            }
            .multilineTextAlignment(.center)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(Text(verbatim: choice.path))
        .accessibilityAddTraits(isChosen ? .isSelected : [])
        .task(id: choice.path) {
            // Pictures that only fly by are not read.
            try? await Task.sleep(for: .milliseconds(60))
            guard !Task.isCancelled, image == nil else { return }
            let (core, path) = (PackLibrary.shared.core, choice.path)
            let data = await PreviewQueue.shared.preview { core.texturePreview(path: path) }
            guard !Task.isCancelled else { return }
            image = data.flatMap(NSImage.init(data:))
            isUnreadable = image == nil
        }
    }

    @ViewBuilder private var picture: some View {
        if let image {
            Image(nsImage: image)
                .resizable()
                .scaledToFit()
                .clipShape(RoundedRectangle(cornerRadius: 6))
        } else if isUnreadable {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.secondary)
        } else {
            Color.clear
        }
    }
}

/// The last part of a path without its extension.
func fileName(_ path: String) -> String {
    let file = path.split(separator: "/").last.map(String.init) ?? path
    return (file as NSString).deletingPathExtension
}
