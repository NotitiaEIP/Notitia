import AppKit
import NotitiaKit
import SwiftData
import SwiftUI

@main
struct NotitiaApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var services = AppServices()

    var body: some Scene {
        WindowGroup("Notitia", id: "main") {
            RootView()
                .environment(services)
                .environment(services.recorder)
                .environment(services.player)
                .frame(minWidth: 900, minHeight: 560)
                .onAppear { delegate.services = services }
                .tint(.notitia)
        }
        .modelContainer(services.container)
        .windowToolbarStyle(.unified)
        .commands {
            AppCommands()
        }

        Settings {
            SettingsView()
                .tint(.notitia)
                .environment(services)
                .modelContainer(services.container)
        }
    }
}

/// Ferme le cœur avant de quitter. Tué en pleine transcription, il croirait que le modèle a fait tomber l'app, et
/// finirait par sauter le passage ou refuser le modèle (docs/adr/0018, point 11).
final class AppDelegate: NSObject, NSApplicationDelegate {
    var services: AppServices?

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let services, services.core.opening == .open else { return .terminateNow }
        Task {
            await services.recorder.stop()
            await services.core.close()
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}
