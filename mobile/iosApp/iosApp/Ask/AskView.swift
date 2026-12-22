import SwiftUI
import UIKit
import Shared

// « Demander à Notitia »: questions about the meetings, answered on this iPhone, each claim with its sources.
struct AskView: View {
    let store: PhoneStore
    // nil for a new conversation, not kept until its first question.
    @State private var current: UUID?
    @State private var draft = ""
    @State private var historyShown = false
    @FocusState private var focused: Bool

    private var exchanges: [Exchange] {
        store.conversations.first { $0.id == current }?.exchanges ?? []
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 20) {
                    if exchanges.isEmpty {
                        welcome
                    }
                    ForEach(exchanges) { exchange in
                        ExchangeView(exchange: exchange, onFollowUp: ask)
                            .id(exchange.id)
                    }
                    Label("Réponses calculées sur cet iPhone, à partir de vos réunions. Vérifiez les sources.", systemImage: "lock")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                .padding(20)
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: exchanges.count) {
                if let last = exchanges.last { withAnimation { proxy.scrollTo(last.id, anchor: .top) } }
            }
        }
        .safeAreaInset(edge: .bottom) { composer }
        .navigationTitle(store.conversations.first { $0.id == current }?.title ?? "Demander à Notitia")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: String.self) { id in
            NoteView(store: store, meetingId: id)
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button("Historique des conversations", systemImage: "clock.arrow.circlepath") { historyShown = true }
                    .disabled(store.conversations.isEmpty)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button("Nouvelle conversation", systemImage: "square.and.pencil") {
                    current = nil
                    focused = true
                }
                .disabled(exchanges.isEmpty)
            }
        }
        .sheet(isPresented: $historyShown) {
            ConversationHistory(store: store, current: $current)
        }
    }

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 12) {
            Image(systemName: "sparkle.magnifyingglass")
                .font(.largeTitle)
                .foregroundStyle(Color.notitia)
            Text("Posez une question sur vos réunions")
                .font(.title2.bold())
            ForEach(["Qu’a-t-on décidé pour la démo ?", "Qui doit faire quoi cette semaine ?"], id: \.self) { example in
                Button(example) { ask(example) }
                    .buttonStyle(.bordered)
                    .tint(.notitia)
            }
        }
        .padding(.top, 24)
    }

    private var composer: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField("Demander à Notitia", text: $draft, axis: .vertical)
                .lineLimit(1...5)
                .focused($focused)
                .submitLabel(.send)
                .onSubmit { ask(draft) }
                .padding(.vertical, 12)
                .padding(.leading, 18)
            Button { ask(draft) } label: {
                Image(systemName: "arrow.up")
                    .font(.body.bold())
                    .foregroundStyle(.white)
                    .frame(width: 36, height: 36)
                    .background(canSend ? Color.notitia : Color(uiColor: .systemGray3), in: Circle())
            }
            .disabled(!canSend)
            .accessibilityLabel("Envoyer la question")
            .padding(6)
        }
        .glassCapsule()
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
    }

    private var canSend: Bool { !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private func ask(_ text: String) {
        let question = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty else { return }
        draft = ""
        let exchange = Exchange(question: question)
        if let index = store.conversations.firstIndex(where: { $0.id == current }) {
            var conversation = store.conversations.remove(at: index)
            conversation.exchanges.append(exchange)
            store.conversations.insert(conversation, at: 0)
        } else {
            let conversation = Conversation(exchanges: [exchange])
            store.conversations.insert(conversation, at: 0)
            current = conversation.id
        }
        let conversationId = current
        store.phone.ask(question: question) { reply in
            MainActor.assumeIsolated {
                guard let c = store.conversations.firstIndex(where: { $0.id == conversationId }),
                      let e = store.conversations[c].exchanges.firstIndex(where: { $0.id == exchange.id })
                else { return }
                store.conversations[c].exchanges[e].reply = reply
            }
        }
    }
}

