import SwiftUI
import UIKit
import Shared

// The recording, full screen: how long, how loud, and the gestures that matter, in glass at the bottom.
struct RecordingView: View {
    let store: PhoneStore
    @Environment(\.dismiss) private var dismiss
    @State private var levels = Array(repeating: Float(0), count: 32)

    private var phase: RecorderPhase { store.recorder.phase }
    private var running: Bool { phase == .recording }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button { dismiss() } label: {
                    Image(systemName: "chevron.down")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel("Réduire, l’enregistrement continue")
                .glassCircle()
                Spacer()
                Label("Sur l’appareil, hors ligne", systemImage: "lock.fill")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 14)
                    .frame(height: 36)
                    .glassCapsule()
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)

            Spacer()

            VStack(spacing: 6) {
                Label(stateLabel, systemImage: "circle.fill")
                    .labelStyle(StatusDotStyle())
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(running ? Color.red : Color.secondary)
                Text(Duration.milliseconds(store.recorder.recordedMs), format: .time(pattern: .minuteSecond))
                    .font(.system(size: 64, weight: .semibold))
                    .monospacedDigit()
                    .contentTransition(.numericText())
                Text("Seul votre iPhone entend cette réunion.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }

            LevelBars(levels: levels, active: running)
                .frame(height: 64)
                .padding(.horizontal, 24)
                .padding(.top, 28)

            Spacer()

            HStack(spacing: 24) {
                Button(action: store.togglePause) {
                    VStack(spacing: 4) {
                        Image(systemName: running ? "pause.fill" : "play.fill").font(.title2)
                        Text(running ? "Pause" : "Reprendre").font(.footnote.weight(.semibold))
                    }
                    .frame(width: 96, height: 72)
                }
                .glassCapsule()

                Button(action: store.stopRecording) {
                    VStack(spacing: 2) {
                        Image(systemName: "stop.fill").font(.title2)
                        Text("Arrêter").font(.footnote.bold())
                    }
                    .foregroundStyle(.white)
                    .frame(width: 88, height: 88)
                    .background(Color.red, in: Circle())
                }
                .accessibilityLabel("Arrêter l’enregistrement")
            }
            .buttonStyle(.plain)
            .padding(.bottom, 24)
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .sensoryFeedback(.selection, trigger: phase)
        .onChange(of: store.recorder.level) { _, level in
            levels.removeFirst()
            levels.append(level)
        }
    }

    private var stateLabel: String {
        switch phase {
        case .paused: "En pause"
        case .interrupted: "Interrompu, touchez Reprendre"
        default: "Enregistrement"
        }
    }
}

private struct StatusDotStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.icon.font(.system(size: 9))
            configuration.title
        }
    }
}

// The loudness of the last seconds, newest on the right. Violet while it records, gray in pause.
private struct LevelBars: View {
    let levels: [Float]
    let active: Bool

    var body: some View {
        HStack(alignment: .center, spacing: 4) {
            ForEach(Array(levels.enumerated()), id: \.offset) { _, level in
                Capsule()
                    .fill(active ? Color.notitia : Color(uiColor: .systemGray3))
                    .frame(width: 4, height: max(6, CGFloat(level) * 64))
            }
        }
        .frame(maxWidth: .infinity)
        .animation(.easeOut(duration: 0.1), value: levels)
        .accessibilityHidden(true)
    }
}

extension View {
    // Liquid Glass on iOS 26, a material before.
    @ViewBuilder
    func glassCapsule() -> some View {
        if #available(iOS 26, *) {
            glassEffect(.regular.interactive(), in: Capsule())
        } else {
            background(.regularMaterial, in: Capsule())
        }
    }

    @ViewBuilder
    func glassCircle() -> some View {
        if #available(iOS 26, *) {
            glassEffect(.regular.interactive(), in: Circle())
        } else {
            background(.regularMaterial, in: Circle())
        }
    }
}
