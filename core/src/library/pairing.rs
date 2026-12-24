use std::io;
use std::sync::Arc;

use time::{Duration, UtcDateTime};

use super::devices::{Card, Devices, Linking};
use super::ranked::Held;
use super::store::Found;
use super::{Event, Library, Linked, lock};
use crate::secret::noise::{Identity, PublicKey, Secret};

// What the link keeps of the device and of the others (docs/adr/0020-lien-entre-appareils.md, rules 16 to 22). Three
// locks hold it, each of its own and never two at once: the key pair, "My devices", and the QR being shown. What needs
// two of them reads one, lets it go, then takes the other.

// How long a QR is good for, from the hour it was made.
pub(crate) const INVITATION: Duration = Duration::minutes(5);

// The key pair of this device.
pub(super) enum Own {
    // The file is not read before the first pairing: a launch writes nothing more.
    Unread,
    Held(Arc<Identity>),
    // A file of the key that a newer app wrote: no key is drawn over it, and nothing is linked until the app is updated.
    Blocked,
}

// Whether the devices may be read and changed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Open,
    // The file is a newer app's: it is never written over, and nobody is trusted until the app is updated.
    Newer,
    // The file could not be read now, or there is no key of the app to read it with, which does not say what is in it:
    // nobody is trusted, nothing is written over it, and it is read again at the next call.
    Unread,
}

// The document of the linked devices, as it stands in memory, which the file follows.
pub(super) struct Known {
    pub devices: Devices,
    // The file is behind: a full disk, say. Written again at the next tidy-up.
    pub unwritten: bool,
    pub access: Access,
}

impl Known {
    // What the file says.
    pub(super) fn read(found: io::Result<Found<Devices>>) -> Self {
        let (devices, access) = match found {
            Ok(Found::Read(devices)) => (devices, Access::Open),
            Ok(Found::Absent | Found::Lost) => (Devices::default(), Access::Open),
            Ok(Found::Foreign) => (Devices::default(), Access::Newer),
            Err(_) => (Devices::default(), Access::Unread),
        };
        Self { devices, unwritten: false, access }
    }

    // The one rule of whether the link may be used: its devices are read, and the app has a key to keep them with.
    pub(super) fn is_open(&self) -> bool {
        self.access == Access::Open
    }
}

// The QR being shown. In memory only: a secret that reached the disk could be read later. A new one replaces it, and a
// pairing that succeeds uses it up.
pub(super) struct Invitation {
    secret: Secret,
    name: String,
    until: UtcDateTime,
}

// Where a key stands with this device.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) enum Standing {
    Linked,
    Forgotten,
    Unknown,
    // Nobody is known: the app has no key to read the devices with, or the file is not one to be read now.
    Locked,
}

