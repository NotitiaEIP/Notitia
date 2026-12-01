import Foundation
import NaturalLanguage
import Testing

// Temporary: prints NaturalLanguage scores on the CI Mac to pick a test sentence for #83.
@Suite("Sonde ton")
struct ToneScoreProbeTests {
    @Test func scores() {
        let sentences = [
            "C'est inacceptable, ce retard est une catastrophe et ce travail est bâclé.",
            "C'est une catastrophe, ce travail est nul et je suis furieux.",
            "C'est horrible, nul, catastrophique, je déteste ce travail.",
            "Ce projet est un désastre total, tout est raté et c'est honteux.",
            "Je suis très déçu, c'est vraiment mauvais et inacceptable.",
            "C'est terrible, affreux et lamentable.",
            "La réunion reprend à quatorze heures dans la salle B du deuxième étage.",
        ]
        for sentence in sentences {
            let tagger = NLTagger(tagSchemes: [.sentimentScore])
            tagger.string = sentence
            tagger.setLanguage(.french, range: sentence.startIndex..<sentence.endIndex)
            let (tag, _) = tagger.tag(at: sentence.startIndex, unit: .paragraph, scheme: .sentimentScore)
            print("TONE-PROBE \(tag?.rawValue ?? "nil") | \(sentence)")
        }
    }
}
