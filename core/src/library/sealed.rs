use crate::meeting::MeetingId;
use crate::secret::{Key, SALT_BYTES, SecretError, random};

// A meeting and the index of the list as they lie on the disk (docs/adr/0014-reunions-scellees.md): a mark that says
// which file and which seal, a salt, then the JSON sealed whole. The JSON stays the format (ADR 0003), the one a file
// sent to another device will carry: this is only the envelope of the disk.

const MARK_BYTES: usize = 8;
const HEADER_BYTES: usize = MARK_BYTES + SALT_BYTES;

#[derive(Clone, Copy)]
pub(super) enum Kind<'a> {
    Meeting(&'a MeetingId),
    Index,
    // What a deletion leaves of a meeting (src/meeting/trace.rs): stamps and names, sealed all the same, as the meeting
    // was.
    Deleted(&'a MeetingId),
    // The key pair of this device (src/library/identity.rs): the private half, sealed by the key of the app.
    Link,
    // Which devices are linked and which are forgotten (src/library/devices.rs): it holds their names and their keys.
    Devices,
    // What the synchronisations left on this device (src/library/synced.rs): it names meetings and devices.
    Synced,
    // How the user files the meetings (src/library/organisation.rs): it holds the names of folders and tags.
    Organisation,
    // What a search reads of a meeting (src/search/index.rs), under its name and the tag of what it was made from: its
    // passages, word for word.
    Search(&'a MeetingId, &'a str),
}

impl Kind<'_> {
    // The digit is the version of the seal, not of the JSON it holds.
    fn mark(self) -> &'static [u8; MARK_BYTES] {
        match self {
            Kind::Meeting(_) => b"NTTMEET1",
            Kind::Index => b"NTTINDX1",
            Kind::Deleted(_) => b"NTTDELE1",
            Kind::Link => b"NTTLINK1",
            Kind::Devices => b"NTTDEVS1",
            Kind::Synced => b"NTTSYNC1",
            Kind::Organisation => b"NTTORGA1",
            Kind::Search(..) => b"NTTSRCH1",
        }
    }

    // Told to the key: what seals a meeting opens no index, no trace and no audio.
    fn purpose(self) -> &'static str {
        match self {
            Kind::Meeting(_) => "notitia meeting 1",
            Kind::Index => "notitia index 1",
            Kind::Deleted(_) => "notitia deleted 1",
            Kind::Link => "notitia link 1",
            Kind::Devices => "notitia devices 1",
            Kind::Synced => "notitia synced 1",
            Kind::Organisation => "notitia organisation 1",
            Kind::Search(..) => "notitia search 1",
        }
    }

    // Sealed with the bytes: the file of a meeting copied under the name of another is refused there, and so is a
    // trace. A search file renamed to another tag is refused too: it would pass for an index of another text.
    fn about(self, header: &[u8]) -> Vec<u8> {
        match self {
            Kind::Meeting(id) | Kind::Deleted(id) => [header, id.as_str().as_bytes()].concat(),
            Kind::Search(id, tag) => [header, id.as_str().as_bytes(), b".", tag.as_bytes()].concat(),
            Kind::Index | Kind::Link | Kind::Devices | Kind::Synced | Kind::Organisation => header.to_vec(),
        }
    }
}

pub(super) fn seal(key: &Key, kind: Kind, clear: &[u8]) -> Result<Vec<u8>, SecretError> {
    let salt = random::<SALT_BYTES>()?;
    let header = [kind.mark().as_slice(), &salt].concat();
    let sealed = key.derive(kind.purpose(), &salt)?.seal(&kind.about(&header), clear)?;
    Ok([header, sealed].concat())
}

// Forged for anything else: another kind of file, another key, another name, a newer seal, or bytes changed since.
pub(super) fn open(key: &Key, kind: Kind, file: &[u8]) -> Result<Vec<u8>, SecretError> {
    let (header, sealed) = file.split_at_checked(HEADER_BYTES).ok_or(SecretError::Forged)?;
    let (mark, salt) = header.split_at(MARK_BYTES);
    let salt = <&[u8; SALT_BYTES]>::try_from(salt).map_err(|_| SecretError::Forged)?;
    if mark != kind.mark() {
        return Err(SecretError::Forged);
    }
    key.derive(kind.purpose(), salt)?.open(&kind.about(header), sealed)
}

