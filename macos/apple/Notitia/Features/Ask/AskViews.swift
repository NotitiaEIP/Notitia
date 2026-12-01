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
            ForEach(ask.conversations) { conversation in
                VStack(alignment: .leading, spacing: 2) {
                    Text(conversation.title)
                        .font(.headline)
                        .lineLimit(1)
                    Text(preview(of: conversation))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
                .padding(.vertical, Spacing.xs)
                .tag(conversation.id)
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

    private func preview(of conversation: AskConversation) -> String {
        guard let last = conversation.exchanges.last else { return conversation.createdAt.formatted(date: .omitted, time: .shortened) }
        return last.sources.isEmpty
            ? String(localized: "Rien trouvé")
            : last.sources.count == 1 ? String(localized: "1 source") : String(localized: "\(last.sources.count) sources")
    }
}

/// Colonne de droite : les questions et les passages trouvés, avec leur source.
struct AskConversationView: View {
    @Environment(Workspace.self) private var workspace
    @FocusState private var isFieldFocused: Bool

    private let suggestions: [String] = [
        String(localized: "Qu'a-t-on décidé pour la démo ?"),
        String(localized: "Qui doit envoyer le compte rendu ?"),
        String(localized: "Quand a-t-on parlé du budget ?"),
        String(localized: "Quelles questions restent ouvertes ?"),
    ]

    var body: some View {
        @Bindable var ask = workspace.ask
        let exchanges = ask.selected?.exchanges ?? []
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.xl) {
                    if exchanges.isEmpty {
                        emptyState
                    } else {
                        ForEach(exchanges) { exchange in
                            exchangeView(exchange).id(exchange.id)
                        }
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
        .background(Color(nsColor: .textBackgroundColor))
        .safeAreaInset(edge: .bottom) { inputBar }
        .navigationTitle("Demander à Notitia")
        .navigationSubtitle("Dans toutes les réunions et les notes")
        .onAppear { isFieldFocused = true }
    }

    private var emptyState: some View {
        VStack(alignment: .leading, spacing: Spacing.m) {
            Text("Que voulez-vous retrouver ?")
                .font(.system(size: 26, weight: .bold))
            Text("Posez une question sur vos réunions et vos notes. Notitia cite les passages qui en parlent, et tout se passe sur ce Mac.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            FlowLayout(spacing: Spacing.s).callAsFunction {
                ForEach(suggestions, id: \.self) { suggestion in
                    Button(suggestion) { send(suggestion) }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                }
            }
        }
        .padding(.top, Spacing.xxl)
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

            if exchange.sources.isEmpty {
                Text("Je n'ai rien trouvé dans vos réunions et vos notes. Essayez avec d'autres mots, par exemple un nom ou un sujet.")
                    .foregroundStyle(.secondary)
            } else {
                Text(exchange.sources.count == 1 ? "Une note en parle :" : "\(exchange.sources.count) notes en parlent :")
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
        workspace.ask.ask(question, in: workspace.context)
    }

    private func copy(_ exchange: AskExchange) {
        let text = ([exchange.question] + exchange.sources.map { "\($0.noteTitle) : « \($0.passage) »" }).joined(separator: "\n")
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
