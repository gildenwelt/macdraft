import MacDraftCore
import SwiftUI

/// Missing textures by pack, replaced ones, and missing fonts. A click shows a place on the map, another click the next one (REQ-003).
@MainActor
struct MissingList: View {
    @ObservedObject var model: MapModel
    /// The next place to show, by texture.
    @State private var next: [String: Int] = [:]

    var body: some View {
        List {
            ForEach(Array(model.missing.enumerated()), id: \.offset) { _, group in
                Section {
                    ForEach(group.textures, id: \.path) { row($0) }
                } header: {
                    header(group.origin)
                }
            }
            if !model.replaced.isEmpty {
                Section {
                    ForEach(model.replaced, id: \.path) { replacedRow($0) }
                } header: {
                    VStack(alignment: .leading) {
                        HStack {
                            Text("Replaced textures")
                            Spacer()
                            Button("Write into Map") { model.edit { $0.writeReplacements() } }
                                .controlSize(.small)
                                .help("Other programs show them as well once the map is saved")
                        }
                        Text("Only macDraft shows them until you write them into the map.")
                            .font(.caption)
                    }
                }
            }
            if !model.status.missingFonts.isEmpty {
                Section {
                    ForEach(model.status.missingFonts, id: \.self) {
                        Text(verbatim: $0).textSelection(.enabled)
                    }
                } header: {
                    VStack(alignment: .leading) {
                        Text("Replaced fonts")
                        Text("Install them on your Mac and restart macDraft to see the texts as intended.")
                            .font(.caption)
                    }
                }
            }
            if !model.status.failed.isEmpty {
                Section("Unreadable images") {
                    ForEach(model.status.failed, id: \.self) { Text($0).textSelection(.enabled) }
                }
            }
        }
    }

    private func row(_ texture: MissingTexture) -> some View {
        HStack {
            Button {
                reveal(texture.path, texture.places)
            } label: {
                HStack {
                    Text(verbatim: texture.path.split(separator: "/").last.map(String.init) ?? "")
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer()
                    Text(verbatim: "\(texture.places.count) ×").foregroundStyle(.secondary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(Text(verbatim: texture.path))
            if texture.isReplaceable {
                Button("Replace…") { model.startReplacing(texture.path) }
                    .controlSize(.small)
                    .help("Choose another texture from your packs")
            }
        }
    }

    private func replacedRow(_ texture: ReplacedTexture) -> some View {
        HStack {
            Button {
                reveal(texture.path, texture.places)
            } label: {
                VStack(alignment: .leading) {
                    Text(verbatim: fileName(texture.path)).lineLimit(1).truncationMode(.middle)
                    Text(verbatim: "→ \(fileName(texture.chosen))")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(Text(verbatim: "\(texture.path)\n→ \(texture.chosen)"))
            Button("Change…") { model.startReplacing(texture.path) }
                .controlSize(.small)
            Button("Reset") { model.resetReplacement(texture.path) }
                .controlSize(.small)
                .help("Show the placeholder again")
        }
    }

    /// Shows the next place of a texture.
    private func reveal(_ path: String, _ places: [MissingPlace]) {
        guard !places.isEmpty else { return }
        let at = next[path, default: 0] % places.count
        model.reveal(places[at])
        next[path] = at + 1
    }

    @ViewBuilder private func header(_ origin: MissingOrigin) -> some View {
        switch origin {
        case .missingPack(let name, let version):
            VStack(alignment: .leading) {
                Text(verbatim: "\(name) \(version)")
                Text("This pack is not in your folders.").font(.caption)
            }
        case .incompletePack(let name, let version):
            VStack(alignment: .leading) {
                Text(verbatim: "\(name) \(version)")
                Text("Your version of this pack does not contain these textures.").font(.caption)
            }
        case .builtIn:
            VStack(alignment: .leading) {
                Text("Built-in textures")
                Text("They belong to Dungeondraft and are not part of any pack.").font(.caption)
            }
        case .unknown:
            Text("Unknown textures")
        }
    }
}