impl Library {
    // The documents of the link, read again first if the last read failed.
    pub(super) fn known(&self) -> Held<'_, Known> {
        let mut known = lock(&self.devices);
        if known.access == Access::Unread {
            *known = Known::read(self.store.devices());
        }
        known
    }

    // The key pair this device has, never drawn here: a stranger who opens a connection, or a device that is asked for
    // a key it does not know, makes none. None without the key of the app, which seals it, before the first pairing,
    // and while the files of the link are ones this app cannot read.
    pub(crate) fn identity(&self) -> Option<Arc<Identity>> {
        self.own(false)
    }

    // The first pairing draws it, and a key the user's other devices forgot is replaced by a new one: the only way back
    // for a device that was forgotten, with a new pairing.
    pub(crate) fn pairing_identity(&self) -> Option<Arc<Identity>> {
        self.own(true)
    }

    fn own(&self, pairing: bool) -> Option<Arc<Identity>> {
        if !self.known().is_open() {
            return None;
        }
        let held = self.loaded(pairing)?;
        // Read with the lock of the key let go.
        if pairing && self.standing(&held.public()) == Standing::Forgotten {
            return self.replaced(&held);
        }
        Some(held)
    }

    fn loaded(&self, draw: bool) -> Option<Arc<Identity>> {
        let mut own = lock(&self.identity);
        match &*own {
            Own::Held(held) => return Some(held.clone()),
            Own::Blocked => return None,
            Own::Unread => {}
        }
        match self.store.link() {
            Ok(Found::Read(identity)) => {
                let held = Arc::new(identity);
                *own = Own::Held(held.clone());
                Some(held)
            }
            // Never drawn, or sealed by a key the system lost: this one is replaced (a lost key is T-58, rule K1).
            Ok(Found::Absent | Found::Lost) if draw => self.drawn(&mut own),
            Ok(Found::Absent | Found::Lost) => None,
            Ok(Found::Foreign) => {
                *own = Own::Blocked;
                None
            }
            // Tried again at the next call.
            Err(_) => None,
        }
    }

    // `old` unless another thread replaced it first.
    fn replaced(&self, old: &Arc<Identity>) -> Option<Arc<Identity>> {
        let mut own = lock(&self.identity);
        match &*own {
            Own::Held(held) if !Arc::ptr_eq(held, old) => Some(held.clone()),
            Own::Held(_) => self.drawn(&mut own),
            Own::Unread | Own::Blocked => None,
        }
    }

    // The key of this device, which the device it pairs with forgot: forgotten here too, as it will be everywhere after
    // the next sync, and replaced by a new one, written before it is told.
    pub(crate) fn renewed_identity(&self, old: PublicKey) -> Option<Arc<Identity>> {
        self.forget(old);
        self.pairing_identity().filter(|identity| identity.public() != old)
    }

    // The spare key a pairing linked this device by, its own being forgotten there. The old one is forgotten here first:
    // a spare that cannot be written leaves a key renewed at the next pairing. False when the spare is not the key now,
    // or another thread replaced the old one first.
    pub(crate) fn adopt(&self, old: PublicKey, spare: Identity) -> bool {
        self.forget(old);
        if self.standing(&old) != Standing::Forgotten {
            return false;
        }
        let mut own = lock(&self.identity);
        let holds_old = matches!(&*own, Own::Held(held) if held.public() == old);
        if !holds_old || self.store.keep_link(&spare).is_err() {
            return false;
        }
        *own = Own::Held(Arc::new(spare));
        true
    }

    // Written before it is used: a key shown in a QR and lost to a failed write would be one no device could reach.
    fn drawn(&self, own: &mut Own) -> Option<Arc<Identity>> {
        let identity = Identity::draw().ok()?;
        self.store.keep_link(&identity).ok()?;
        let held = Arc::new(identity);
        *own = Own::Held(held.clone());
        Some(held)
    }

    pub(crate) fn standing(&self, key: &PublicKey) -> Standing {
        let known = self.known();
        match &known.devices {
            _ if !known.is_open() => Standing::Locked,
            devices if devices.forgets(key) => Standing::Forgotten,
            devices if devices.trusts(key) => Standing::Linked,
            _ => Standing::Unknown,
        }
    }

    // Whether `key` is believed when it says the key of this device is forgotten (rule 22): a device linked here, or once
    // linked, or any device while this one is linked to no other and has no link to lose. A stranger believed otherwise
    // would make every device forget this one after the next sync.
    pub(crate) fn heeds(&self, key: &PublicKey) -> bool {
        match self.standing(key) {
            Standing::Linked | Standing::Forgotten => true,
            Standing::Unknown => !self.links_another(),
            Standing::Locked => false,
        }
    }

    // The others send this device its own key back as linked: it is no other device.
    fn links_another(&self) -> bool {
        let own = self.identity().map(|identity| identity.public());
        self.known().devices.linked.keys().any(|key| Some(*key) != own)
    }

    // Linked, or its name told again. None while the devices cannot be read.
    pub(crate) fn link_device(&self, key: PublicKey, card: &Card) -> Option<Linking> {
        let mut known = self.known();
        if !known.is_open() {
            return None;
        }
        let stamp = self.stamper.next(self.now());
        let linking = known.devices.link(key, card, &stamp);
        let changed = matches!(linking, Linking::Added | Linking::Renamed);
        if changed {
            self.settle_devices(&mut known);
        }
        drop(known);
        if changed {
            self.tell_devices();
        }
        Some(linking)
    }

    // What the user asks for: a device linked here, and not this one. Any other key is only the verdict of another device
    // (`forget`): an app at fault that asked for it would make every device forget this one, or a key nobody linked.
    pub(crate) fn forget_linked(&self, key: PublicKey) -> bool {
        let own = self.identity().is_some_and(|identity| identity.public() == key);
        !own && self.standing(&key) == Standing::Linked && self.forget(key)
    }

    // Forgotten for good, on every device after the next sync: the choice of the user, and the verdict that a key of
    // this device was forgotten. Whether it changed.
    pub(crate) fn forget(&self, key: PublicKey) -> bool {
        let (device, now) = (self.stamper.device(), self.now());
        let mut known = self.known();
        if !known.is_open() || !known.devices.forget(key, device, now) {
            return false;
        }
        self.settle_devices(&mut known);
        drop(known);
        self.tell_devices();
        true
    }

    // The devices as the app lists them: those linked, and not this one. Read and told under one lock, with the others
    // let go in between: a list read before another change is never told after it.
    pub(super) fn tell_devices(&self) {
        let _announcing = lock(&self.announcing);
        let own = self.identity().map(|identity| identity.public());
        let known = self.known();
        let linked = known.devices.linked.iter().filter(|(key, _)| Some(**key) != own);
        let linked: Vec<(PublicKey, Linked)> = linked
            .map(|(key, paired)| {
                let told = Linked {
                    key: key.to_string(),
                    device: paired.device.clone(),
                    name: paired.name.clone(),
                    synced_at: None,
                    address: None,
                    sync_by_hand: false,
                };
                (*key, told)
            })
            .collect();
        let open = known.is_open();
        drop(known);
        let keys: Vec<PublicKey> = linked.iter().map(|(key, _)| *key).collect();
        let (mut lasts, by_hand) = self.lasts(open.then_some(keys.as_slice()));
        let linked = linked.into_iter().map(|(key, told)| {
            let told = Linked { sync_by_hand: by_hand.contains(&key), ..told };
            match lasts.remove(&key) {
                Some(last) => Linked { synced_at: Some(last.synced_at), address: last.address, ..told },
                None => told,
            }
        });
        let devices = if open { linked.collect() } else { Vec::new() };
        self.listener.on_event(&Event::Devices { devices });
        self.rename_conflicts();
    }

    // A QR for `name` to show: a secret drawn for it, which replaces the one before. None when nothing can be linked.
    pub(crate) fn invite(&self, name: &str) -> Option<(PublicKey, Secret)> {
        let identity = self.pairing_identity()?;
        let secret = Secret::draw().ok()?;
        let shown = Invitation { secret: secret.clone(), name: name.to_owned(), until: self.now() + INVITATION };
        *lock(&self.invitation) = Some(shown);
        Some((identity.public(), secret))
    }

    // The secret of the QR being shown, while it is good.
    pub(crate) fn invitation(&self) -> Option<Secret> {
        let now = self.now();
        lock(&self.invitation).as_ref().filter(|shown| now <= shown.until).map(|shown| shown.secret.clone())
    }

    // Used up in one move, under its lock: of two devices that scanned the same QR, one gets the name it carried.
    // None when it is gone, replaced, or too old.
    pub(crate) fn take_invitation(&self, secret: &Secret) -> Option<String> {
        let now = self.now();
        let mut shown = lock(&self.invitation);
        if shown.as_ref().is_some_and(|shown| shown.secret == *secret && now <= shown.until) {
            return shown.take().map(|shown| shown.name);
        }
        None
    }

    // The file of the devices, if it could not be written when they changed.
    pub(crate) fn keep_devices(&self) {
        let mut known = self.known();
        if known.unwritten && known.is_open() {
            known.unwritten = self.store.keep_devices(&known.devices).is_err();
        }
    }

    pub(super) fn settle_devices(&self, known: &mut Known) {
        known.unwritten = self.store.keep_devices(&known.devices).is_err();
    }
}

