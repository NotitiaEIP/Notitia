import AppKit
import NotitiaKit
import SwiftData
import SwiftUI

/// Colonne du milieu : l'historique des conversations de la session.
struct AskHistoryView: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        @Bindable var ask = workspace.ask
        List(selection: $ask.selectedID) {
            ForEach(NoteDateSection.grouped(ask.conversations, date: \.createdAt)) { group in
                Section(group.section.title) {
                    ForEach(group.items) { conversation in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(alignment: .firstTextBaseline, spacing: Spacing.s) {
                                Text(conversation.title)
                                    .font(.body.weight(.semibold))
                                    .lineLimit(1)
                                Spacer(minLength: Spacing.xs)
                                Text(conversation.createdAt.formatted(date: .omitted, time: .shortened))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                    .monospacedDigit()
                            }
                            Text(preview(of: conversation))
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .lineLimit(2, reservesSpace: true)
                        }
                        .padding(.vertical, Spacing.s)
                        .padding(.horizontal, Spacing.xs)
                        .tag(conversation.id)
                    }
                }
            }
        }
        .listStyle(.inset)
        .overlay {
            if ask.conversations.isEmpty {
                ContentUnavailableView("Aucune conversation", systemImage: "bubble.left.and.text.bubble.right",
                                       description: Text("Vos questions de cette session apparaissent ici."))
            }
        }
        .navigationTitle("Conversations")
        .toolbar {
            ToolbarItem {
                Button {
                    ask.newConversation()
                } label: {
                    Label("Nouvelle conversation", systemImage: "square.and.pencil")
                }
                .help("Nouvelle conversation")
            }
        }
    }

    /// Début du premier passage cité, comme l'aperçu d'un message.
    private func preview(of conversation: AskConversation) -> String {
        guard let last = conversation.exchanges.last else { return String(localized: "Aucune question pour l'instant") }
        if last.isSearching { return String(localized: "Recherche en cours…") }
        if let answer = last.answer { return answer }
        guard let first = last.sources.first else { return String(localized: "Rien trouvé dans vos réunions") }
        return "\(first.noteTitle) : \(first.passage)"
    }
}

/// Colonne de droite : les questions et les passages trouvés, avec leur source.
struct AskConversationView: View {
    @Environment(Workspace.self) private var workspace
    @FocusState private var isFieldFocused: Bool

    private let suggestions: [(text: String, symbol: String)] = [
        (String(localized: "Qu'a-t-on décidé pour la démo ?"), "checkmark.seal"),
        (String(localized: "Qui doit envoyer le compte rendu ?"), "person"),
        (String(localized: "Quand a-t-on parlé du budget ?"), "calendar"),
        (String(localized: "Quelles questions restent ouvertes ?"), "questionmark.bubble"),
    ]

    var body: some View {
        let exchanges = workspace.ask.selected?.exchanges ?? []
        Group {
            if exchanges.isEmpty {
                emptyState
            } else {
                conversation(exchanges)
            }
        }
        .background(Color(nsColor: .textBackgroundColor))
        .safeAreaInset(edge: .bottom) { inputBar }
        .navigationTitle("Demander à Notitia")
        .navigationSubtitle("Dans toutes les réunions et les notes")
        .onAppear { isFieldFocused = true }
    }

