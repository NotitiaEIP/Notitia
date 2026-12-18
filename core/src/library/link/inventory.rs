use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use sha2::{Digest as _, Sha256};
use time::UtcDateTime;

use super::{Claim, Name};
use crate::audio::AudioError;
use crate::audio::opus::Packet;
use crate::library::{Library, lock, open_sealed};
use crate::meeting::{Meeting, MeetingId, aged};

// What two linked devices tell each other of what they hold, and ask of each other (docs/adr/0020-lien-entre-appareils.md,
// rules 29 and 30): a document is told by its name and its fingerprint, and sent only to a device whose own differs.

const DIGEST_BYTES: usize = 16;

// The first 16 bytes of the SHA-256 of the bytes a document is sent as: the same bytes are fingerprinted and sent, never
// the sealed file, whose salt is another on each device.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Digest([u8; DIGEST_BYTES]);

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        let mut digest = [0; DIGEST_BYTES];
        digest.copy_from_slice(&Sha256::digest(bytes)[..DIGEST_BYTES]);
        Self(digest)
    }

    // The 32 digits it is written as, in lower case: anything else is not read, so that what is read is written back as
    // it was.
    pub fn parse(text: &str) -> Option<Self> {
        let (pairs, rest) = text.as_bytes().as_chunks::<2>();
        if !rest.is_empty() || pairs.len() != DIGEST_BYTES {
            return None;
        }
        let digit = |digit: u8| match digit {
            b'0'..=b'9' => Some(digit - b'0'),
            b'a'..=b'f' => Some(digit - b'a' + 10),
            _ => None,
        };
        let mut bytes = [0; DIGEST_BYTES];
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
            *byte = digit(*high)? << 4 | digit(*low)?;
        }
        Some(Self(bytes))
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

// An audio a device holds whole, and can lend.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Audio {
    pub tracks: u8,
    pub frames: u64,
}

// Everything a device offers a linked device it is connected to.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Inventory {
    pub documents: BTreeMap<Name, Digest>,
    pub audio: BTreeMap<MeetingId, Audio>,
}

// What a device asks of the other: the receiver draws, with its own rules.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Want {
    pub documents: BTreeSet<Name>,
    // The second to go on from, for each audio: the seconds the device already holds of it.
    pub audio: BTreeMap<MeetingId, u64>,
}

// Whether the audio of a meeting may be lent, or taken from another device now: not erased, and not kept past 30 days by
// the clock of this device (product rule 5).
pub(super) fn travels(meeting: &Meeting, now: UtcDateTime) -> bool {
    meeting.audio_erased_at.is_none() && !aged(meeting, now)
}

impl Library {
    // What this device offers: each document it holds and can send, except the meeting being recorded (ADR 0020, rule 15),
    // and each audio it holds whole and may lend. `most` is the longest document a message carries: a longer one is not
    // offered, and nothing waits for it.
    pub(crate) fn inventory(&self, holding: Option<&MeetingId>, most: usize) -> Inventory {
        let documents = self.listed(self.names(), holding, most);
        let audio = self.lent(&documents, holding);
        Inventory { documents, audio }
    }

    // Of these names, each document this device holds and may offer now, with its fingerprint: the inventory of a
    // connection, or of a file (rule 40).
    pub(crate) fn listed(
        &self,
        names: impl IntoIterator<Item = Name>,
        holding: Option<&MeetingId>,
        most: usize,
    ) -> BTreeMap<Name, Digest> {
        names
            .into_iter()
            .filter(|name| !matches!(name, Name::Meeting(id) if Some(id) == holding))
            .filter_map(|name| {
                let bytes = self.document(&name)?.bytes()?;
                (bytes.len() <= most).then(|| (name, Digest::of(&bytes)))
            })
            .collect()
    }

    // The audio of the meetings listed that may be lent now. Never an audio without its meeting: a receiver that lacks
    // the meeting asks for the audio in the same breath, and would read, seal and drop every second of it at each
    // connection if the document did not come.
    pub(crate) fn lent(
        &self,
        documents: &BTreeMap<Name, Digest>,
        holding: Option<&MeetingId>,
    ) -> BTreeMap<MeetingId, Audio> {
        let meetings = documents.keys().filter_map(|name| if let Name::Meeting(id) = name { Some(id) } else { None });
        meetings.filter_map(|id| Some((id.clone(), self.lend(id, holding)?))).collect()
    }

