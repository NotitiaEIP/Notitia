import AppKit
import NotitiaKit
import SwiftUI

/// Une note ouverte. Une réunion a deux onglets : « Note », modifiable, et « Transcription », verrouillée.
struct NoteEditorView: View {
    @Bindable var model: NoteEditorModel
    @Environment(Workspace.self) private var workspace
    @Environment(RecordingController.self) private var recorder
    @Environment(AppServices.self) private var services
    @FocusState private var isTitleFocused: Bool
    @State private var isTranscriptFolded = false

    private var isRecordingHere: Bool { recorder.isActive && recorder.noteID == model.note.uid }
    private var showsTranscript: Bool { model.pane == .transcript && !model.transcriptBlocks.isEmpty }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header
                    if showsTranscript {
                        transcriptPane
                    } else if isRecordingHere {
                        liveLayout
                    } else {
                        minutes
                        blockList
                        // Zone cliquable sous le dernier bloc.
                        Color.clear
                            .frame(height: model.transcriptBlocks.isEmpty ? 220 : 60)
                            .contentShape(Rectangle())
                            .onTapGesture { if !model.isReadOnly { model.focusEnd() } }
                        if !model.transcriptBlocks.isEmpty { transcriptSection }
                    }
                }
                .frame(maxWidth: isRecordingHere && !showsTranscript ? Metrics.liveWidth : Metrics.readableWidth, alignment: .leading)
                .padding(.horizontal, Spacing.xxl)
                .padding(.top, Spacing.xl)
                .frame(maxWidth: .infinity)
            }
            .scrollContentBackground(.hidden)
            .scrollEdgeEffectStyle(.soft, for: .top)
            .background(Color(nsColor: .textBackgroundColor))
            .onChange(of: model.scrollTarget) {
                guard let target = model.scrollTarget else { return }
                withAnimation(.smooth) { proxy.scrollTo(target, anchor: .top) }
                model.scrollTarget = nil
            }
            // Une note ouverte depuis Actions arrive avec sa cible : on attend que les blocs soient posés.
            .task {
                guard let target = model.scrollTarget else { return }
                try? await Task.sleep(for: .milliseconds(250))
                withAnimation(.smooth) { proxy.scrollTo(target, anchor: .center) }
                model.scrollTarget = nil
            }
        }
        .safeAreaInset(edge: .bottom) {
            GlassEffectContainer(spacing: Spacing.s) {
                VStack(spacing: Spacing.s) {
                    if let generation = model.generation {
                        GenerationBar(model: model, generation: generation)
                            .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                    if isRecordingHere {
                        RecordingBar()
                    } else if !model.transcriptBlocks.isEmpty, let recording = model.note.recordings.max(by: { $0.createdAt < $1.createdAt }), recording.hasAudio {
                        AudioPlayerBar(recording: recording)
                    }
                }
            }
            .padding(.bottom, model.generation != nil || isRecordingHere || !model.transcriptBlocks.isEmpty ? Spacing.l : 0)
            .animation(.smooth, value: model.generation?.id)
        }
        .toolbar { EditorToolbar(model: model) }
        .onChange(of: model.titleFocusToken) { isTitleFocused = true }
        .onChange(of: model.transcriptBlocks.isEmpty) { if model.transcriptBlocks.isEmpty { model.pane = .note } }
        .onAppear {
            if model.note.title.isEmpty, model.blocks.count == 1, model.blocks[0].text.isEmpty {
                isTitleFocused = true
            }
        }
        .onDisappear { model.flush() }
        .navigationTitle(model.note.displayTitle)
        .navigationSubtitle(model.note.folder?.pathDescription ?? "")
    }

    // MARK: En-tête

    private var header: some View {
        VStack(alignment: .leading, spacing: Spacing.s) {
            if model.isReadOnly {
                Label("Cette note est dans la corbeille. Restaurez-la pour la modifier.", systemImage: "trash")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.bottom, Spacing.s)
            }
            TextField("Sans titre", text: Binding(
                get: { model.note.title },
                set: { model.note.title = $0; model.titleChanged() }
            ), axis: .vertical)
            .font(.system(size: 30, weight: .bold))
            .textFieldStyle(.plain)
            .focused($isTitleFocused)
            .disabled(model.isReadOnly)
            .onSubmit { model.focusFirstBlock() }

            Text(metadata)
                .font(.callout)
                .foregroundStyle(.secondary)

            HStack(spacing: Spacing.xs) {
                if model.note.hasRecording {
                    InfoChip(text: String(localized: "Sur ce Mac"), systemImage: "lock")
                    if let retention = audioRetentionText { InfoChip(text: retention) }
                }
                ForEach(model.note.tags.sorted { $0.name < $1.name }) { tag in
                    TagChip(name: tag.name, color: tag.color)
                }
            }
        }
        .padding(.leading, Metrics.gutterWidth)
        .padding(.bottom, Spacing.xl)
    }

    /// « 1 déc. 2026 à 14:02 · 47 min » pour une réunion, la date de modification sinon.
    private var metadata: String {
        let recordings = model.note.recordings
        guard let first = recordings.min(by: { $0.createdAt < $1.createdAt }) else {
            return String(localized: "Modifiée \(model.note.updatedAt.formatted(.relative(presentation: .named)))")
        }
        let start = first.createdAt.formatted(date: .abbreviated, time: .shortened)
        if isRecordingHere { return start + " · " + String(localized: "en cours") }
        let total = recordings.reduce(0) { $0 + $1.duration }
        return start + " · " + total.meetingDuration
    }

    /// « Audio gardé encore 12 jours », d'après la durée choisie dans les réglages.
    private var audioRetentionText: String? {
        guard let latest = model.note.recordings.filter(\.hasAudio).max(by: { $0.createdAt < $1.createdAt }),
              let days = latest.isInCore ? services.core.keepAudio?.days : Preferences.retentionPolicy.audioRetentionDays,
              days > 0 else { return nil }
        let elapsed = Calendar.current.dateComponents([.day], from: latest.createdAt, to: .now).day ?? 0
        let remaining = max(days - elapsed, 0)
        return remaining == 1 ? String(localized: "Audio gardé encore 1 jour") : String(localized: "Audio gardé encore \(remaining) jours")
    }

    // MARK: Note

    /// Le compte rendu de chaque réunion de la note, écrit par le cœur.
    private var minutes: some View {
        ForEach(model.note.recordings.filter { $0.meetingID != nil && $0.uid != recorder.recordingID }.sorted { $0.createdAt < $1.createdAt }) { recording in
            MinutesCard(recording: recording, isReadOnly: model.isReadOnly)
                .id(recording.uid)
                .padding(.leading, Metrics.gutterWidth)
                .padding(.bottom, Spacing.l)
        }
    }

    private var blockList: some View {
        let selected = Set(model.selectedBlockIDs)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(model.noteBlocks) { block in
                BlockRowView(block: block, model: model, number: model.listNumbers[block.id], isSelected: selected.contains(block.id))
                    .id(block.id)
                    .zIndex(model.slashMenu?.blockID == block.id ? 1 : 0)
            }
        }
        .background(BlockSelectionResponder(model: model).frame(width: 0, height: 0))
    }

    /// Pendant l'enregistrement : la transcription en direct à gauche, ses propres notes à droite.
    private var liveLayout: some View {
        HStack(alignment: .top, spacing: Spacing.xl) {
            VStack(alignment: .leading, spacing: Spacing.m) {
                Label("Transcription en direct, non modifiable", systemImage: "waveform")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.secondary)
                ForEach(model.transcriptBlocks.filter { $0.recordingID == recorder.recordingID }) { block in
                    TranscriptBlockView(block: block, model: model, isCompact: true)
                }
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .topLeading)
            .layoutPriority(1)

            VStack(alignment: .leading, spacing: Spacing.s) {
                Text("Mes notes, modifiables")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.leading, Metrics.gutterWidth)
                blockList
                // Cliquer n'importe où dans le cadre place le curseur à la fin des notes.
                Color.clear
                    .frame(maxWidth: .infinity, minHeight: 200)
                    .contentShape(Rectangle())
                    .onTapGesture { model.focusEnd() }
            }
            .padding(Spacing.l)
            .frame(minWidth: 280, maxWidth: 380, alignment: .topLeading)
            .background(Color.notitia.opacity(0.06), in: RoundedRectangle(cornerRadius: Radius.l))
        }
        .padding(.bottom, 120)
    }

    // MARK: Transcription

    /// Sous le compte rendu et les notes : la transcription entière, qu'on peut replier.
    private var transcriptSection: some View {
        VStack(alignment: .leading, spacing: Spacing.m) {
            Button {
                withAnimation(.smooth) { isTranscriptFolded.toggle() }
            } label: {
                HStack(spacing: Spacing.s) {
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(isTranscriptFolded ? 0 : 90))
                        .accessibilityHidden(true)
                    Label("Transcription", systemImage: "lock")
                }
                .font(.headline)
                .foregroundStyle(Color.notitia)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(isTranscriptFolded ? "Afficher la transcription" : "Replier la transcription")
            if !isTranscriptFolded {
                ForEach(model.transcriptBlocks) { block in
                    TranscriptBlockView(block: block, model: model)
                        .id(block.id)
                }
            }
        }
        .padding(.leading, Metrics.gutterWidth)
        .padding(.bottom, 120)
    }

    private var transcriptPane: some View {
        VStack(alignment: .leading, spacing: Spacing.l) {
            Label("Transcription d'origine, non modifiable. Sélectionnez une phrase pour la copier, ou citez-la dans la note.",
                  systemImage: "lock")
                .font(.callout)
                .foregroundStyle(.secondary)
                .padding(.horizontal, Spacing.m)
                .padding(.vertical, Spacing.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: Radius.m))
            ForEach(model.transcriptBlocks) { block in
                TranscriptBlockView(block: block, model: model)
                    .id(block.id)
            }
        }
        .padding(.leading, Metrics.gutterWidth)
        .padding(.bottom, 120)
    }
}

