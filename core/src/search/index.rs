use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::Passage;
use crate::format::versioned;

// The search file of a meeting, once the store has opened its seal (src/library/store.rs):
// - the length of the head, 4 bytes little-endian;
// - the head, JSON: {"version":1,"engine":…,"dimensions":…,"passages":[{"atMs":…,"speaker":…,"text":…}]};
// - the vectors, passage after passage, each brought to a length of 1 then held in one signed byte a dimension, times
//   127: the order of the scores at a quarter of the size of floats (docs/adr/0023-recherche.md).

pub(crate) const VERSION: u32 = 1;
// Past the vectors of every embedding model a phone runs: a head that says more is damaged.
const MOST_DIMENSIONS: usize = 4_096;
const LENGTH_BYTES: usize = 4;
const SCALE: f64 = 127.0;

#[derive(Serialize, Deserialize)]
struct Head {
    engine: String,
    // 0 without a passage: no vector says it.
    dimensions: usize,
    passages: Vec<Passage>,
}

// No Debug: it holds the words of a meeting (product rule 1).
pub(crate) struct Index {
    head: Head,
    // `dimensions` bytes a passage, in the order of the passages.
    vectors: Vec<i8>,
}

impl Index {
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let head = versioned::encode(&self.head, VERSION)?;
        let length = u32::try_from(head.len()).ok()?;
        let mut bytes = Vec::with_capacity(LENGTH_BYTES + head.len() + self.vectors.len());
        bytes.extend(length.to_le_bytes());
        bytes.extend(head);
        bytes.extend(self.vectors.iter().flat_map(|value| value.to_le_bytes()));
        Some(bytes)
    }

    // None for a file damaged, of another version, or whose vectors do not fit its passages: it is made again.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (length, rest) = bytes.split_first_chunk::<LENGTH_BYTES>()?;
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (head, vectors) = (rest.get(..length)?, rest.get(length..)?);
        let head: Head = versioned::decode(head, VERSION)?;
        let fits = head.dimensions <= MOST_DIMENSIONS
            && (head.dimensions == 0) == head.passages.is_empty()
            && head.passages.len().checked_mul(head.dimensions) == Some(vectors.len());
        fits.then(|| Self { head, vectors: vectors.iter().map(|byte| i8::from_le_bytes([*byte])).collect() })
    }

    #[cfg(test)]
    pub(crate) fn engine(&self) -> &str {
        &self.head.engine
    }

    #[cfg(test)]
    pub(crate) fn passages(&self) -> &[Passage] {
        &self.head.passages
    }

    // Each passage with how close it is to `question`, a vector held as those of the passages are: none for a vector of
    // another size, which another model made. At most 4,096 products of 127 by 127: far from what an i32 holds.
    pub(crate) fn scores<'a>(&'a self, question: &'a [i8]) -> impl Iterator<Item = (&'a Passage, i32)> + 'a {
        let fits = question.len() == self.head.dimensions;
        let score = move |vector: &[i8]| vector.iter().zip(question).map(|(a, b)| i32::from(*a) * i32::from(*b)).sum();
        self.vectors().filter(move |_| fits).map(move |(passage, vector)| (passage, score(vector)))
    }

    // Each passage with its vector.
    fn vectors(&self) -> impl Iterator<Item = (&Passage, &[i8])> {
        self.head.passages.iter().zip(self.vectors.chunks_exact(self.head.dimensions.max(1)))
    }
}

// The vectors of the passages of a meeting, made batch after batch: one engine call a step (ADR 0012).
pub(crate) struct Building {
    engine: String,
    passages: Vec<Passage>,
    vectors: Vec<Option<Vec<i8>>>,
    // Of the vectors the engine gave since the start: every batch gives the same.
    dimensions: Option<usize>,
}

impl Building {
    // A passage whose text a file of before holds, made by the same engine, takes its vector from it: a line retyped
    // makes one passage again, not a hundred. From one file alone, so that every vector taken has one size.
    pub(crate) fn new(engine: &str, passages: Vec<Passage>, before: &[Index]) -> Self {
        let before = before.iter().find(|index| index.head.engine == engine);
        let known: HashMap<&str, &[i8]> = before
            .into_iter()
            .flat_map(Index::vectors)
            .map(|(passage, vector)| (passage.text.as_str(), vector))
            .collect();
        let vectors = passages.iter().map(|passage| known.get(passage.text.as_str()).map(|vector| vector.to_vec()));
        Self { engine: engine.to_owned(), vectors: vectors.collect(), passages, dimensions: None }
    }

