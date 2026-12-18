use std::fs;
use std::path::Path;

use notitia::Session;

use crate::seal::{KEY_BYTES, SALT_BYTES, Seal};

// The file in which this computer kept how the meetings were filed, before the core held it (ADR 0020, rule 39): its
// first byte the version, then the salt of its key, then the seal. Given to the core once, then set aside, never deleted:
// a fault here must not lose what the user filed. A file that will not open stays, and is tried again at each launch.
const FILE: &str = "organisation.seal";
const TAKEN: &str = "organisation.seal.v1";
const PURPOSE: &str = "notitia-desktop/organisation";
const ABOUT: &[u8] = b"notitia-desktop/organisation/v1";
const VERSION: u8 = 1;

pub(crate) fn take(root: &Path, app_key: &[u8; KEY_BYTES], session: &Session) {
    let path = root.join(FILE);
    let Ok(bytes) = fs::read(&path) else { return };
    let Some(clear) = open(&bytes, app_key) else { return };
    if session.take_organisation(&clear).is_ok() {
        let _ = fs::rename(&path, root.join(TAKEN));
    }
}

fn open(bytes: &[u8], app_key: &[u8; KEY_BYTES]) -> Option<Vec<u8>> {
    let (version, rest) = bytes.split_first()?;
    if *version != VERSION || rest.len() < SALT_BYTES {
        return None;
    }
    let (salt, sealed) = rest.split_at(SALT_BYTES);
    let seal = Seal::derive(app_key, PURPOSE, salt.try_into().ok()?).ok()?;
    seal.open(ABOUT, sealed).ok()
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    // As the computer wrote it before the core held the organisation.
    pub fn sealed(app_key: &[u8; KEY_BYTES], clear: &[u8]) -> Vec<u8> {
        let salt = [7; SALT_BYTES];
        let seal = Seal::derive(app_key, PURPOSE, &salt).unwrap();
        [&[VERSION][..], &salt, &seal.seal(ABOUT, clear).unwrap()].concat()
    }

    pub fn write(root: &Path, app_key: &[u8; KEY_BYTES], clear: &[u8]) {
        fs::write(root.join(FILE), sealed(app_key, clear)).unwrap();
    }

    pub fn is_taken(root: &Path) -> bool {
        !root.join(FILE).exists() && root.join(TAKEN).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_version_under_the_key_of_the_app_opens() {
        let key = [1; KEY_BYTES];
        let sealed = testing::sealed(&key, b"{}");
        assert_eq!(open(&sealed, &key).as_deref(), Some(&b"{}"[..]));
        assert_eq!(open(&sealed, &[2; KEY_BYTES]), None);
        let mut newer = sealed.clone();
        newer[0] = 2;
        assert_eq!(open(&newer, &key), None);
        assert_eq!(open(&sealed[..20], &key), None);
        assert_eq!(open(&[], &key), None);
    }
}
