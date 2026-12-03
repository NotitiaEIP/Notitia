use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

// The small files of the core beside the meetings, the settings and the traces of deletions: their version first,
// then their fields. A field only added does not raise the version: an older app keeps what it does not know.

#[derive(Deserialize)]
struct Read {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct File<T> {
    version: u32,
    #[serde(flatten)]
    value: T,
}

// The version a file says it is, if it says one: a file of a newer version is told from a damaged one, which is
// replaced, where a newer one is never written over.
pub(crate) fn version(bytes: &[u8]) -> Option<u32> {
    serde_json::from_slice(bytes).ok().map(|Read { version }| version)
}

// None for a file damaged or of another version: the version is read first, a newer file may give a field another
// meaning.
pub(crate) fn decode<T: DeserializeOwned>(bytes: &[u8], version: u32) -> Option<T> {
    let Read { version: read } = serde_json::from_slice(bytes).ok()?;
    if read != version {
        return None;
    }
    let file: File<T> = serde_json::from_slice(bytes).ok()?;
    Some(file.value)
}

pub(crate) fn encode<T: Serialize>(value: &T, version: u32) -> Option<Vec<u8>> {
    serde_json::to_vec(&File { version, value }).ok()
}