private struct ExchangeView: View {
    let exchange: Exchange
    let onFollowUp: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(exchange.question)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 20))
                .frame(maxWidth: .infinity, alignment: .trailing)

            if let reply = exchange.reply {
                if let answer = reply.answer {
                    answered(answer, reply)
                } else {
                    Text(problem(reply)).foregroundStyle(.secondary)
                }
            } else {
                Label("Je cherche dans vos réunions…", systemImage: "ellipsis")
                    .foregroundStyle(.secondary)
                    .symbolEffect(.variableColor.iterative)
            }
        }
    }

    @ViewBuilder
    private func answered(_ answer: AnswerRow, _ reply: AskReply) -> some View {
        if reply.kind == .found {
            Text(reply.count == 1 ? "1 passage trouvé dans vos réunions." : "\(reply.count) passages trouvés dans vos réunions.")
        } else {
            answerText(answer)
                .textSelection(.enabled)
        }
        if !answer.sources.isEmpty {
            Text(reply.kind == .found ? "Passages" : "Sources")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(Array(answer.sources.enumerated()), id: \.offset) { index, source in
                        NavigationLink(value: source.meetingId) { SourceCard(number: index + 1, source: source) }
                            .buttonStyle(.plain)
                    }
                }
            }
        }
        if reply.kind == .answered {
            HStack {
                Button("Copier", systemImage: "doc.on.doc") {
                    UIPasteboard.general.string = answer.parts.map(\.text).joined()
                }
                ForEach(answer.followUps, id: \.self) { followUp in
                    Button(followUp) { onFollowUp(followUp) }
                }
            }
            .buttonStyle(.bordered)
            .font(.footnote)
        }
    }

    private func problem(_ reply: AskReply) -> String {
        switch reply.kind {
        case .unavailable:
            "Cet iPhone ne peut pas encore répondre aux questions. L’état des modèles est dans les Réglages de Notitia. Vous pouvez déjà chercher un mot de vos réunions."
        case .failed:
            "Notitia n’a pas pu répondre cette fois. Reposez la question."
        default:
            switch reply.count {
            case 0: "Je n’ai rien trouvé dans vos réunions pour répondre à cette question."
            case 1: "Je n’ai rien trouvé pour l’instant. Une réunion est encore en préparation."
            default: "Je n’ai rien trouvé pour l’instant. \(reply.count) réunions sont encore en préparation."
            }
        }
    }

    // Each claim followed by the number of its source, in violet.
    private func answerText(_ answer: AnswerRow) -> Text {
        answer.parts.reduce(Text("")) { text, part in
            let claim = text + Text(part.text)
            guard part.source >= 0 else { return claim }
            return claim + Text(" \(part.source + 1)").font(.caption.bold()).foregroundStyle(Color.notitia).baselineOffset(4)
        }
    }
}

private struct SourceCard: View {
    let number: Int
    let source: SourceRow

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text("\(number)")
                    .font(.caption.bold())
                    .foregroundStyle(Color.notitia)
                    .frame(minWidth: 20, minHeight: 20)
                    .background(Color.notitia.opacity(0.12), in: Capsule())
                Text(Duration.milliseconds(source.atMs), format: .time(pattern: .minuteSecond))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Text(source.meetingTitle ?? "Réunion")
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
            (Text(source.speaker.isEmpty ? "" : source.speaker + " ").bold() + Text("« \(source.text) »"))
                .font(.footnote)
                .foregroundStyle(.secondary)
                .lineLimit(3)
        }
        .frame(width: 236, alignment: .leading)
        .padding(12)
        .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 18))
    }
}

// Every conversation of this session, newest first: open one to go on, swipe to delete, search their questions.
private struct ConversationHistory: View {
    let store: PhoneStore
    @Binding var current: UUID?
    @State private var query = ""
    @Environment(\.dismiss) private var dismiss

    private var shown: [Conversation] {
        let words = query.trimmingCharacters(in: .whitespaces)
        guard !words.isEmpty else { return store.conversations }
        return store.conversations.filter { conversation in
            conversation.exchanges.contains { $0.question.localizedStandardContains(words) }
        }
    }

    var body: some View {
        NavigationStack {
            List {
                ForEach(shown) { conversation in
                    Button {
                        current = conversation.id
                        dismiss()
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(alignment: .firstTextBaseline) {
                                Text(conversation.title).font(.headline).lineLimit(1)
                                Spacer(minLength: 8)
                                Text(conversation.startedAt.formatted(.dateTime.hour().minute().locale(.app)))
                                    .font(.subheadline)
                                    .foregroundStyle(.secondary)
                            }
                            Text(summary(conversation))
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                        }
                    }
                    .foregroundStyle(.primary)
                    .swipeActions {
                        Button("Supprimer", systemImage: "trash", role: .destructive) {
                            store.conversations.removeAll { $0.id == conversation.id }
                            if current == conversation.id { current = nil }
                        }
                    }
                }
            }
            .overlay {
                if shown.isEmpty && !query.isEmpty {
                    ContentUnavailableView.search(text: query)
                }
            }
            .searchable(text: $query, prompt: "Rechercher dans les conversations")
            .navigationTitle("Conversations")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("OK") { dismiss() }
                }
                ToolbarItem(placement: .topBarLeading) {
                    Button("Nouvelle conversation", systemImage: "square.and.pencil") {
                        current = nil
                        dismiss()
                    }
                }
            }
            .safeAreaInset(edge: .bottom) {
                Text("Les conversations restent sur cet iPhone, le temps que l’app est ouverte.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding()
            }
        }
    }

    private func summary(_ conversation: Conversation) -> String {
        let count = conversation.exchanges.count
        let answer = conversation.exchanges.last?.reply?.answer?.parts.map(\.text).joined() ?? ""
        let questions = count == 1 ? "1 question" : "\(count) questions"
        return answer.isEmpty ? questions : "\(questions) · \(answer)"
    }
}