// MARK: - Barre d'outils

struct EditorToolbar: ToolbarContent {
    @Bindable var model: NoteEditorModel
    @Environment(Workspace.self) private var workspace
    @State private var isFormatPanelPresented = false

    var body: some ToolbarContent {
        if !model.transcriptBlocks.isEmpty {
            ToolbarItem(placement: .navigation) {
                Picker("Contenu de la réunion", selection: $model.pane) {
                    Text("Note").tag(NoteEditorModel.Pane.note)
                    Label("Transcription", systemImage: "lock").tag(NoteEditorModel.Pane.transcript)
                }
                .pickerStyle(.segmented)
                .labelStyle(.titleAndIcon)
                .fixedSize()
                .help("La note se modifie, la transcription d'origine reste verrouillée")
            }
        }

        if !model.isReadOnly, model.pane == .note || model.transcriptBlocks.isEmpty {
            ToolbarItemGroup(placement: .primaryAction) {
                SummarizeMenu(model: model)

                Button {
                    isFormatPanelPresented.toggle()
                } label: {
                    Label("Mise en forme", systemImage: "textformat")
                }
                .help("Mise en forme : titres, gras, listes, surlignage")
                .popover(isPresented: $isFormatPanelPresented, arrowEdge: .bottom) {
                    FormatPanel(model: model)
                }

                Button {
                    if model.activeBlock?.kind.hasText == true {
                        model.convertActiveBlock(to: .todo)
                    } else {
                        model.insertBlock(.todo, after: model.noteBlocks.last?.id ?? model.blocks.last?.id ?? UUID())
                    }
                } label: {
                    Label("Ajouter une action", systemImage: "checklist")
                }
                .help("Transformer la ligne en action à suivre (⇧⌘T)")
            }
        }

        ToolbarSpacer(.fixed, placement: .primaryAction)

        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                let markdown = model.minutesAndNoteMarkdown
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(markdown, forType: .string)
            } label: {
                Label("Copier le compte rendu", systemImage: "doc.on.doc")
            }
            .help("Copier le compte rendu et la note en Markdown, pour les coller dans un mail")