    // What this device asks for of what the other offers, by its own rules (rule 30): what differs from what it holds,
    // that no deletion here refuses, that no file it cannot read waits for, and an audio it lacks and may take, each one
    // under a claim, which lets it go once the exchange is over. `mine` is what this connection offered itself, so that
    // nothing is read again.
    pub(crate) fn wants(
        &self,
        offered: &Inventory,
        mine: &Inventory,
        holding: Option<&MeetingId>,
    ) -> (Want, BTreeMap<MeetingId, Claim>) {
        let documents = offered
            .documents
            .iter()
            .filter(|(name, theirs)| mine.documents.get(name) != Some(theirs) && self.welcomes(name, holding))
            .map(|(name, _)| name.clone())
            .collect();
        let (mut audio, mut claims) = (BTreeMap::new(), BTreeMap::new());
        for (id, lent) in &offered.audio {
            if !self.lacks_audio(id, holding) {
                continue;
            }
            // Taken by another connection: this one asks for it at the next.
            let Some(claim) = self.claim(id) else { continue };
            audio.insert(id.clone(), self.resumed(id, lent.tracks));
            claims.insert(id.clone(), claim);
        }
        (Want { documents, audio }, claims)
    }

    // The audio of a meeting this device holds, as it may be lent now: read from the file for its tracks and its length.
    // None for the meeting being recorded, one erased or kept long enough, or a file that is not a whole audio.
    pub(crate) fn lend(&self, id: &MeetingId, holding: Option<&MeetingId>) -> Option<Audio> {
        let now = self.now();
        let lent = holding != Some(id)
            && self.store.has_audio(id)
            && lock(&self.meetings).kept(id).is_some_and(|entry| travels(&entry.meeting, now));
        let reader = open_sealed(&self.store, id).ok().filter(|_| lent)?;
        let tracks = u8::try_from(reader.tracks()).ok()?;
        Some(Audio { tracks, frames: reader.frames() }).filter(|audio| audio.frames > 0)
    }

    // `count` seconds of an audio from `from`, fewer where it ends. The file is opened for this window alone and let go
    // with it (D10): nothing holds it between two calls, so a deletion never waits for a connection.
    pub(crate) fn window(
        &self,
        id: &MeetingId,
        tracks: u8,
        from: u64,
        count: u64,
    ) -> Result<Vec<Vec<Packet>>, AudioError> {
        if lock(&self.meetings).erased(id) {
            return Err(AudioError::Absent);
        }
        let mut reader = open_sealed(&self.store, id)?;
        if reader.tracks() != usize::from(tracks) {
            return Err(AudioError::Tracks);
        }
        let until = from.saturating_add(count).min(reader.seconds());
        (from..until).map(|second| reader.second(second)).collect()
    }

