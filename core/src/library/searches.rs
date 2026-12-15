use std::io;

use super::{Library, lock};
use crate::meeting::MeetingId;
use crate::search::Index;

// The search files of the meetings (src/search/index.rs): a cache of this device beside each meeting kept, which the
// link never sends. The store deletes them with their meeting, and at launch those whose meeting is gone.
impl Library {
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
