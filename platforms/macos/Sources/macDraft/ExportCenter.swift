import AppKit
import MacDraftCore
import SwiftUI

/// All exports since the start of the app that are not dismissed yet. They do not belong to a
/// window, so a window can be closed while its map is exported.
@MainActor
final class ExportCenter: ObservableObject {
    static let shared = ExportCenter()

    @Published private(set) var exports: [RunningExport] = []

    var isRunning: Bool { exports.contains { $0.isRunning } }

    /// Returns whether the export has started.
    func start(_ settings: ExportSettings, of session: MapSession, levels: [LevelFile]) -> Bool {
        let relay = Relay()
        guard let export = session.export(settings: settings, levels: levels, observer: relay)
        else { return false }
        exports.append(RunningExport(
            export: export, files: levels.map { URL(fileURLWithPath: $0.file) }, relay: relay))
        return true
    }

    func dismiss(_ export: RunningExport) {
        exports.removeAll { $0 === export }
    }

    /// Cancels everything and reports when no incomplete file is left.
    func cancelAll(then finish: @escaping @MainActor () -> Void) {
        let running = exports.map(\.export)
        running.forEach { $0.cancel() }
        Task {
            await Task.detached { running.forEach { $0.wait() } }.value
            finish()
        }
    }
}

@MainActor
final class RunningExport: ObservableObject, Identifiable {
    let export: MapExport
    let files: [URL]
    @Published private(set) var progress: ExportProgress
    private let relay: Relay

    init(export: MapExport, files: [URL], relay: Relay) {
        self.export = export
        self.files = files
        self.relay = relay
        progress = export.progress()
        relay.action = { [weak self] in
            guard let self else { return }
            self.progress = self.export.progress()
        }
    }

    var isRunning: Bool {
        if case .running = progress { return true }
        return false
    }
}

/// Progress and results, above the status bar.
@MainActor
struct ExportList: View {
    @ObservedObject private var center = ExportCenter.shared

    var body: some View {
        ForEach(center.exports) { export in
            ExportRow(export: export)
            Divider()
        }
    }
}

@MainActor
private struct ExportRow: View {
    @ObservedObject var export: RunningExport

    var body: some View {
        HStack {
            name.lineLimit(1).truncationMode(.middle)
            switch export.progress {
            case .running(let done, let total):
                if total == 0 || done == total {
                    // Before the first tile and while the file is being written.
                    ProgressView().progressViewStyle(.linear)
                } else {
                    ProgressView(value: Double(done), total: Double(total))
                }
                Button("Cancel") { export.export.cancel() }
            case .finished:
                Label("Saved", systemImage: "checkmark.circle")
                Spacer()
                Button("Show in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting(export.files)
                }
                dismiss
            case .cancelled:
                Text("Cancelled").foregroundStyle(.secondary)
                Spacer()
                dismiss
            case .failed(let reason):
                Label("The export failed: \(reason)", systemImage: "exclamationmark.triangle")
                Spacer()
                dismiss
            }
        }
        .controlSize(.small)
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
    }

    private var name: Text {
        if export.files.count == 1 {
            return Text(verbatim: export.files[0].lastPathComponent)
        }
        let folder = export.files.first?.deletingLastPathComponent().lastPathComponent ?? ""
        return Text("\(export.files.count) images in \(folder)")
    }

    private var dismiss: some View {
        Button("Dismiss", systemImage: "xmark") { ExportCenter.shared.dismiss(export) }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
    }
}

/// Opens windows that belong to no map, and asks before running exports are lost.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// The app starts with the choice of a map; new maps are made with File › New.
    func applicationOpenUntitledFile(_ sender: NSApplication) -> Bool {
        NSDocumentController.shared.openDocument(nil)
        return true
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    @objc func showPacks(_ sender: Any?) { AppWindows.showPacks() }
    @objc func showTags(_ sender: Any?) { AppWindows.showTags() }
    @objc func showPackBuilder(_ sender: Any?) { AppWindows.showPackBuilder() }
    @objc func showSettings(_ sender: Any?) { AppWindows.showSettings() }
    @objc func newMap(_ sender: Any?) { NewMapWindow.show() }

    /// The usual window, with the licence of macDraft and those of everything that is built in.
    @objc func showAbout(_ sender: Any?) {
        let files = [
            Bundle.main.url(forResource: "macdraft-license", withExtension: "txt"),
            Bundle.main.url(forResource: "licenses", withExtension: "txt"),
        ]
        let texts = files.compactMap { $0 }.compactMap { try? String(contentsOf: $0, encoding: .utf8) }
        let text = texts.joined(separator: "\n\n")
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.labelColor,
        ]
        let credits = NSAttributedString(string: text, attributes: attributes)
        NSApplication.shared.orderFrontStandardAboutPanel(options: [.credits: credits])
        NSApplication.shared.activate()
    }

    func applicationWillTerminate(_ notification: Notification) {
        PackLibrary.shared.core.saveSettings()
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let isExporting = ExportCenter.shared.isRunning
        guard isExporting || PackBuilder.shared.isRunning else { return .terminateNow }
        let alert = NSAlert()
        if isExporting {
            alert.messageText = String(localized: "An export is still running.")
            alert.informativeText = String(localized: "If you quit now, the image is not saved.")
            alert.addButton(withTitle: String(localized: "Continue Export"))
        } else {
            alert.messageText = String(localized: "A pack is still being built.")
            alert.informativeText = String(localized: "If you quit now, the pack is not written.")
            alert.addButton(withTitle: String(localized: "Continue Building"))
        }
        alert.addButton(withTitle: String(localized: "Quit"))
        guard alert.runModal() == .alertSecondButtonReturn else { return .terminateCancel }
        ExportCenter.shared.cancelAll {
            PackBuilder.shared.cancel {
                sender.reply(toApplicationShouldTerminate: true)
            }
        }
        return .terminateLater
    }
}