    // A document of the other this device may take: a meeting it keeps, lacks, or deleted, whose copy its trace takes, so
    // that what the copy told is learned in this connection and not at the next. Not one with a file it cannot read, for
    // which a write would be one over what a newer app wrote.
    fn welcomes(&self, name: &Name, holding: Option<&MeetingId>) -> bool {
        match name {
            Name::Meeting(id) => holding != Some(id) && self.held(id).is_ok(),
            Name::Deleted(_) | Name::Settings | Name::Devices | Name::Organisation => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::library::Origin;
    use time::Duration;

    use super::*;
    use crate::library::Choice;
    use crate::library::link::tests::{Device, NOW, deleted, named, recorded_on_the_phone};
    use crate::library::testing::packets;
    use crate::meeting::testing::{heard, id, meeting};
    use crate::meeting::{Change, KeepAudio};

    const MOST: usize = 1 << 20;

    // The phone, which recorded a meeting and keeps its three seconds of audio, and the computer, which has the meeting.
    fn phone_and_computer() -> (Device, Device) {
        let phone = Device::new(1, NOW, &[recorded_on_the_phone()]);
        phone.record("recorded-1", 3, 1);
        let computer = Device::new(2, NOW, &[]);
        computer.library.receive(phone.sent(&named("recorded-1")).unwrap(), &Origin::first_sync()).unwrap();
        (phone, computer)
    }

    fn wanted(device: &Device, other: &Device, holding: Option<&MeetingId>) -> (Want, BTreeMap<MeetingId, Claim>) {
        let offered = other.library.inventory(None, MOST);
        device.library.wants(&offered, &device.library.inventory(holding, MOST), holding)
    }

    #[test]
    fn a_digest_is_the_first_sixteen_bytes_of_the_sha_256_in_32_digits() {
        // sha256sum of "abc".
        let digest = Digest::of(b"abc");
        assert_eq!(digest.to_string(), "ba7816bf8f01cfea414140de5dae2223");
        assert_eq!(Digest::parse("ba7816bf8f01cfea414140de5dae2223"), Some(digest));
    }

    #[test]
    fn a_digest_is_read_only_as_it_is_written() {
        for wrong in [
            "",
            "ba7816bf8f01cfea414140de5dae222",
            "BA7816BF8F01CFEA414140DE5DAE2223",
            "ba7816bf8f01cfea414140de5dae222g",
        ] {
            assert_eq!(Digest::parse(wrong), None, "{wrong}");
        }
        assert_eq!(Digest::parse("ba7816bf8f01cfea414140de5dae22233"), None);
    }

    #[test]
    fn two_documents_that_differ_by_a_byte_have_two_digests() {
        assert_ne!(Digest::of(b"one"), Digest::of(b"onf"));
    }

    #[test]
    fn the_inventory_lists_each_document_by_the_fingerprint_of_the_bytes_it_is_sent_as() {
        let phone = Device::new(1, NOW, &[heard("recorded-1"), meeting("recorded-2")]);
        phone.library.choose(Choice { keep_audio: Some(KeepAudio::Week) });
        phone.apply(Change::Delete { meetings: vec![id("recorded-2")] });
        let inventory = phone.library.inventory(None, MOST);
        let names: Vec<&Name> = inventory.documents.keys().collect();
        assert_eq!(names, [&named("recorded-1"), &deleted("recorded-2"), &Name::Settings]);
        for (name, digest) in &inventory.documents {
            assert_eq!(*digest, Digest::of(&phone.sent(name).unwrap().bytes().unwrap()));
        }
    }

    #[test]
    fn the_meeting_being_recorded_is_not_offered_nor_is_a_document_a_message_cannot_carry() {
        let phone = Device::new(1, NOW, &[heard("recorded-1"), meeting("recorded-2")]);
        phone.record("recorded-1", 2, 1);
        let holding = id("recorded-1");
        let inventory = phone.library.inventory(Some(&holding), MOST);
        assert_eq!(inventory.documents.keys().collect::<Vec<_>>(), [&named("recorded-2")]);
        assert!(inventory.audio.is_empty());
        assert!(phone.library.inventory(None, 10).documents.is_empty());
        // Offered again once stopped.
        let stopped = phone.library.inventory(None, MOST);
        assert_eq!(stopped.audio.keys().collect::<Vec<_>>(), [&holding]);
    }

    #[test]
    fn documents_that_are_equal_have_the_same_fingerprint_on_both_devices() {
        let (phone, computer) = phone_and_computer();
        assert_eq!(phone.library.inventory(None, MOST).documents, computer.library.inventory(None, MOST).documents);
    }

    #[test]
    fn only_what_differs_is_asked_for() {
        let (phone, computer) = phone_and_computer();
        assert_eq!(wanted(&computer, &phone, None).0.documents, [].into());
        phone.rename("recorded-1", "Revue");
        assert_eq!(wanted(&computer, &phone, None).0.documents, [named("recorded-1")].into());
        assert_eq!(wanted(&phone, &computer, None).0.documents, [named("recorded-1")].into());
    }

    #[test]
    fn the_settings_and_the_deletions_are_asked_for_when_they_differ_or_are_not_held() {
        let (phone, computer) = phone_and_computer();
        phone.library.choose(Choice { keep_audio: Some(KeepAudio::Week) });
        let (want, _) = wanted(&computer, &phone, None);
        assert_eq!(want.documents, [Name::Settings].into());
        phone.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        let (want, _) = wanted(&computer, &phone, None);
        assert_eq!(want.documents, [deleted("recorded-1"), Name::Settings].into());
    }

    #[test]
    fn a_file_this_app_cannot_read_and_the_one_being_recorded_are_not_asked_for_and_a_deleted_one_is() {
        let (phone, computer) = phone_and_computer();
        computer.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        phone.rename("recorded-1", "Revue");
        assert_eq!(
            wanted(&computer, &phone, None).0.documents,
            [named("recorded-1")].into(),
            "a deletion here takes the copy, which tells it what it saw"
        );
        // A file of a newer app stays as it is.
        let other = Device::new(3, NOW, &[]);
        std::fs::write(other.path("recorded-1.notitia"), br#"{"version":99}"#).unwrap();
        let other = other.relaunched();
        assert_eq!(wanted(&other, &phone, None).0.documents, [].into());
        let fresh = Device::new(4, NOW, &[]);
        let holding = id("recorded-1");
        assert_eq!(wanted(&fresh, &phone, Some(&holding)).0.documents, [].into());
        assert_eq!(wanted(&fresh, &phone, None).0.documents, [named("recorded-1")].into());
    }

    #[test]
    fn an_audio_is_lent_whole_and_only_while_it_travels() {
        let (phone, _) = phone_and_computer();
        let lent = |phone: &Device| phone.library.lend(&id("recorded-1"), None);
        assert_eq!(lent(&phone), Some(Audio { tracks: 1, frames: 150 }));
        assert_eq!(phone.library.lend(&id("recorded-1"), Some(&id("recorded-1"))), None);
        assert_eq!(phone.library.lend(&id("recorded-2"), None), None, "no such meeting");
        // 30 days, by the clock of this device.
        *phone.hour.lock().unwrap() = NOW + Duration::days(30);
        assert_eq!(lent(&phone), None);
        *phone.hour.lock().unwrap() = NOW;
        phone.apply(Change::Erased { meeting: id("recorded-1") });
        assert_eq!(lent(&phone), None, "marked erased");
    }

    #[test]
    fn an_audio_is_not_offered_without_its_meeting() {
        let (phone, _) = phone_and_computer();
        assert_eq!(phone.library.inventory(None, MOST).audio.len(), 1);
        let inventory = phone.library.inventory(None, 10);
        assert!(inventory.documents.is_empty());
        assert!(inventory.audio.is_empty(), "a meeting too long to be sent takes its audio with it");
    }

    #[test]
    fn the_part_of_an_audio_is_not_an_audio_to_lend() {
        let phone = Device::new(1, NOW, &[recorded_on_the_phone()]);
        phone.record("recorded-1", 2, 1);
        std::fs::rename(phone.path("recorded-1.audio"), phone.path("recorded-1.audio.part")).unwrap();
        assert_eq!(phone.library.lend(&id("recorded-1"), None), None);
        assert!(phone.library.inventory(None, MOST).audio.is_empty());
    }

    #[test]
    fn an_audio_is_asked_for_by_one_connection_at_a_time_and_again_once_it_lets_go() {
        let (phone, computer) = phone_and_computer();
        let (want, claims) = wanted(&computer, &phone, None);
        assert_eq!(want.audio, std::collections::BTreeMap::from([(id("recorded-1"), 0)]));
        let (second, _) = wanted(&computer, &phone, None);
        assert!(second.audio.is_empty(), "another connection holds it");
        drop(claims);
        assert_eq!(wanted(&computer, &phone, None).0.audio.len(), 1);
    }

    #[test]
    fn an_audio_is_not_asked_for_where_it_is_held_recorded_here_erased_deleted_or_old() {
        let (phone, computer) = phone_and_computer();
        let asked = |device: &Device| wanted(device, &phone, None).0.audio.len();
        assert_eq!(asked(&phone), 0, "recorded here");
        assert_eq!(asked(&computer), 1);
        computer.record("recorded-1", 3, 1);
        assert_eq!(asked(&computer), 0, "held already");
        std::fs::remove_file(computer.path("recorded-1.audio")).unwrap();
        *computer.hour.lock().unwrap() = NOW + Duration::days(31);
        assert_eq!(asked(&computer), 0, "old by the clock of this device");
        *computer.hour.lock().unwrap() = NOW;
        computer.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        assert_eq!(asked(&computer), 0, "deleted here");
    }

    #[test]
    fn an_audio_goes_on_from_the_seconds_its_part_holds_and_begins_again_for_other_tracks() {
        let (phone, computer) = phone_and_computer();
        let (want, claims) = wanted(&computer, &phone, None);
        assert_eq!(want.audio[&id("recorded-1")], 0);
        let claim = &claims[&id("recorded-1")];
        assert!(computer.library.intake(claim, None));
        computer.library.take_second(claim, 1, 0, &packets(0, 1), 150).unwrap();
        computer.library.take_second(claim, 1, 1, &packets(1, 1), 150).unwrap();
        drop(claims);
        assert_eq!(wanted(&computer, &phone, None).0.audio[&id("recorded-1")], 2);
        // The sender's audio has two tracks now: what was kept is of no use.
        let offered = Inventory {
            audio: [(id("recorded-1"), Audio { tracks: 2, frames: 150 })].into(),
            ..phone.library.inventory(None, MOST)
        };
        let (want, _claims) = computer.library.wants(&offered, &Inventory::default(), None);
        assert_eq!(want.audio[&id("recorded-1")], 0);
        assert!(!computer.path("recorded-1.audio.part").exists());
    }
}