// Whether a file carries a newer seal of this kind: its mark, with a version above this app's. One a newer app wrote
// is never written over. Anything else that does not open, a key lost, bytes damaged, a file that is no seal at all,
// is replaced: the link would otherwise be locked for good by a file of three bytes.
pub(super) fn newer(kind: Kind, file: &[u8]) -> bool {
    let mark = kind.mark();
    let (name, version) = mark.split_at(MARK_BYTES - 1);
    file.len() > MARK_BYTES
        && file.starts_with(name)
        && file[MARK_BYTES - 1] > version[0]
        && file[MARK_BYTES - 1].is_ascii_digit()
}

// Written before the files were sealed: the JSON of a meeting opens an object, and no mark begins with a brace.
pub(super) fn is_clear(file: &[u8]) -> bool {
    file.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format;
    use crate::meeting::testing::id;
    use crate::search::{Index, indexes};
    use crate::secret::testing::key;
    use crate::testing::each_damaged;

    // The JSON of meeting-v2.notitia, sealed once by key(1) under the name recorded-1 and never written again: the
    // core of any later app opens it as it was sealed.
    const WITNESS: &[u8] = include_bytes!("../../tests/fixtures/meeting-sealed-v1.notitia");
    const VERSION_2: &[u8] = include_bytes!("../../tests/fixtures/meeting-v2.notitia");
    // trace-v1.json, sealed once by key(1) under the name recorded-1: the trace a deletion left, opened by any later
    // app, or every meeting it deleted would come back from a linked device.
    const TRACE: &[u8] = include_bytes!("../../tests/fixtures/trace-sealed-v1.deleted");
    const TRACE_V1: &[u8] = include_bytes!("../../tests/fixtures/trace-v1.json");
    // link-v1.json and devices-v1.json, sealed once by key(1) and never written again: the key pair of a device and
    // its list of devices, opened by any later app, or every device would have to be linked again.
    const LINK: &[u8] = include_bytes!("../../tests/fixtures/link-sealed-v1.key");
    const LINK_V1: &[u8] = include_bytes!("../../tests/fixtures/link-v1.json");
    const DEVICES: &[u8] = include_bytes!("../../tests/fixtures/devices-sealed-v1");
    const DEVICES_V1: &[u8] = include_bytes!("../../tests/fixtures/devices-v1.json");
    // synced-v1.json, sealed once by key(1): what the synchronisations left on a device, opened by any later app, or
    // the conflicts the user has not read yet would be lost.
    const SYNCED: &[u8] = include_bytes!("../../tests/fixtures/synced-sealed-v1");
    const SYNCED_V1: &[u8] = include_bytes!("../../tests/fixtures/synced-v1.json");
    // organisation-v1.json, sealed once by key(1): how the user filed the meetings, opened by any later app, or every
    // folder and every pin would be lost.
    const ORGANISATION: &[u8] = include_bytes!("../../tests/fixtures/organisation-sealed-v1");
    const ORGANISATION_V1: &[u8] = include_bytes!("../../tests/fixtures/organisation-v1.json");
    // The search file of src/search/index.rs's witness, sealed once by key(1) under the name recorded-1 and the tag
    // below: opened by any later app, or every meeting would be indexed again, through a gateway in debug.
    const SEARCH: &[u8] = include_bytes!("../../tests/fixtures/search-sealed-v1.search");
    const TAG: &str = "c6c714e2caf6db9d";
    const CLEAR: &[u8] = b"{\"made up\":\"for the tests\"}";

    fn meeting(named: &MeetingId) -> Kind<'_> {
        Kind::Meeting(named)
    }

    #[test]
    fn the_witness_of_version_1_opens_as_it_was_sealed() {
        let opened = open(&key(1), meeting(&id("recorded-1")), WITNESS).unwrap();
        assert_eq!(opened, VERSION_2);
        assert_eq!(format::decode(&opened).unwrap().id, id("recorded-1"));
        assert_eq!(&WITNESS[..MARK_BYTES], b"NTTMEET1");
    }

    #[test]
    fn the_witness_of_a_trace_opens_as_it_was_sealed() {
        let recorded = id("recorded-1");
        assert_eq!(open(&key(1), Kind::Deleted(&recorded), TRACE).unwrap(), TRACE_V1);
        assert_eq!(&TRACE[..MARK_BYTES], b"NTTDELE1");
        assert_eq!(open(&key(1), meeting(&recorded), TRACE), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Deleted(&id("recorded-2")), TRACE), Err(SecretError::Forged));
    }

    #[test]
    fn what_is_sealed_opens_with_its_key_as_its_kind_and_under_its_name() {
        let recorded = id("recorded-1");
        let kinds = [
            meeting(&recorded),
            Kind::Index,
            Kind::Deleted(&recorded),
            Kind::Link,
            Kind::Devices,
            Kind::Search(&recorded, TAG),
        ];
        for kind in kinds {
            let sealed = seal(&key(1), kind, CLEAR).unwrap();
            assert_eq!(open(&key(1), kind, &sealed).unwrap(), CLEAR);
            assert!(!sealed.windows(CLEAR.len()).any(|window| window == CLEAR));
            assert!(!is_clear(&sealed));
        }
    }

    #[test]
    fn nothing_opens_with_another_key_kind_or_name() {
        let (recorded, other) = (id("recorded-1"), id("recorded-2"));
        let sealed = seal(&key(1), meeting(&recorded), CLEAR).unwrap();
        assert_eq!(open(&key(2), meeting(&recorded), &sealed), Err(SecretError::Forged));
        assert_eq!(open(&key(1), meeting(&other), &sealed), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Index, &sealed), Err(SecretError::Forged));
        let index = seal(&key(1), Kind::Index, CLEAR).unwrap();
        assert_eq!(open(&key(1), meeting(&recorded), &index), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Deleted(&recorded), &sealed), Err(SecretError::Forged));
        let trace = seal(&key(1), Kind::Deleted(&recorded), CLEAR).unwrap();
        assert_eq!(open(&key(1), meeting(&recorded), &trace), Err(SecretError::Forged));
    }

    #[test]
    fn one_bit_changed_anywhere_or_a_newer_seal_is_refused() {
        let recorded = id("recorded-1");
        let sealed = seal(&key(1), meeting(&recorded), CLEAR).unwrap();
        for at in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert_eq!(open(&key(1), meeting(&recorded), &changed), Err(SecretError::Forged), "byte {at}");
        }
        for cut in [0, MARK_BYTES, HEADER_BYTES, sealed.len() - 1] {
            assert_eq!(open(&key(1), meeting(&recorded), &sealed[..cut]), Err(SecretError::Forged));
        }
        let newer = [b"NTTMEET2".as_slice(), &sealed[MARK_BYTES..]].concat();
        assert_eq!(open(&key(1), meeting(&recorded), &newer), Err(SecretError::Forged));
    }

    #[test]
    fn only_the_json_of_before_the_seal_is_clear() {
        for clear in [VERSION_2, b"{}", b" \n\t{\"version\":1}"] {
            assert!(is_clear(clear));
        }
        for not in [WITNESS, b"", b"   ", b"[]", b"NTTMEET1{"] {
            assert!(!is_clear(not));
        }
    }

    #[test]
    fn damaged_bytes_are_refused_never_a_panic() {
        let recorded = id("recorded-1");
        let index = seal(&key(1), Kind::Index, VERSION_2).unwrap();
        let search = indexes::witness().encode().unwrap();
        each_damaged(&[WITNESS, &index, TRACE, SEARCH], 3_000, |file| {
            for kind in [meeting(&recorded), Kind::Index, Kind::Deleted(&recorded), Kind::Search(&recorded, TAG)] {
                if let Ok(opened) = open(&key(1), kind, file) {
                    let sealed = [VERSION_2, TRACE_V1, &search];
                    assert!(sealed.contains(&opened.as_slice()), "only the very bytes sealed open");
                }
            }
        });
    }

    #[test]
    fn the_witnesses_of_the_link_open_as_they_were_sealed() {
        assert_eq!(open(&key(1), Kind::Link, LINK).unwrap(), LINK_V1);
        assert_eq!(open(&key(1), Kind::Devices, DEVICES).unwrap(), DEVICES_V1);
        assert_eq!((&LINK[..MARK_BYTES], &DEVICES[..MARK_BYTES]), (b"NTTLINK1".as_slice(), b"NTTDEVS1".as_slice()));
        // What seals one opens neither the other nor a meeting, an index or a trace, whatever the key.
        let recorded = id("recorded-1");
        assert_eq!(open(&key(1), Kind::Devices, LINK), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Link, DEVICES), Err(SecretError::Forged));
        assert_eq!(open(&key(1), meeting(&recorded), LINK), Err(SecretError::Forged));
        assert_eq!(open(&key(2), Kind::Link, LINK), Err(SecretError::Forged));
    }

    #[test]
    fn the_witness_of_what_the_syncs_left_opens_as_it_was_sealed() {
        assert_eq!(open(&key(1), Kind::Synced, SYNCED).unwrap(), SYNCED_V1);
        assert_eq!(&SYNCED[..MARK_BYTES], b"NTTSYNC1");
        // What seals the devices opens it not, nor it the devices, whatever the key.
        assert_eq!(open(&key(1), Kind::Devices, SYNCED), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Synced, DEVICES), Err(SecretError::Forged));
        assert_eq!(open(&key(2), Kind::Synced, SYNCED), Err(SecretError::Forged));
    }

    #[test]
    fn the_witness_of_the_organisation_opens_as_it_was_sealed() {
        assert_eq!(open(&key(1), Kind::Organisation, ORGANISATION).unwrap(), ORGANISATION_V1);
        assert_eq!(&ORGANISATION[..MARK_BYTES], b"NTTORGA1");
        assert_eq!(open(&key(1), Kind::Devices, ORGANISATION), Err(SecretError::Forged));
        assert_eq!(open(&key(1), Kind::Organisation, DEVICES), Err(SecretError::Forged));
        assert_eq!(open(&key(2), Kind::Organisation, ORGANISATION), Err(SecretError::Forged));
    }

    #[test]
    fn the_witness_of_a_search_opens_as_it_was_sealed() {
        let recorded = id("recorded-1");
        let opened = open(&key(1), Kind::Search(&recorded, TAG), SEARCH).unwrap();
        assert_eq!(opened, indexes::witness().encode().unwrap());
        assert!(Index::decode(&opened).is_some());
        assert_eq!(&SEARCH[..MARK_BYTES], b"NTTSRCH1");
        // Under another tag it would pass for the index of another text, under another name for another meeting's.
        for kind in
            [Kind::Search(&recorded, "c6c714e2caf6db9e"), Kind::Search(&id("recorded-2"), TAG), meeting(&recorded)]
        {
            assert_eq!(open(&key(1), kind, SEARCH), Err(SecretError::Forged));
        }
        assert_eq!(open(&key(2), Kind::Search(&recorded, TAG), SEARCH), Err(SecretError::Forged));
    }

    #[test]
    fn a_seal_is_told_newer_by_its_mark_alone() {
        for (kind, newer) in [(Kind::Link, b"NTTLINK2"), (Kind::Devices, b"NTTDEVS2"), (Kind::Link, b"NTTLINK9")] {
            assert!(super::newer(kind, &[newer.as_slice(), &[0; 40]].concat()));
        }
        let ours = [LINK, DEVICES, WITNESS, b"NTTLINK1".as_slice()];
        for not in [
            b"".as_slice(),
            b"NTTLINK",
            b"NTTLINK2",
            b"NTTLINK0",
            b"NTTLINKx",
            b"NTTDEVS2xx",
            b"abcdefghijkl",
            b"{\"version\":2}",
        ] {
            assert!(!super::newer(Kind::Link, not), "{not:?}");
        }
        for file in ours {
            assert!(!super::newer(Kind::Link, file) && !super::newer(Kind::Devices, file));
        }
        assert!(!super::newer(Kind::Link, b"NTTDEVS2xxxx"), "the mark of another kind is not this kind's");
    }
}
