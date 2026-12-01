import Foundation

/// Passage trouvé pour une question posée à « Demander à Notitia ».
public struct QuestionMatch: Hashable, Sendable {
    /// Phrase qui contient le plus de mots de la question.
    public var passage: String
    /// Nombre de mots de la question présents dans le passage (et le titre, qui compte double).
    public var score: Int
}

/// Recherche pour une question écrite en langage courant : on garde les mots qui portent le sens
/// (« décidé », « démo ») et on cite la phrase de la réunion qui en contient le plus. Logique pure, testée.
public enum QuestionSearch {
    /// Mots trop courants pour aider à trouver une réunion.
    static let stopWords: Set<String> = [
        "les", "des", "une", "est", "que", "qui", "quoi", "quel", "quelle", "quels", "quelles", "pour", "par", "sur",
        "dans", "avec", "sans", "aux", "ont", "été", "etait", "avait", "fait", "faire", "dit", "ete", "nous", "vous",
        "ils", "elles", "elle", "lui", "leur", "leurs", "mon", "mes", "ton", "tes", "son", "ses", "notre", "nos",
        "votre", "vos", "cette", "ces", "cet", "comment", "pourquoi", "quand", "combien", "est-ce", "qu'a",
        "qu'est", "qu'on", "t-on", "a-t-on", "on", "the", "and", "what", "plus", "tout", "tous", "toutes", "entre",
        "derniere", "dernier", "semaine", "aujourd'hui", "hier", "doit", "doivent", "peut", "faut", "chose", "ici",
    ].reduce(into: Set<String>()) { $0.insert(NoteSearch.fold($1)) }

    /// Mots de la question qui servent à chercher, sans doublon, dans l'ordre.
    public static func terms(_ question: String) -> [String] {
        var seen = Set<String>()
        return NoteSearch.fold(question)
            .split { !($0.isLetter || $0.isNumber) }
            .map(String.init)
            .filter { $0.count >= 3 && !stopWords.contains($0) && seen.insert($0).inserted }
    }

    /// Meilleur passage de `body` pour ces mots, ou `nil` si ni le titre ni le texte n'en contiennent.
    public static func match(title: String, body: String, terms: [String]) -> QuestionMatch? {
        guard !terms.isEmpty else { return nil }
        let foldedTitle = NoteSearch.fold(title)
        let titleScore = terms.filter { foldedTitle.contains($0) }.count * 2

        var best: (passage: String, score: Int)?
        for sentence in sentences(body) {
            let folded = NoteSearch.fold(sentence)
            let score = terms.filter { folded.contains($0) }.count
            if score > (best?.score ?? 0) { best = (sentence, score) }
        }
        let total = titleScore + (best?.score ?? 0)
        guard total > 0 else { return nil }
        let fallback = sentences(body).first ?? ""
        return QuestionMatch(passage: best?.passage ?? fallback, score: total)
    }

    static func sentences(_ text: String) -> [String] {
        var result: [String] = []
        text.enumerateSubstrings(in: text.startIndex..., options: .bySentences) { substring, _, _, _ in
            let sentence = (substring ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !sentence.isEmpty { result.append(sentence) }
        }
        return result
    }
}