#[cfg(test)]
impl Library {
    // The file of the devices as a newer app's, from now on.
    pub(crate) fn lock_devices(&self) {
        lock(&self.devices).access = Access::Newer;
    }

    // What "My devices" says of a key: the card it was linked with.
    pub(crate) fn card_of(&self, key: &PublicKey) -> Option<Card> {
        let known = self.known();
        known.devices.linked.get(key).map(|paired| Card { device: paired.device.clone(), name: paired.name.clone() })
    }
}

#[cfg(test)]
mod tests {
    use crate::library::Origin;
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;
    use time::macros::utc_datetime;

    use super::*;
    use crate::library::sealed::{self, Kind};
    use crate::library::{Clock, Event, Listener};
    use crate::secret::testing::{hex, key as sealing};

    struct Mute;

    impl Listener for Mute {
        fn on_event(&self, _: &Event) {}
    }

    const NOW: UtcDateTime = utc_datetime!(2026-12-03 10:00);

    fn open(folder: &Path, seal: Option<u8>) -> Library {
        let clock: Clock = Box::new(|| NOW);
        Library::open_at(folder.into(), seal.map(sealing), Arc::new(Mute), clock).unwrap()
    }

    fn launched() -> (TempDir, Library) {
        let folder = tempfile::tempdir().unwrap();
        let library = open(folder.path(), Some(1));
        (folder, library)
    }