            Menu {
                if !model.isReadOnly {
                    Button(model.note.isPinned ? "Désépingler" : "Épingler") { model.note.isPinned.toggle() }
                }
                Button(workspace.isInspectorPresented ? "Masquer les informations" : "Afficher les informations") {
                    workspace.isInspectorPresented.toggle()
                }
                if !model.isReadOnly {
                    Divider()
                    Button("Mettre à la corbeille", role: .destructive) { workspace.trash(model.note) }
                }
            } label: {
                Label("Plus d'options", systemImage: "ellipsis")
            }
            .menuIndicator(.hidden)
            .help("Plus d'options")
        }
    }
}

/// Bouton « Résumer » : les mêmes actions que l'inspecteur, à portée de main.
struct SummarizeMenu: View {
    let model: NoteEditorModel
    @Environment(Workspace.self) private var workspace

    var body: some View {
        Menu {
            Button {
                model.run(.summary(focus: []))
            } label: {
                Label("Résumé, décisions et actions", systemImage: "text.badge.star")
            }
            Button {
                model.run(.keywords)
            } label: {
                Label("Mots-clés", systemImage: "key")
            }
            Button {
                model.run(.mindMap(focus: []))
            } label: {
                Label("Carte mentale", systemImage: "point.3.connected.trianglepath.dotted")
            }
            Divider()
            Button("Synthèse sur mes mots-clés…") { workspace.isInspectorPresented = true }
        } label: {
            Label("Résumer", systemImage: "sparkles")
                .labelStyle(.titleAndIcon)
        }
        .menuIndicator(.hidden)
        .tint(.notitia)
        .disabled(model.isGenerating)
        .help("Résumer sur ce Mac : le résultat s'ajoute à la note et reste modifiable")
    }
}