    private func conversation(_ exchanges: [AskExchange]) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.xl) {
                    ForEach(exchanges) { exchange in
                        exchangeView(exchange).id(exchange.id)
                    }
                }
                .frame(maxWidth: Metrics.readableWidth, alignment: .leading)
                .padding(.horizontal, Spacing.xxl)
                .padding(.top, Spacing.xl)
                .padding(.bottom, 120)
                .frame(maxWidth: .infinity)
            }
            .scrollEdgeEffectStyle(.soft, for: .bottom)
            .onChange(of: exchanges.last?.id) {
                if let id = exchanges.last?.id { withAnimation(.smooth) { proxy.scrollTo(id, anchor: .top) } }
            }
        }
    }

    private var emptyState: some View {
        VStack(spacing: Spacing.l) {
            Image(systemName: "sparkles")
                .font(.system(size: 26, weight: .medium))
                .foregroundStyle(Color.notitia)
                .frame(width: 64, height: 64)
                .glassEffect(.regular.tint(Color.notitia.opacity(0.15)), in: Circle())
                .accessibilityHidden(true)
            VStack(spacing: Spacing.s) {
                Text("Que voulez-vous retrouver ?")
                    .font(.system(size: 26, weight: .bold))
                Text("Posez une question sur vos réunions et vos notes. Notitia cite les passages qui en parlent, et tout se passe sur ce Mac.")
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(width: 520)
            }
            // Grille fixe de 2 × 2 cartes, à hauteur fixe : une grille paresseuse à hauteur variable relançait
            // la mise en page de la fenêtre en boucle (exception « Update Constraints in Window »).
            Grid(horizontalSpacing: Spacing.s, verticalSpacing: Spacing.s) {
                ForEach(0..<2, id: \.self) { row in
                    GridRow {
                        ForEach(suggestions[(row * 2)..<(row * 2 + 2)], id: \.text) { suggestion in
                            suggestionCard(suggestion)
                        }
                    }
                }
            }
            .padding(.top, Spacing.s)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func suggestionCard(_ suggestion: (text: String, symbol: String)) -> some View {
        Button {
            send(suggestion.text)
        } label: {
            HStack(spacing: Spacing.m) {
                Image(systemName: suggestion.symbol)
                    .foregroundStyle(Color.notitia)
                    .frame(width: 18)
                Text(suggestion.text)
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, Spacing.m)
            .frame(width: 300, height: 52)
            .contentShape(RoundedRectangle(cornerRadius: Radius.l))
            .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: Radius.l))
            .overlay(RoundedRectangle(cornerRadius: Radius.l).strokeBorder(.separator.opacity(0.5)))
        }
        .buttonStyle(.plain)
    }

    private func exchangeView(_ exchange: AskExchange) -> some View {
        VStack(alignment: .leading, spacing: Spacing.m) {
            Text(exchange.question)
                .font(.body.weight(.medium))
                .padding(.horizontal, Spacing.l)
                .padding(.vertical, Spacing.s)
                .background(Color.notitia.opacity(0.12), in: RoundedRectangle(cornerRadius: Radius.l))
                .frame(maxWidth: .infinity, alignment: .trailing)
                .textSelection(.enabled)

            if let answer = exchange.answer {
                Text(answer)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if exchange.isSearching {
                HStack(spacing: Spacing.s) {
                    ProgressView().controlSize(.small)
                    Text("Recherche dans vos réunions et vos notes…").foregroundStyle(.secondary)
                }
            } else if exchange.sources.isEmpty {
                Text("Je n'ai rien trouvé dans vos réunions et vos notes. Essayez avec d'autres mots, par exemple un nom ou un sujet.")
                    .foregroundStyle(.secondary)
            } else {
                Text(exchange.sources.count == 1 ? "Un passage en parle :" : "\(exchange.sources.count) passages en parlent :")
                VStack(alignment: .leading, spacing: Spacing.s) {
                    ForEach(Array(exchange.sources.enumerated()), id: \.element.id) { index, source in
                        sourceCard(source, number: index + 1)
                    }
                }
                HStack {
                    Button("Copier") { copy(exchange) }
                }
                .buttonStyle(.borderless)
                .font(.callout)
            }
        }
    }

    private func sourceCard(_ source: AskSource, number: Int) -> some View {
        Button {
            workspace.open(noteID: source.noteID)
        } label: {
            HStack(alignment: .top, spacing: Spacing.m) {
                Text("\(number)")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(Color.notitia)
                    .frame(width: 20, height: 20)
                    .background(Color.notitia.opacity(0.14), in: Circle())
                VStack(alignment: .leading, spacing: Spacing.xs) {
                    HStack(spacing: Spacing.xs) {
                        if source.isMeeting { Image(systemName: "waveform").foregroundStyle(Color.notitia) }
                        Text(source.noteTitle).font(.headline)
                        Text("· \(source.date.noteListFormatted)").foregroundStyle(.secondary)
                    }
                    Text("« \(source.passage) »")
                        .foregroundStyle(.primary)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(Spacing.m)
            .contentShape(Rectangle())
            .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: Radius.m))
        }
        .buttonStyle(.plain)
        .help("Ouvrir la note")
    }

    private var inputBar: some View {
        @Bindable var ask = workspace.ask
        return HStack(spacing: Spacing.s) {
            TextField("Demander à Notitia", text: $ask.draft)
                .textFieldStyle(.plain)
                .font(.body)
                .focused($isFieldFocused)
                .onSubmit { send(ask.draft) }
            Text("↩ pour envoyer")
                .font(.caption)
                .foregroundStyle(.secondary)
            Button {
                send(ask.draft)
            } label: {
                Image(systemName: "arrow.up")
                    .fontWeight(.semibold)
                    .frame(width: 14, height: 14)
            }
            .buttonStyle(.glassProminent)
            .buttonBorderShape(.circle)
            .tint(.notitia)
            .disabled(ask.draft.trimmingCharacters(in: .whitespaces).isEmpty)
            .accessibilityLabel("Envoyer la question")
        }
        .padding(.leading, Spacing.l)
        .padding(.trailing, Spacing.s)
        .padding(.vertical, Spacing.s)
        .glassEffect(.regular, in: Capsule())
        .frame(maxWidth: Metrics.readableWidth)
        .padding(.horizontal, Spacing.xxl)
        .padding(.bottom, Spacing.l)
    }

    private func send(_ question: String) {
        workspace.ask.ask(question, in: workspace)
    }

    private func copy(_ exchange: AskExchange) {
        let text = ([exchange.question] + [exchange.answer].compactMap { $0 } + exchange.sources.map { "\($0.noteTitle) : « \($0.passage) »" }).joined(separator: "\n")
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