    fn linked(library: &Library) -> bool {
        let card = Card::new("device-2", "Bureau");
        library.link_device(Identity::draw().unwrap().public(), &card).is_some_and(|linking| linking == Linking::Added)
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn nothing_is_drawn_before_a_pairing_and_nothing_is_written() {
        let (folder, library) = launched();
        assert!(library.identity().is_none() && library.invitation().is_none());
        assert_eq!(library.standing(&Identity::draw().unwrap().public()), Standing::Unknown);
        let before = files(folder.path());
        assert!(!before.contains(&"link".into()) && !before.contains(&"devices".into()));
        // Nor does a connection from a stranger, or one that asks for a key unknown here, make a key.
        let library = Arc::new(library);
        let mut stranger = crate::opening::Opening::answer(&library);
        assert!(stranger.receive(b"NTTLINK1L").end.is_some());
        let unknown = Identity::draw().unwrap().public();
        assert!(crate::opening::Opening::dial(&library, unknown).is_err());
        assert!(library.identity().is_none());
        assert_eq!(files(folder.path()), before);
    }

    #[test]
    fn the_key_is_drawn_at_the_first_pairing_and_is_the_same_ever_after() {
        let (folder, library) = launched();
        let key = library.pairing_identity().unwrap().public();
        assert!(files(folder.path()).contains(&"link".into()));
        assert_eq!(library.identity().unwrap().public(), key);
        assert_eq!(library.pairing_identity().unwrap().public(), key);
        drop(library);
        let again = open(folder.path(), Some(1));
        assert_eq!(again.identity().unwrap().public(), key, "read, not drawn again, by a library that did not draw it");
        assert_eq!(again.pairing_identity().unwrap().public(), key);
    }

    #[test]
    fn two_threads_asking_at_once_draw_one_key() {
        let (folder, library) = launched();
        let library = Arc::new(library);
        let keys: Vec<PublicKey> = std::thread::scope(|scope| {
            let drawing: Vec<_> = (0..8)
                .map(|_| {
                    let library = library.clone();
                    scope.spawn(move || library.pairing_identity().unwrap().public())
                })
                .collect();
            drawing.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        assert!(keys.iter().all(|key| *key == keys[0]));
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).identity().unwrap().public(), keys[0]);
    }

    #[test]
    fn without_the_key_of_the_app_there_is_no_key_and_nothing_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let library = open(folder.path(), None);
        assert!(library.pairing_identity().is_none() && library.invite("Bureau").is_none());
        assert!(!linked(&library), "it links in memory what it cannot keep, never");
        // Nor is a document of another device merged, in memory, where it could not be kept.
        let key = Identity::draw().unwrap().public();
        let mut received = Devices::default();
        received.link(key, &Card::new("device-2", "Bureau"), &crate::meeting::stamps::stamp(NOW, 0, "device-2"));
        assert!(library.receive(super::super::link::Document::Devices(received), &Origin::first_sync()).is_err());
        assert_eq!(library.standing(&key), Standing::Locked);
        assert_eq!(files(folder.path()), ["device", "lock"]);
    }