    // The texts of the next batch: the first passages without a vector, in their order.
    pub(crate) fn next(&self, most: usize) -> Vec<&str> {
        self.missing(most).filter_map(|at| self.passages.get(at)).map(|passage| passage.text.as_str()).collect()
    }

    // The vectors of the batch `next` gave, in its order. false, and nothing kept, for what an engine never gives: a
    // count or a size not the asked one, another size than the batches before it, a vector of nothing or past floats.
    pub(crate) fn add(&mut self, made: &[Vec<f32>], most: usize) -> bool {
        let batch: Vec<usize> = self.missing(most).collect();
        let dimensions = made.first().map_or(0, Vec::len);
        let fits = made.len() == batch.len()
            && (1..=MOST_DIMENSIONS).contains(&dimensions)
            && self.dimensions.is_none_or(|known| known == dimensions)
            && made.iter().all(|vector| vector.len() == dimensions);
        let quantized = fits.then(|| made.iter().map(|vector| quantized(vector)).collect::<Option<Vec<_>>>());
        let Some(quantized) = quantized.flatten() else { return false };
        self.dimensions = Some(dimensions);
        for (at, vector) in batch.into_iter().zip(quantized) {
            if let Some(slot) = self.vectors.get_mut(at) {
                *slot = Some(vector);
            }
        }
        // Taken from a file of before whose engine gave vectors of another size since: made again.
        for slot in &mut self.vectors {
            if slot.as_ref().is_some_and(|vector| vector.len() != dimensions) {
                *slot = None;
            }
        }
        true
    }

    // Once every passage has its vector.
    pub(crate) fn built(&self) -> Option<Index> {
        let vectors: Vec<&Vec<i8>> = self.vectors.iter().map(Option::as_ref).collect::<Option<_>>()?;
        let dimensions = vectors.first().map_or(0, |vector| vector.len());
        let head = Head { engine: self.engine.clone(), dimensions, passages: self.passages.clone() };
        Some(Index { head, vectors: vectors.into_iter().flatten().copied().collect() })
    }

    fn missing(&self, most: usize) -> impl Iterator<Item = usize> + '_ {
        let missing = self.vectors.iter().enumerate().filter(|(_, vector)| vector.is_none());
        missing.map(|(at, _)| at).take(most)
    }
}

