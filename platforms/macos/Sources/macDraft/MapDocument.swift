import MacDraftCore
import SwiftUI
import UniformTypeIdentifiers

extension UTType {
    /// Declared in Info.plist.
    static let battleMap = UTType(importedAs: "net.macdraft.dungeondraft-map", conformingTo: .data)
}

/// A map file. It is only ever read (DEC-011).
struct MapDocument: FileDocument {
    static let readableContentTypes: [UTType] = [.battleMap]
    static let writableContentTypes: [UTType] = []

    let content: MapContent

    init(configuration: ReadConfiguration) throws {
        guard let data = configuration.file.regularFileContents else {
            throw CocoaError(.fileReadCorruptFile)
        }
        do {
            content = try MapContent(data: data)
        } catch let error as OpenError {
            throw MapOpenError(cause: error)
        }
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        throw CocoaError(.featureUnsupported)
    }
}

/// Explains in the language of the user why a map cannot be opened.
struct MapOpenError: LocalizedError {
    let cause: OpenError

    var errorDescription: String? {
        switch cause {
        case .NotAMap:
            return String(localized: "The file is not a battle map.")
        case .NewerFormat(let found, let supported):
            return String(
                localized: "The map uses the newer format \(Int(found)). macDraft knows formats up to \(Int(supported)).")
        case .Damaged(let reason):
            return String(localized: "The map is damaged: \(reason)")
        }
    }
}