    #[test]
    fn a_key_whose_file_no_longer_opens_is_replaced() {
        let (folder, library) = launched();
        let old = library.pairing_identity().unwrap().public();
        drop(library);
        // The app key was lost and drawn again (T-58, rule K1): the file carries our seal and does not open.
        let other = open(folder.path(), Some(9));
        let new = other.pairing_identity().unwrap().public();
        assert_ne!(new, old);
        drop(other);
        assert_eq!(open(folder.path(), Some(9)).identity().unwrap().public(), new, "the new one is kept");
        // Damaged under our mark, then nothing like a seal at all: all replaced, none locks the link.
        let mark = fs::read(folder.path().join("link")).unwrap()[..8].to_vec();
        for junk in
            [[mark.clone(), vec![7; 40]].concat(), mark, Vec::new(), b"abc".to_vec(), b"{\"version\":1}".to_vec()]
        {
            fs::write(folder.path().join("link"), &junk).unwrap();
            let library = open(folder.path(), Some(9));
            assert!(library.identity().is_none(), "never drawn before a pairing");
            let key = library.pairing_identity().unwrap().public();
            drop(library);
            assert_eq!(open(folder.path(), Some(9)).identity().unwrap().public(), key);
        }
    }

    // What a newer app wrote: stays as it is, to the byte, and nothing is linked until the app is updated.
    #[test]
    fn a_key_file_of_a_newer_app_stays_as_it_is_and_nothing_is_linked() {
        let secret = hex(&[7; 32]);
        let version_2 = format!("{{\"version\":2,\"x25519\":\"{secret}\"}}");
        let sealed_version_2 = sealed::seal(&sealing(1), Kind::Link, version_2.as_bytes()).unwrap();
        let newer_seal = [b"NTTLINK2".as_slice(), &[3; 60]].concat();
        for newer in [sealed_version_2, newer_seal] {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("link"), &newer).unwrap();
            let library = Arc::new(open(folder.path(), Some(1)));
            assert!(library.identity().is_none() && library.pairing_identity().is_none());
            assert!(library.invite("Bureau").is_none());
            let scanned = Identity::draw().unwrap().public();
            assert!(crate::opening::Opening::dial(&library, scanned).is_err());
            assert_eq!(fs::read(folder.path().join("link")).unwrap(), newer);
        }
    }

    #[test]
    fn the_devices_are_kept_sealed_and_read_back_after_a_launch() {
        let (folder, library) = launched();
        assert!(linked(&library));
        let file = fs::read(folder.path().join("devices")).unwrap();
        assert!(file.starts_with(b"NTTDEVS1") && !file.windows(6).any(|window| window == b"Bureau"));
        drop(library);
        let again = open(folder.path(), Some(1));
        let known = again.known();
        assert_eq!(known.devices.linked.len(), 1);
        assert_eq!(known.devices.linked.values().next().map(|paired| paired.name.as_str()), Some("Bureau"));
        // Opened with another key: replaced with an empty document, as a meeting of another key is not read.
        drop(known);
        drop(again);
        let other = open(folder.path(), Some(9));
        assert!(other.known().devices.linked.is_empty());
        assert!(linked(&other));
        drop(other);
        assert_eq!(open(folder.path(), Some(9)).known().devices.linked.len(), 1);
    }

    #[test]
    fn a_devices_file_of_a_newer_app_is_never_written_over_and_trusts_no_one() {
        let (folder, library) = launched();
        let key = Identity::draw().unwrap().public();
        assert_eq!(library.link_device(key, &Card::new("device-2", "Bureau")), Some(Linking::Added));
        drop(library);
        let newer = sealed::seal(&sealing(1), Kind::Devices, br#"{"version":2,"linked":{}}"#).unwrap();
        fs::write(folder.path().join("devices"), &newer).unwrap();
        let library = open(folder.path(), Some(1));
        assert_eq!(library.standing(&key), Standing::Locked);
        assert!(library.link_device(key, &Card::new("device-2", "Bureau")).is_none());
        assert!(!library.forget(key));
        assert!(library.pairing_identity().is_none() && library.document_is_refused());
        assert_eq!(fs::read(folder.path().join("devices")).unwrap(), newer);
    }

    #[test]
    fn a_devices_file_that_cannot_be_read_now_is_read_again_and_never_written_over() {
        let (folder, library) = launched();
        let key = Identity::draw().unwrap().public();
        assert_eq!(library.link_device(key, &Card::new("device-2", "Bureau")), Some(Linking::Added));
        drop(library);
        // A read that fails for another reason than the file being missing: a folder in its place, say.
        let path = folder.path().join("devices");
        let kept = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let library = open(folder.path(), Some(1));
        assert_eq!(library.standing(&key), Standing::Locked);
        assert!(library.link_device(key, &Card::new("device-2", "Bureau")).is_none());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, &kept).unwrap();
        assert_eq!(library.standing(&key), Standing::Linked, "read again, and what was there is there");
    }

    // `fs::read` says the same "permission denied" when the system refuses the file as when the key of the app is
    // missing: the first is no empty document, which the next link would write over the real one.
    #[cfg(unix)]
    #[test]
    fn a_devices_file_the_system_refuses_to_read_is_never_written_over() {
        use std::os::unix::fs::PermissionsExt;

        let (folder, library) = launched();
        let key = Identity::draw().unwrap().public();
        assert_eq!(library.link_device(key, &Card::new("device-2", "Bureau")), Some(Linking::Added));
        drop(library);
        let path = folder.path().join("devices");
        let kept = fs::read(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        // A superuser reads anything: nothing would be proven.
        if fs::read(&path).is_ok() {
            return;
        }
        let library = open(folder.path(), Some(1));
        assert_eq!(library.standing(&key), Standing::Locked, "nobody is believed");
        let other = Identity::draw().unwrap().public();
        assert!(library.link_device(other, &Card::new("device-3", "Tablette")).is_none());
        assert!(!library.forget(key));
        assert!(library.pairing_identity().is_none());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), kept, "never written over");
        assert_eq!(library.standing(&key), Standing::Linked, "read again at the next call");
    }

    #[test]
    fn a_devices_file_that_could_not_be_written_is_written_at_the_next_tidy_up() {
        let (folder, library) = launched();
        // The draft cannot be made: the file stays behind.
        fs::create_dir(folder.path().join("devices.tmp")).unwrap();
        assert!(linked(&library));
        assert!(!folder.path().join("devices").exists());
        library.keep_devices();
        assert!(!folder.path().join("devices").exists(), "still failing, still held");
        fs::remove_dir(folder.path().join("devices.tmp")).unwrap();
        library.keep_devices();
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).known().devices.linked.len(), 1);
    }

    #[test]
    fn a_device_heeds_those_linked_or_once_linked_and_anyone_while_it_is_linked_to_no_other() {
        let (_folder, library) = launched();
        let [linked, forgotten, stranger] = [(); 3].map(|_| Identity::draw().unwrap().public());
        assert!(library.heeds(&stranger), "linked to nobody, it has no link to lose");
        // Its own key, which the others send back as linked, is no other device.
        let own = library.pairing_identity().unwrap().public();
        assert_eq!(library.link_device(own, &Card::new("device-1", "Pixel")), Some(Linking::Added));
        assert!(library.heeds(&stranger));
        assert_eq!(library.link_device(linked, &Card::new("device-2", "Bureau")), Some(Linking::Added));
        assert!(library.forget(forgotten));
        assert!(library.heeds(&linked) && library.heeds(&forgotten) && !library.heeds(&stranger));
        library.lock_devices();
        assert!(!library.heeds(&linked), "nobody is heeded while the devices cannot be read");
    }

    #[test]
    fn a_key_the_other_forgot_is_forgotten_here_and_renewed_once() {
        let (folder, library) = launched();
        let old = library.pairing_identity().unwrap().public();
        let new = library.renewed_identity(old).unwrap().public();
        assert_ne!(new, old);
        assert_eq!(library.standing(&old), Standing::Forgotten);
        assert_eq!(library.renewed_identity(old).unwrap().public(), new, "another thread asking finds it renewed");
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).identity().unwrap().public(), new, "written before it is told");
    }

    #[test]
    fn a_spare_is_taken_only_in_place_of_the_key_held() {
        let (folder, library) = launched();
        let old = library.pairing_identity().unwrap().public();
        let other = Identity::draw().unwrap().public();
        assert!(!library.adopt(other, Identity::draw().unwrap()), "not in place of a key this device does not hold");
        assert_eq!(library.identity().unwrap().public(), old);
        let spare = Identity::draw().unwrap();
        let key = spare.public();
        assert!(library.adopt(old, spare));
        assert_eq!((library.identity().unwrap().public(), library.standing(&old)), (key, Standing::Forgotten));
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).identity().unwrap().public(), key);
        // Nor while the devices cannot be read, where the old key cannot be forgotten first.
        let library = open(folder.path(), Some(1));
        library.lock_devices();
        assert!(!library.adopt(key, Identity::draw().unwrap()));
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).identity().unwrap().public(), key, "nothing was written");
    }

    #[test]
    fn the_qr_is_kept_in_memory_alone() {
        let (folder, library) = launched();
        let (_, secret) = library.invite("Bureau").unwrap();
        let text = secret.hex();
        // Windows refuses to read the lock file while the library holds it, and it is empty.
        for name in files(folder.path()).into_iter().filter(|name| name != "lock") {
            let bytes = fs::read(folder.path().join(&name)).unwrap();
            let text = text.as_bytes();
            assert!(!bytes.windows(text.len()).any(|window| window == text), "{name}");
        }
        drop(library);
        assert!(open(folder.path(), Some(1)).invitation().is_none(), "a QR does not outlive a launch");
    }

    #[test]
    fn the_qr_is_used_up_in_one_move_with_the_name_it_carried() {
        let (_folder, library) = launched();
        let (_, secret) = library.invite("Bureau").unwrap();
        let other = Secret::draw().unwrap();
        assert_eq!(library.take_invitation(&other), None, "another secret takes nothing");
        assert!(library.invitation().is_some());
        assert_eq!(library.take_invitation(&secret).as_deref(), Some("Bureau"));
        assert_eq!(library.take_invitation(&secret), None);
        assert!(library.invitation().is_none());
    }

    impl Library {
        // The documents of the link are refused as long as the file is a newer app's.
        fn document_is_refused(&self) -> bool {
            let received = super::super::link::Document::Devices(Devices::default());
            self.receive(received, &Origin::first_sync()).is_err()
        }
    }

    // Held for the session: two threads that read and write "My devices" at once keep every device.
    #[test]
    fn devices_linked_from_several_threads_are_all_kept() {
        let (folder, library) = launched();
        let library = Arc::new(library);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let library = library.clone();
                scope.spawn(move || assert!(linked(&library)));
            }
        });
        drop(library);
        assert_eq!(open(folder.path(), Some(1)).known().devices.linked.len(), 8);
    }
}
