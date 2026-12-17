import MacDraftCore
import SwiftUI

/// Missing textures by pack, and missing fonts. A click shows a place on the map, another click the next one (REQ-003).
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
        .inspectorColumnWidth(min: 220, ideal: 300, max: 480)
    }

    private func row(_ texture: MissingTexture) -> some View {
        Button {
            let at = next[texture.path, default: 0] % max(texture.places.count, 1)
            if texture.places.indices.contains(at) {
                model.reveal(texture.places[at])
            }
            next[texture.path] = at + 1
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
