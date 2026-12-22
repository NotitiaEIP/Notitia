use std::collections::BTreeSet;
use std::sync::Arc;

use super::inventory::travels;
use crate::audio::AudioError;
use crate::audio::opus::Packet;
use crate::audio::sealed::Writer;
use crate::library::ranked::Ranked;
use crate::library::{Library, lock};
use crate::meeting::MeetingId;

// The audio a linked device sends, as this one receives it (docs/adr/0020-lien-entre-appareils.md, rules 31 and 32): its
// seconds are sealed again under the key here as they arrive, in a part that is renamed the audio of the meeting once
// every frame is there. Nothing is held open from one second to the next, so a part deleted meanwhile is seen, and a
// file never keeps Windows from renaming it.

// Only one connection writes the part of a meeting: the right to, which a connection holds until it is over.
pub(crate) struct Claim {
    meeting: MeetingId,
    receiving: Arc<Ranked<BTreeSet<MeetingId>>>,
}

impl Claim {
    pub fn meeting(&self) -> &MeetingId {
        &self.meeting
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        lock(&self.receiving).remove(&self.meeting);
    }
}

// What became of the part of an audio once the sender said it was all sent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    // It is the audio of the meeting.
    Whole,
    // Frames are missing, or the disk would not rename it: it stays, for the next connection to go on from.
    Waiting,
    // Not wanted any more, or not what was announced: deleted.
    Gone,
}

impl Library {
    // None when another connection holds it.
    pub(super) fn claim(&self, id: &MeetingId) -> Option<Claim> {
        lock(&self.receiving)
            .insert(id.clone())
            .then(|| Claim { meeting: id.clone(), receiving: self.receiving.clone() })
    }

    // What the meetings say of taking an audio for `id`: None when this device keeps no such meeting, otherwise whether it
    // may. Never for a deleted meeting, one recorded here (it has its audio, or erased it), one erased, one kept long
    // enough, or the one being recorded.
    fn may_take(&self, id: &MeetingId, holding: Option<&MeetingId>) -> Option<bool> {
        let now = self.now();
        let meetings = lock(&self.meetings);
        if meetings.traced.contains(id) {
            return Some(false);
        }
        let kept = &meetings.kept(id)?.meeting;
        Some(holding != Some(id) && !kept.recorded_by(self.stamper.device()) && travels(kept, now))
    }

    // A meeting kept here that takes an audio, none being there yet: the one a part may belong to.
    fn takes(&self, id: &MeetingId, holding: Option<&MeetingId>) -> bool {
        self.may_take(id, holding) == Some(true) && !self.store.has_audio(id)
    }

    // Whether an audio is to be asked for: none here yet, and a meeting that takes one. A meeting that is not here yet
    // comes with the documents asked in the same request, unless a file this app cannot read stands in its place.
    pub(super) fn lacks_audio(&self, id: &MeetingId, holding: Option<&MeetingId>) -> bool {
        let may = self.may_take(id, holding).unwrap_or_else(|| holding != Some(id) && !self.store.has_file(id));
        may && !self.store.has_audio(id)
    }

    // The part opened for `tracks`: its seconds are those it holds, a header written first when it has none.
    fn part_writer(&self, id: &MeetingId, tracks: u8) -> Result<Writer, AudioError> {
        let key = self.store.key().ok_or(AudioError::Locked)?;
        Writer::open(self.store.part(id, false)?, key, usize::from(tracks))
    }

    // Where an audio goes on from: the seconds its part holds, if it has the tracks of the audio. A part that does not
    // fit it is deleted, and the audio is begun again.
    pub(super) fn resumed(&self, id: &MeetingId, tracks: u8) -> u64 {
        if !self.store.has_part(id) {
            return 0;
        }
        self.part_writer(id, tracks).map(|part| part.seconds()).unwrap_or_else(|_| {
            self.store.drop_part(id);
            0
        })
    }

    // Whether the audio under `claim` may be received now, its part made when it is. The meeting must be here, written,
    // and still take one: a part never gets ahead of its meeting.
    pub(crate) fn intake(&self, claim: &Claim, holding: Option<&MeetingId>) -> bool {
        let id = claim.meeting();
        let behind = lock(&self.behind);
        !behind.contains(id) && self.takes(id, holding) && self.store.part(id, true).is_ok()
    }

