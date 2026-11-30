// The words a measure compares, shared by examples/hearing.rs and tests/whisper.rs: lower case, no punctuation, an
// apostrophe kept with the word it ends (« d' écrivains »), as the references of a corpus are written.

pub fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace(['’', '-'], " ").replace('\'', "' ");
    let kept = lower.split(|letter: char| !(letter.is_alphanumeric() || letter == '\''));
    kept.filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

// The words to change, add or take out to make one text the other: errors of the words said over the words said is the
// rate of a model.
pub fn distance(said: &[String], heard: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (at, word) in said.iter().enumerate() {
        let mut before = row[0];
        row[0] = at + 1;
        for (other_at, other) in heard.iter().enumerate() {
            let next = (row[other_at + 1] + 1).min(row[other_at] + 1).min(before + usize::from(word != other));
            before = row[other_at + 1];
            row[other_at + 1] = next;
        }
    }
    row[heard.len()]
}
