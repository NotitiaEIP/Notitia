import SwiftUI
import UIKit
import Shared

// The record button, one touch from every tab. On iOS 26 it is the tab bar's accessory, in its glass, and the bar
// shrinks while a list scrolls. Before, it floats over the screens, above the tab bar.
struct RecordAccessory: ViewModifier {
    let store: PhoneStore
    // Off on the Ask tab, where the question field sits in its place. A recording running stays in view everywhere.
    let shown: Bool
    let onOpen: () -> Void

    func body(content: Content) -> some View {
        if #available(iOS 26.2, *) {
            content
                .tabBarMinimizeBehavior(.onScrollDown)
                .tabViewBottomAccessory(isEnabled: shown || store.isRecording) {
                    RecordBar(store: store, onOpen: onOpen)
                }
        } else if #available(iOS 26, *) {
            content
                .tabBarMinimizeBehavior(.onScrollDown)
                .tabViewBottomAccessory { RecordBar(store: store, onOpen: onOpen) }
        } else {
            content.safeAreaInset(edge: .bottom) {
                if shown || store.isRecording {
                    RecordBar(store: store, onOpen: onOpen)
                        .frame(height: 52)
                        .background(.regularMaterial, in: Capsule())
                        .padding(.horizontal, 16)
                        .padding(.bottom, 56)
                }
            }
        }
    }
}

struct RecordBar: View {
    let store: PhoneStore
    let onOpen: () -> Void

    var body: some View {
        if store.isRecording {
            RecordingBar(store: store)
                .contentShape(Rectangle())
                .onTapGesture(perform: onOpen)
                .accessibilityAction(named: "Ouvrir l’enregistrement", onOpen)
        } else {
            Button(action: store.startRecording) {
                Label("Enregistrer une réunion", systemImage: "mic.fill")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Color.notitia)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .sensoryFeedback(.start, trigger: store.isRecording)
        }
    }
}

// While it records: where it stands, how long, and the two gestures that matter.
private struct RecordingBar: View {
    let store: PhoneStore

    private var phase: RecorderPhase { store.recorder.phase }

    var body: some View {
        HStack(spacing: 12) {
            Circle()
                .fill(phase == .recording ? Color.red : Color.secondary)
                .frame(width: 8, height: 8)
                .accessibilityHidden(true)
            Text(stateLabel)
                .font(.subheadline.weight(.semibold))
            Text(Duration.milliseconds(store.recorder.recordedMs), format: .time(pattern: .minuteSecond))
                .font(.subheadline)
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Spacer(minLength: 0)
            Button(action: store.togglePause) {
                Image(systemName: phase == .recording ? "pause.fill" : "play.fill")
                    .frame(width: 44, height: 44)
            }
            .accessibilityLabel(phase == .recording ? "Mettre en pause" : "Reprendre")
            Button(action: store.stopRecording) {
                Image(systemName: "stop.fill")
                    .foregroundStyle(.red)
                    .frame(width: 44, height: 44)
            }
            .accessibilityLabel("Arrêter l’enregistrement")
        }
        .buttonStyle(.plain)
        .padding(.leading, 16)
        .sensoryFeedback(.selection, trigger: phase)
    }

    private var stateLabel: String {
        switch phase {
        case .paused: "En pause"
        case .interrupted: "Interrompu"
        default: "Enregistrement"
        }
    }
}

extension View {
    // Nothing was recorded: says why, as the core named it, and where to fix it.
    func recordingFailureAlert(store: PhoneStore) -> some View {
        let problem = store.recorder.phase == .failed ? store.recorder.problem : nil
        return alert(
            "L’enregistrement n’a pas démarré",
            isPresented: Binding(get: { problem != nil }, set: { if !$0 { store.dismissFailure() } })
        ) {
            if problem == "denied" {
                Button("Ouvrir les Réglages") {
                    store.dismissFailure()
                    if let url = URL(string: UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    }
                }
            }
            Button("OK", role: .cancel) { store.dismissFailure() }
        } message: {
            Text(failureMessage(problem))
        }
    }
}

private func failureMessage(_ problem: String?) -> String {
    switch problem {
    case "denied": "Notitia n’a pas accès au micro. Autorisez-le dans les Réglages de l’iPhone."
    case "busy": "Le micro est déjà utilisé par une autre app, un appel par exemple."
    case "storage": "L’enregistrement ne peut pas être gardé sur cet iPhone pour le moment."
    default: "Le micro n’est pas disponible sur cet iPhone pour le moment."
    }
}
