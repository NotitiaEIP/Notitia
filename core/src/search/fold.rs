// One character for one: what is found in the folded text is at the same place in the text, counted in characters.
// Lower case, the accents of French taken away, and the curly apostrophe of the transcription made the straight one of
// the keyboards.
pub(crate) fn fold(text: &str) -> String {
    text.chars().map(folded).collect()
}

// The words of a folded text, whatever the spaces between them, the narrow ones of French included.
pub(crate) fn words(folded: &str) -> Vec<&str> {
    folded.split_whitespace().collect()
}

pub(crate) fn folded(letter: char) -> char {
    // Most letters of a meeting: their small letter needs none of the tables of Unicode.
    if letter.is_ascii() {
        return letter.to_ascii_lowercase();
    }
    // A capital whose small letter takes two characters (İ) stays as it is: one for one.
    let mut lower = letter.to_lowercase();
    let lower = match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => letter,
    };
    match lower {
        'à' | 'â' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ÿ' => 'y',
        '’' => '\'',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_drops_case_and_accents_but_keeps_the_length() {
        assert_eq!(fold("Démo"), "demo");
        assert_eq!(fold("Ça a été très élevé"), "ca a ete tres eleve");
        assert_eq!(fold("l’app"), "l'app");
        for text in ["À Noël, l’équipe était là", "İstanbul", "ŒUVRE ÉTÉ", "😀 budget"] {
            assert_eq!(fold(text).chars().count(), text.chars().count(), "{text}");
        }
    }

    #[test]
    fn words_are_cut_at_every_space() {
        assert_eq!(words("  budget\u{a0}domaine\u{202f}2026\tdemo \n"), ["budget", "domaine", "2026", "demo"]);
        assert!(words("   ").is_empty());
    }
}