// Of a length of 1, so that the score of two vectors is the sum of their products. None for a vector of nothing, or
// one that holds what is not a number.
pub(crate) fn quantized(vector: &[f32]) -> Option<Vec<i8>> {
    let length = vector.iter().map(|value| f64::from(*value).powi(2)).sum::<f64>().sqrt();
    let usable = length.is_finite() && length > 0.0;
    usable.then(|| vector.iter().map(|value| (f64::from(*value) / length * SCALE).round() as i8).collect())
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    // The passages of the witness, and the vectors an engine gave for them.
    pub fn witness() -> Index {
        let passages = vec![
            Passage { at_ms: 0, speaker: None, text: "On garde le 15 novembre pour la démo.".into() },
            Passage { at_ms: 744_000, speaker: Some("1".into()), text: "Le budget reste à zéro.".into() },
        ];
        let mut building = Building::new("gateway-embed", passages, &[]);
        assert!(building.add(&[vec![2.0, 0.0, 0.0, 0.0], vec![0.6, -0.8, 0.0, 0.0]], 16));
        building.built().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::witness;
    use super::*;
    use crate::testing::each_damaged;

    fn passages(texts: &[&str]) -> Vec<Passage> {
        let passage =
            |(at, text): (usize, &&str)| Passage { at_ms: at as u64 * 1_000, speaker: None, text: (*text).into() };
        texts.iter().enumerate().map(passage).collect()
    }

    fn vectors(index: &Index) -> Vec<(&str, Vec<i8>)> {
        index.vectors().map(|(passage, vector)| (passage.text.as_str(), vector.to_vec())).collect()
    }

    #[test]
    fn a_vector_is_held_in_a_byte_a_dimension_at_a_length_of_one() {
        assert_eq!(quantized(&[2.0, 0.0]), Some(vec![127, 0]));
        assert_eq!(quantized(&[0.6, -0.8]), Some(vec![76, -102]));
        assert_eq!(quantized(&[1e30, 1e30]), Some(vec![90, 90]), "the length is taken past what a float holds");
        for refused in [&[0.0, 0.0][..], &[f32::NAN, 1.0], &[f32::INFINITY, 1.0], &[]] {
            assert_eq!(quantized(refused), None);
        }
    }

    #[test]
    fn the_file_reads_back_as_it_was_written() {
        let bytes = witness().encode().unwrap();
        let length = u32::from_le_bytes(bytes[..LENGTH_BYTES].try_into().unwrap()) as usize;
        let head: serde_json::Value = serde_json::from_slice(&bytes[LENGTH_BYTES..LENGTH_BYTES + length]).unwrap();
        assert_eq!(head["version"], 1);
        assert_eq!(head["dimensions"], 4);
        assert_eq!(head["passages"][1]["atMs"], 744_000);
        assert_eq!(head["passages"][0].get("speaker"), None);
        assert_eq!(bytes[LENGTH_BYTES + length..], [127, 0, 0, 0, 76, 154, 0, 0]);
        let read = Index::decode(&bytes).unwrap();
        assert_eq!(read.head.engine, "gateway-embed");
        assert_eq!(read.head.passages, witness().head.passages);
        assert_eq!(read.vectors, [127, 0, 0, 0, 76, -102, 0, 0]);
        assert_eq!(read.encode().unwrap(), bytes);
    }

    #[test]
    fn vectors_that_do_not_fit_the_passages_are_refused() {
        let good = witness().encode().unwrap();
        for cut in [0, 3, 4, good.len() - 8, good.len() - 1] {
            assert!(Index::decode(&good[..cut]).is_none(), "{cut}");
        }
        assert!(Index::decode(&[good.as_slice(), &[0]].concat()).is_none());
        let with = |head: serde_json::Value, vectors: &[u8]| {
            let head = head.to_string();
            [&(head.len() as u32).to_le_bytes()[..], head.as_bytes(), vectors].concat()
        };
        let passage = serde_json::json!({"atMs": 0, "text": "Bonjour."});
        let head = |dimensions: usize, passages: serde_json::Value, version: u32| serde_json::json!({"version": version, "engine": "e", "dimensions": dimensions, "passages": passages});
        assert!(Index::decode(&with(head(2, serde_json::json!([passage]), 1), &[1, 2])).is_some());
        assert!(Index::decode(&with(head(0, serde_json::json!([]), 1), &[])).is_some());
        assert!(Index::decode(&with(head(2, serde_json::json!([passage]), 2), &[1, 2])).is_none(), "a newer version");
        assert!(Index::decode(&with(head(0, serde_json::json!([passage]), 1), &[])).is_none());
        assert!(Index::decode(&with(head(2, serde_json::json!([]), 1), &[])).is_none());
        let wide = vec![0; MOST_DIMENSIONS + 1];
        assert!(Index::decode(&with(head(MOST_DIMENSIONS + 1, serde_json::json!([passage]), 1), &wide)).is_none());
        let huge = head(usize::MAX, serde_json::json!([passage, passage]), 1);
        assert!(Index::decode(&with(huge, &[])).is_none());
    }

    #[test]
    fn a_meeting_that_says_nothing_has_a_file_of_no_passage() {
        let empty = Building::new("e", Vec::new(), &[]);
        assert!(empty.next(16).is_empty());
        let index = Index::decode(&empty.built().unwrap().encode().unwrap()).unwrap();
        assert_eq!((index.head.dimensions, index.head.passages.len(), index.vectors.len()), (0, 0, 0));
    }

    #[test]
    fn the_passages_are_made_batch_after_batch_in_their_order() {
        let mut building = Building::new("e", passages(&["a", "b", "c"]), &[]);
        assert_eq!(building.next(2), ["a", "b"]);
        assert!(building.built().is_none());
        assert!(building.add(&[vec![1.0, 0.0], vec![0.0, 1.0]], 2));
        assert_eq!(building.next(2), ["c"]);
        assert!(building.add(&[vec![-1.0, 0.0]], 2));
        assert!(building.next(2).is_empty());
        let built = building.built().unwrap();
        assert_eq!(vectors(&built), [("a", vec![127, 0]), ("b", vec![0, 127]), ("c", vec![-127, 0])]);
    }

    #[test]
    fn what_an_engine_never_gives_is_refused_and_nothing_is_kept() {
        let mut building = Building::new("e", passages(&["a", "b"]), &[]);
        let wide = vec![1.0; MOST_DIMENSIONS + 1];
        for refused in [
            vec![vec![1.0, 0.0]],
            vec![vec![1.0, 0.0], vec![1.0, 0.0], vec![1.0, 0.0]],
            vec![vec![1.0, 0.0], vec![1.0]],
            vec![vec![1.0, 0.0], vec![0.0, 0.0]],
            vec![vec![1.0, 0.0], vec![f32::NAN, 0.0]],
            vec![vec![], vec![]],
            vec![wide.clone(), wide],
        ] {
            assert!(!building.add(&refused, 16), "{refused:?}");
            assert_eq!(building.next(16), ["a", "b"]);
        }
        let mut batched = Building::new("e", passages(&["a", "b"]), &[]);
        assert!(batched.add(&[vec![1.0, 0.0]], 1));
        assert!(!batched.add(&[vec![1.0, 0.0, 0.0]], 1), "every batch gives vectors of one size");
        assert_eq!(batched.next(16), ["b"]);
    }

    #[test]
    fn a_passage_the_file_of_before_holds_keeps_its_vector() {
        let mut before = Building::new("e", passages(&["a", "b"]), &[]);
        assert!(before.add(&[vec![1.0, 0.0], vec![0.0, 1.0]], 16));
        let before = before.built().unwrap();
        let mut building = Building::new("e", passages(&["b", "retyped", "a"]), std::slice::from_ref(&before));
        assert_eq!(building.next(16), ["retyped"]);
        assert!(building.add(&[vec![1.0, 1.0]], 16));
        let built = building.built().unwrap();
        assert_eq!(vectors(&built), [("b", vec![0, 127]), ("retyped", vec![90, 90]), ("a", vec![127, 0])]);
        assert!(
            Building::new("e", passages(&["a", "b"]), std::slice::from_ref(&before)).built().is_some(),
            "nothing to make"
        );
        assert_eq!(
            Building::new("other", passages(&["a"]), std::slice::from_ref(&before)).next(16),
            ["a"],
            "another engine's vectors"
        );
    }

    #[test]
    fn a_vector_of_before_of_another_size_is_made_again() {
        let mut before = Building::new("e", passages(&["a", "b"]), &[]);
        assert!(before.add(&[vec![1.0, 0.0], vec![0.0, 1.0]], 16));
        let before = before.built().unwrap();
        let mut building = Building::new("e", passages(&["a", "c"]), std::slice::from_ref(&before));
        assert!(building.add(&[vec![1.0, 0.0, 0.0]], 16));
        assert_eq!(building.next(16), ["a"]);
        assert!(building.add(&[vec![0.0, 0.0, 1.0]], 16));
        assert_eq!(vectors(&building.built().unwrap()), [("a", vec![0, 0, 127]), ("c", vec![127, 0, 0])]);
    }

    #[test]
    fn a_passage_scores_how_close_its_vector_is_to_the_question() {
        let index = witness();
        let question = quantized(&[0.6, -0.8, 0.0, 0.0]).unwrap();
        let scores: Vec<(&str, i32)> =
            index.scores(&question).map(|(passage, score)| (passage.text.as_str(), score)).collect();
        assert_eq!(scores, [("On garde le 15 novembre pour la démo.", 9_652), ("Le budget reste à zéro.", 16_180)]);
        assert_eq!(index.scores(&[1, 2]).count(), 0, "a vector of another size says nothing of these");
    }

    #[test]
    fn damaged_bytes_are_refused_never_a_panic() {
        let good = witness().encode().unwrap();
        let empty = Building::new("e", Vec::new(), &[]).built().unwrap().encode().unwrap();
        each_damaged(&[&good, &empty], 3_000, |file| {
            if let Some(read) = Index::decode(file) {
                assert_eq!(read.vectors().count(), read.head.passages.len());
                assert!(read.vectors().all(|(_, vector)| vector.len() == read.head.dimensions));
                read.encode().unwrap();
            }
        });
    }
}
