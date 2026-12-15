use sha2::{Digest, Sha256};

use crate::meeting::{Meeting, key};

mod index;
mod passages;

#[cfg(test)]
pub(crate) use index::testing as indexes;
pub(crate) use index::{Building, Index};
pub(crate) use passages::{Passage, passages};

// What a search reads of the meetings: their passages and the vector of each, in a file beside each meeting that this
// device alone keeps (docs/adr/0023-recherche.md).

// Of a hash, as the name of a file: 64 bits tell apart every version a meeting goes through.
const TAG_BYTES: usize = 8;

// What the search file of `meeting` is made from, as the name of the file: the engine that made its vectors, the rules
// of the file and of its passages, and the last change of its text. Read from what is in memory, the lines left on the
// disk: whatever path changed the text, the link's included, the file of before no longer has the name looked for.
pub(crate) fn tag(meeting: &Meeting, engine: &str) -> String {
    let mut hash = Hash(Sha256::new());
    hash.text(engine);
    hash.number(u64::from(index::VERSION));
    hash.number(u64::from(passages::VERSION));
    // Written at each window heard, when the meeting is heard again, and by a merge that brings other lines. Its stamp
    // alone: what its writer had seen changes with a sync that changes no line.
    match meeting.marks.get(key::RECORDING).map(|mark| mark.at()) {
        Some(stamp) => {
            hash.number(1);
            hash.number(stamp.tick());
            hash.text(stamp.device());
        }
        // A meeting of before T-131: nothing changed its lines since, or it would have a mark.
        None => hash.number(0),
    }
    hash.number(meeting.edited.lines.len() as u64);
    for (at_ms, text) in &meeting.edited.lines {
        hash.number(*at_ms);
        hash.text(text);
    }
    hash.0.finalize()[..TAG_BYTES].iter().map(|byte| format!("{byte:02x}")).collect()
}

// Fields of a fixed width, a text after its length: two fields never read as one, on every system.
struct Hash(Sha256);

impl Hash {
    fn number(&mut self, number: u64) {
        self.0.update(number.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.0.update(text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{line, meeting};
    use crate::meeting::{Edit, Here};

    fn recorded(count: u16, device: &str) -> Meeting {
        let at = stamp(utc_datetime!(2026-12-15 10:00), count, device);
        Meeting { marks: marks(&[(key::RECORDING, mark(at, &[]))]), ..meeting("recorded-1") }
    }

    #[test]
    fn a_tag_names_a_file_the_same_way_on_every_system() {
        let tag = tag(&recorded(0, "phone-1"), "gateway-embed");
        assert_eq!(tag.len(), 2 * TAG_BYTES);
        assert!(tag.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        // Pinned: a tag that changes makes every device index its meetings again.
        assert_eq!(super::tag(&meeting("recorded-1"), "gateway-embed"), "c6c714e2caf6db9d");
    }

    #[test]
    fn the_tag_follows_the_text_and_the_engine_and_nothing_else() {
        let before = recorded(0, "phone-1");
        let tag = |meeting: &Meeting| super::tag(meeting, "gateway-embed");
        let mut retyped = before.clone();
        retyped.edited.lines.insert(4_000, "Le budget reste à zéro.".into());
        for other in [recorded(1, "phone-1"), recorded(0, "computer-1"), meeting("recorded-1"), retyped.clone()] {
            assert_ne!(tag(&other), tag(&before));
        }
        assert_ne!(super::tag(&before, "other-embed"), tag(&before));
        let mut moved = retyped.clone();
        moved.edited.lines = [(4_001, "Le budget reste à zéro.".to_owned())].into();
        assert_ne!(tag(&moved), tag(&retyped));

        let mut renamed = before.clone();
        renamed.title = Some("Point budget".into());
        renamed.speakers = vec!["Clément".into()];
        renamed.duration_ms += 1;
        renamed.marks.wrote(key::TITLE, &stamp(utc_datetime!(2026-12-15 11:00), 0, "phone-1"));
        assert_eq!(tag(&renamed), tag(&before));
    }

    #[test]
    fn every_change_of_the_lines_changes_the_tag() {
        let now = utc_datetime!(2026-12-15 10:00);
        let here = |count| Here { now, stamp: stamp(now, count, "phone-1") };
        let mut meeting = Meeting { transcribed_ms: Some(0), ..meeting("recorded-1") };
        let mut held = Vec::new();
        let mut tags = vec![tag(&meeting, "e")];
        let mut changed = |meeting: &Meeting| tags.push(tag(meeting, "e"));
        assert!(meeting.heard(&mut held, vec![line(0, "Bonjour.")], 0, Some(30_000), &here(1)));
        changed(&meeting);
        assert!(meeting.heard(&mut held, vec![line(30_000, "Le budget.")], 30_000, None, &here(2)));
        changed(&meeting);
        assert!(Edit::RetypeLine { at_ms: 0, text: Some("Bonsoir.".into()) }.apply(&mut meeting, &here(3)));
        changed(&meeting);
        assert!(meeting.rehear(&here(4)));
        changed(&meeting);
        meeting.transcript = held;
        assert!(meeting.closed_on_its_lines(&here(5)));
        changed(&meeting);
        let mut distinct = tags.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), tags.len());
    }

    #[test]
    fn what_its_writer_had_seen_does_not_change_the_tag() {
        let at = stamp(utc_datetime!(2026-12-15 10:00), 0, "phone-1");
        let seen = stamp(utc_datetime!(2026-12-15 9:00), 0, "computer-1");
        let synced = Meeting { marks: marks(&[(key::RECORDING, mark(at, &[seen]))]), ..meeting("recorded-1") };
        assert_eq!(tag(&synced, "gateway-embed"), tag(&recorded(0, "phone-1"), "gateway-embed"));
    }
}
