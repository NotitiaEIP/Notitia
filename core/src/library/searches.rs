use std::io;

use time::Date;

use super::{Library, lock};
use crate::meeting::MeetingId;
use crate::search::{self, Found, Index, SearchId, Suggestions};

// The search files of the meetings (src/search/index.rs): a cache of this device beside each meeting kept, which the
// link never sends. The store deletes them with their meeting, and at launch those whose meeting is gone.
impl Library {
    // The lines that say every word of `text`, in the meetings out of the trash, samples included, as the list orders
    // them. Each meeting is read whole, one at a time, on the caller's thread: a meeting still heard is found too, and a
    // meeting gone meanwhile, or whose file cannot be read, is not.
    pub(crate) fn find(&self, search: SearchId, text: &str) -> Found {
        let trashed = self.trashed();
        let listed: Vec<MeetingId> = self.view(|meetings| {
            meetings.iter().filter(|meeting| !trashed.contains(&meeting.id)).map(|meeting| meeting.id.clone()).collect()
        });
        search::find(search, text, listed.iter().filter_map(|id| self.meeting(id).ok()))
    }

    // The words the user says most, in the user's own meetings out of the trash: never in the samples, nobody's words.
    // Each meeting is read whole, one at a time, on the caller's thread, and weighed by its age. Counted again only
    // once a meeting, its text, the trash or the day has changed (docs/adr/0023-recherche.md, decision 33).
    pub(crate) fn suggest(&self) -> Suggestions {
        let (trashed, now) = (self.trashed(), self.now());
        let own = self.kept(|meeting| {
            let weight = search::weight(now - meeting.started_at);
            (!trashed.contains(&meeting.id)).then(|| ((meeting.id.clone(), search::text_tag(meeting)), weight))
        });
        let counted = Counted { day: now.date(), meetings: own.iter().map(|(meeting, _)| meeting.clone()).collect() };
        if let Some((before, words)) = lock(&self.suggested).as_ref()
            && *before == counted
        {
            return words.clone();
        }
        let read = own.into_iter().filter_map(|((id, _), weight)| Some((self.meeting(&id).ok()?, weight)));
        let words = search::suggest(read);
        *lock(&self.suggested) = Some((counted, words.clone()));
        words
    }

    // Their meeting and tag, from their names: nothing is opened.
    pub(crate) fn searches(&self) -> io::Result<Vec<(MeetingId, String)>> {
        self.store.search_files()
    }

    // None for a file absent, that does not open, or damaged.
    pub(crate) fn search(&self, id: &MeetingId, tag: &str) -> Option<Index> {
        Index::decode(&self.store.search(id, tag).ok()?)
    }

    // Written under the lock of the writes, while the meeting is kept: a meeting deleted meanwhile gets no file back.
    // false when it is gone.
    pub(crate) fn keep_search(&self, id: &MeetingId, tag: &str, index: &Index) -> io::Result<bool> {
        let bytes = index.encode().ok_or(io::ErrorKind::InvalidData)?;
        let _changes = lock(&self.behind);
        if !self.keeps(id) {
            return Ok(false);
        }
        self.store.keep_search(id, tag, &bytes)?;
        Ok(true)
    }
}

// What the words offered were counted from, each meeting by the tag of its text. The day as well: a meeting dated ahead
// of the clock counts as one of today's until its day comes, then grows older like the others. Without it, the order of
// the words would not change with time, every weight halving at the same pace.
#[derive(PartialEq)]
pub(super) struct Counted {
    day: Date,
    meetings: Vec<(MeetingId, String)>,
}