/// Panneau « Mise en forme » : type de bloc, style du texte, liste et surlignage.
struct FormatPanel: View {
    let model: NoteEditorModel

    private let kinds: [(BlockKind, LocalizedStringKey)] = [
        (.heading1, "Titre"), (.heading2, "Sous-titre"), (.paragraph, "Texte"), (.quote, "Citation"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.s) {
            HStack(spacing: Spacing.xs) {
                ForEach(kinds, id: \.0) { item in
                    Button {
                        model.convertActiveBlock(to: item.0)
                    } label: {
                        Text(item.1)
                            .font(item.0 == .heading1 ? .callout.bold() : item.0 == .quote ? .callout.italic() : .callout)
                            .frame(maxWidth: .infinity, minHeight: 26)
                    }
                    .buttonStyle(.bordered)
                    .tint(model.activeBlock?.kind == item.0 ? Color.notitia : nil)
                }
            }
            .disabled(model.activeBlock?.kind.hasText != true)

            HStack(spacing: Spacing.xs) {
                styleButton("Gras (⌘B)", systemImage: "bold") { TextCommand.send(.bold) }
                styleButton("Italique (⌘I)", systemImage: "italic") { TextCommand.send(.italic) }
                styleButton("Souligné (⌘U)", systemImage: "underline") { TextCommand.send(.underline) }
                styleButton("Barré (⇧⌘X)", systemImage: "strikethrough") { TextCommand.send(.strikethrough) }
                styleButton("Liste à puces (⇧⌘8)", systemImage: "list.bullet") { model.convertActiveBlock(to: .bulleted) }
                styleButton("Surligner", systemImage: "highlighter") { TextCommand.sendHighlight(.purple) }
                styleButton("Lien (⇧⌘L)", systemImage: "link") { TextCommand.sendLink() }
            }
        }
        .padding(Spacing.m)
        .frame(width: 340)
    }

    private func styleButton(_ help: LocalizedStringKey, systemImage: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .frame(maxWidth: .infinity, minHeight: 26)
        }
        .buttonStyle(.bordered)
        .help(help)
        .accessibilityLabel(help)
    }
}

/// Pastille d'information grise sous le titre (« Sur ce Mac »).
struct InfoChip: View {
    let text: String
    var systemImage: String?

    var body: some View {
        HStack(spacing: Spacing.xs) {
            if let systemImage { Image(systemName: systemImage) }
            Text(text)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, Spacing.s)
        .padding(.vertical, 3)
        .background(.quaternary.opacity(0.6), in: Capsule())
    }
}

extension TimeInterval {
    /// « 47 min », « 1 h 05 ».
    var meetingDuration: String {
        guard self >= 60 else { return String(localized: "moins d'une minute") }
        return Duration.seconds(self).formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))
    }
}