    // The next second of the audio, appended to its part. `second` is its place, `frames` the length announced. Any
    // fault (a part gone, the seconds not those expected, more than announced) deletes the part and ends this audio.
    pub(crate) fn take_second(
        &self,
        claim: &Claim,
        tracks: u8,
        second: u64,
        packets: &[Packet],
        frames: u64,
    ) -> Result<(), AudioError> {
        let id = claim.meeting();
        let append = || {
            let mut part = self.part_writer(id, tracks)?;
            let more = (packets.len() / usize::from(tracks).max(1)) as u64;
            if part.seconds() != second || part.frames() + more > frames {
                return Err(AudioError::Unreadable);
            }
            part.append(packets)
        };
        append().inspect_err(|_| self.store.drop_part(id))
    }

    // The sender is done: the part becomes the audio when it holds the frames announced, and the meeting still takes it,
    // under the lock a change holds, so none comes between. The part is closed before it is renamed.
    pub(crate) fn settle_part(&self, claim: &Claim, tracks: u8, frames: u64, holding: Option<&MeetingId>) -> Settled {
        let id = claim.meeting();
        let behind = lock(&self.behind);
        let held = self.part_writer(id, tracks).map(|part| part.frames());
        match held {
            Ok(held) if held < frames => Settled::Waiting,
            Ok(held) if held == frames && !behind.contains(id) && self.takes(id, holding) => {
                if self.store.settle_part(id).is_ok() { Settled::Whole } else { Settled::Waiting }
            }
            _ => {
                self.store.drop_part(id);
                Settled::Gone
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::library::Origin;
    use std::fs;

    use time::Duration;

    use super::*;
    use crate::library::link::tests::{Device, NOW, named, recorded_on_the_phone};
    use crate::library::testing::packets;
    use crate::meeting::Change;
    use crate::meeting::testing::id;

    // The phone, which recorded a meeting and its three seconds of audio, and the computer, which has the meeting.
    fn phone_and_computer() -> (Device, Device) {
        let phone = Device::new(1, NOW, &[recorded_on_the_phone()]);
        phone.record("recorded-1", 3, 1);
        let computer = Device::new(2, NOW, &[]);
        computer.library.receive(phone.sent(&named("recorded-1")).unwrap(), &Origin::first_sync()).unwrap();
        (phone, computer)
    }

    fn claim(device: &Device) -> Claim {
        device.library.claim(&id("recorded-1")).unwrap()
    }

    fn take(device: &Device, claim: &Claim, seconds: std::ops::Range<u64>) {
        for second in seconds {
            device.library.take_second(claim, 1, second, &packets(second, 1), 150).unwrap();
        }
    }

    #[test]
    fn an_audio_is_the_same_packets_sealed_again_under_the_key_here() {
        let (phone, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..3);
        assert!(!computer.path("recorded-1.audio").exists(), "not the audio while it is not whole");
        assert_eq!(computer.library.settle_part(&claim, 1, 150, None), Settled::Whole);
        assert_eq!(computer.audio("recorded-1"), phone.audio("recorded-1"));
        assert_ne!(
            fs::read(computer.path("recorded-1.audio")).unwrap(),
            fs::read(phone.path("recorded-1.audio")).unwrap()
        );
        assert!(!computer.path("recorded-1.audio.part").exists());
    }

    #[test]
    fn a_transfer_that_is_cut_goes_on_from_the_seconds_kept_and_ends_equal() {
        let (phone, computer) = phone_and_computer();
        let first = claim(&computer);
        assert!(computer.library.intake(&first, None));
        take(&computer, &first, 0..2);
        assert_eq!(computer.library.settle_part(&first, 1, 150, None), Settled::Waiting);
        assert!(computer.path("recorded-1.audio.part").exists() && !computer.path("recorded-1.audio").exists());
        drop(first);
        assert_eq!(computer.library.resumed(&id("recorded-1"), 1), 2);
        let second = claim(&computer);
        assert!(computer.library.intake(&second, None));
        take(&computer, &second, 2..3);
        assert_eq!(computer.library.settle_part(&second, 1, 150, None), Settled::Whole);
        assert_eq!(computer.audio("recorded-1"), phone.audio("recorded-1"));
    }

    #[test]
    fn a_second_out_of_its_place_or_past_the_length_announced_ends_the_audio_and_deletes_its_part() {
        let (_, computer) = phone_and_computer();
        for (second, frames) in [(1, 150), (0, 40)] {
            let claim = claim(&computer);
            assert!(computer.library.intake(&claim, None));
            let taken = computer.library.take_second(&claim, 1, second, &packets(0, 1), frames);
            assert!(taken.is_err(), "second {second} of {frames} frames");
            assert!(!computer.path("recorded-1.audio.part").exists());
        }
    }

    #[test]
    fn a_part_deleted_between_two_seconds_is_not_made_again() {
        let (_, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..1);
        fs::remove_file(computer.path("recorded-1.audio.part")).unwrap();
        assert!(computer.library.take_second(&claim, 1, 1, &packets(1, 1), 150).is_err());
        assert!(!computer.path("recorded-1.audio.part").exists());
        assert_eq!(computer.library.settle_part(&claim, 1, 150, None), Settled::Gone);
    }

    #[test]
    fn no_part_is_made_for_a_meeting_deleted_erased_old_recorded_here_or_being_recorded() {
        let (phone, computer) = phone_and_computer();
        let holding = id("recorded-1");
        assert!(!computer.library.intake(&claim(&computer), Some(&holding)));
        assert!(!phone.library.intake(&claim(&phone), None), "recorded here");
        *computer.hour.lock().unwrap() = NOW + Duration::days(30);
        assert!(!computer.library.intake(&claim(&computer), None));
        *computer.hour.lock().unwrap() = NOW;
        assert!(computer.library.intake(&claim(&computer), None));
        computer.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        assert!(!computer.library.intake(&claim(&computer), None));
        assert!(!computer.path("recorded-1.audio.part").exists(), "a part goes with its meeting");
    }

    #[test]
    fn an_audio_erased_elsewhere_while_it_arrives_is_not_kept() {
        let (phone, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..3);
        phone.apply(Change::Erased { meeting: id("recorded-1") });
        computer.library.receive(phone.sent(&named("recorded-1")).unwrap(), &Origin::first_sync()).unwrap();
        assert_eq!(computer.library.settle_part(&claim, 1, 150, None), Settled::Gone);
        assert!(!computer.path("recorded-1.audio").exists() && !computer.path("recorded-1.audio.part").exists());
    }

    #[test]
    fn a_part_that_is_longer_than_announced_is_deleted() {
        let (_, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..3);
        assert_eq!(computer.library.settle_part(&claim, 1, 100, None), Settled::Gone);
    }

    #[test]
    fn only_one_claim_is_held_for_an_audio_and_it_is_let_go_when_dropped() {
        let (_, computer) = phone_and_computer();
        let held = claim(&computer);
        assert!(computer.library.claim(&id("recorded-1")).is_none());
        drop(held);
        assert!(computer.library.claim(&id("recorded-1")).is_some());
    }

    #[test]
    fn the_part_of_a_copy_goes_at_30_days_without_marking_its_meeting_and_not_before() {
        let (_, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..2);
        assert!(!computer.library.erase_audio(None, || {}));
        assert!(computer.path("recorded-1.audio.part").exists());
        *computer.hour.lock().unwrap() = NOW + Duration::days(30);
        computer.library.erase_audio(None, || {});
        assert!(!computer.path("recorded-1.audio.part").exists());
        assert_eq!(computer.library.meeting(&id("recorded-1")).unwrap().audio_erased_at, None);
    }

    #[test]
    fn a_part_without_its_meeting_goes_at_launch_and_the_others_stay_for_the_resume() {
        let (_, computer) = phone_and_computer();
        let claim = claim(&computer);
        assert!(computer.library.intake(&claim, None));
        take(&computer, &claim, 0..2);
        drop(claim);
        fs::write(computer.path("recorded-9.audio.part"), b"orphan").unwrap();
        let computer = computer.relaunched();
        assert!(computer.path("recorded-1.audio.part").exists());
        assert!(!computer.path("recorded-9.audio.part").exists());
    }
}
