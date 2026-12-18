use std::cmp::Ordering;
use std::mem;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::library::Library;
use crate::library::devices::{Card, Linking};
use crate::library::pairing::Standing;
use crate::secret::SecretError;
use crate::secret::noise::{Channel, Handshake, Identity, Mode, PublicKey, Secret};

// How two devices open a connection (docs/adr/0020-lien-entre-appareils.md, rules 20 to 25), with no input nor output:
// messages go in, messages come out, and a connection carries them on a socket, each with its length (src/connection.rs).
//
// Five messages, the first four from one to the other in turn:
//   0 opens → answers  the header, in clear: its mark, its version and its mode
//   1 opens → answers  Noise, `e, es`: the key the one who opens aimed at is the answerer's, or it ends here
//   2 answers → opens  Noise, `e, ee`
//   3 opens → answers  Noise, `s, se` and, for a pairing, the secret of the QR: its key, then its card, with what a
//                      removal asks of the pairing
//   4 answers → opens  the first frame of the channel: the verdict, and for a pairing the card of the answerer, with
//                      the keys a removal renewed
// What is said before the first message is the prologue of Noise: a header changed on the way fails the handshake.

const MARK: &[u8; 7] = b"NTTLINK";
// 2: the last `Over` of a connection carries the conflicts its sender noted (src/connection/message.rs), which a
// version 1 would take for a broken message.
const VERSION: u8 = b'2';
const HEADER_BYTES: usize = MARK.len() + 2;
const PAIRING: u8 = b'P';
const LINKED: u8 = b'L';
// What a QR is read from: the text of one is a few hundred characters.
const MOST_QR_CHARS: usize = 1_024;
const MOST_ADDRESS_CHARS: usize = 255;
const QR_MARK: &str = "NOTITIA1";

// Why a connection did not open, or ended as it did: what an app is told, in these words.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    // The other device speaks a newer version: this app is the one to update. Told before anything is encrypted.
    Newer,
    // It speaks an older one.
    Older,
    // A device the user forgot, or this one forgotten by the other: a new pairing links it again by a new key.
    Forgotten,
    // The other does not know this device, or this one the other.
    Unknown,
    // The QR was taken by another scan: the one who opens hears it only when two scans of one QR race. A QR used up or
    // too old closes the connection at its header, without a word, and a replaced one fails at the third message.
    Expired,
    // Bytes damaged, forged, out of order, or aimed at a key that is not the answerer's: nothing more is said of it.
    Broken,
    // This device cannot open one: the app has no key, a file of the link is a newer app's or cannot be read now, or the
    // system gives no randomness.
    Locked,
}

pub(crate) enum End {
    // Both sides proved their key: the channel goes on from here, with the key the other device is linked by, which a
    // pairing after a removal renews after the handshake.
    Opened { channel: Channel, peer: PublicKey },
    Refused(Refused),
}

// What a message gave: the messages to send, in order, and whether the connection is over. A connection that ended
// says nothing more.
#[derive(Default)]
pub(crate) struct Step {
    pub send: Vec<Vec<u8>>,
    pub end: Option<End>,
}

// What a QR says, read: the key to aim at, the secret that proves the scan, and where to connect.
pub(crate) struct Scanned {
    key: PublicKey,
    secret: Secret,
    address: String,
}

impl Scanned {
    // `NOTITIA1:<KEY>:<SECRET>:<address>`, the hexadecimal in capitals as a QR writes it densest.
    pub fn read(text: &str) -> Option<Self> {
        if text.len() > MOST_QR_CHARS {
            return None;
        }
        let rest = text.strip_prefix(QR_MARK)?.strip_prefix(':')?;
        let mut parts = rest.splitn(3, ':');
        let (key, secret, address) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Self { key: PublicKey::parse(key)?, secret: Secret::parse(secret)?, address: address_of(address)? })
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "the tests read the key a QR aims at"))]
    pub fn key(&self) -> PublicKey {
        self.key
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

// Where to connect is the app's to say and to use: the core only keeps it from being nothing, or longer than a QR.
fn address_of(address: &str) -> Option<String> {
    let sound = !address.is_empty()
        && address.chars().count() <= MOST_ADDRESS_CHARS
        && !address.chars().any(|c| c.is_control() || c.is_whitespace());
    sound.then(|| address.to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Said {
    Linked,
    Forgotten,
    Unknown,
    Expired,
    // Any verdict this app does not know: a newer app's. Read, never sent.
    #[serde(other)]
    Newer,
}

#[derive(Serialize, Deserialize)]
struct Verdict {
    verdict: Said,
    // Of the answerer, for a pairing that was accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    card: Option<Card>,
    // The new key of the answerer, linked in place of the key of the QR, which the one who scans asked it to renew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<PublicKey>,
    // The one who scans is linked by its spare key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    spare: bool,
}

// What the one who scans says of itself in the third message of a pairing: its card, and what a removal asks of the
// pairing (rule 22). Without the two, the bytes of a card alone.
#[derive(Serialize, Deserialize)]
struct Joining {
    #[serde(flatten)]
    card: Card,
    // The key of the QR is forgotten by the one who scans: the one who answers is linked by a new one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    renew: bool,
    // A key to link the one who scans by, should its own be forgotten by the one who answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spare: Option<PublicKey>,
}

// A pairing as the one who scans asks it, kept until the verdict: the spare key is written only if it is taken.
struct Asking {
    card: Card,
    renew: bool,
    spare: Option<Identity>,
}

impl Asking {
    fn joining(&self) -> Joining {
        Joining { card: self.card.clone(), renew: self.renew, spare: self.spare.as_ref().map(Identity::public) }
    }
}

impl Said {
    // What a device says of a key: nothing when it cannot tell, and the connection ends there.
    fn of(standing: Standing) -> Result<Self, Refused> {
        match standing {
            Standing::Linked => Ok(Self::Linked),
            Standing::Forgotten => Ok(Self::Forgotten),
            Standing::Unknown => Ok(Self::Unknown),
            Standing::Locked => Err(Refused::Locked),
        }
    }

    // Why the connection did not open, from the verdict: the one place a verdict becomes a refusal.
    fn refused(&self) -> Option<Refused> {
        match self {
            Self::Linked => None,
            Self::Forgotten => Some(Refused::Forgotten),
            Self::Unknown => Some(Refused::Unknown),
            Self::Expired => Some(Refused::Expired),
            Self::Newer => Some(Refused::Newer),
        }
    }
}

impl Verdict {
    fn of(verdict: Said) -> Self {
        Self { verdict, card: None, key: None, spare: false }
    }
}

enum State {
    // Answering: the header is next.
    Header,
    // The first message, in the mode the header said: with the secret of the QR for a pairing, and the key this device
    // answers with.
    One { handshake: Handshake, secret: Option<Secret>, own: PublicKey },
    Three { handshake: Handshake, secret: Option<Secret>, own: PublicKey },
    // Opening: the second message is next, then the first frame.
    Two { handshake: Handshake, to: Aim, asking: Option<Asking> },
    Verdict { channel: Channel, to: Aim, asking: Option<Asking> },
    Over,
}

// The device a connection opens to, and the key of this one it opens with.
struct Aim {
    key: PublicKey,
    own: PublicKey,
}

// What a message made of the connection: on to the next state, or over, and then it says what it ends with.
enum Moved {
    On(Box<State>, Vec<Vec<u8>>),
    Over(Vec<Vec<u8>>, End),
}

// One connection, of the device that opened it or of the one that answered. The library is held, not borrowed: the
// connection lives on its own thread of the app.
pub(crate) struct Opening {
    library: Arc<Library>,
    state: State,
    // A pairing, by a QR: from the start for the one who scans, from a sound header for the one who answers.
    pairing: bool,
}

fn header(mode: u8) -> [u8; HEADER_BYTES] {
    let mut header = [VERSION; HEADER_BYTES];
    header[..MARK.len()].copy_from_slice(MARK);
    header[HEADER_BYTES - 1] = mode;
    header
}

// What a version reads of another: the mark, then the digit of its version, and nothing else. Everything a newer
// version changes after them (a mode, a length) is its own to read.
fn version_of(message: &[u8]) -> Option<Ordering> {
    let digit = message.strip_prefix(MARK.as_slice())?.first().filter(|digit| digit.is_ascii_digit())?;
    Some(digit.cmp(&VERSION))
}

fn said(error: SecretError) -> Refused {
    match error {
        SecretError::NoRandom => Refused::Locked,
        _ => Refused::Broken,
    }
}

impl Opening {
    // The text of a QR to show, for `name` to be linked to: its key, a secret that serves once, within 5 minutes, and
    // `address`, where this device listens. None when nothing can be linked, or the address is not one.
    pub fn invite(library: &Library, name: &str, address: &str) -> Option<String> {
        let address = address_of(address)?;
        let (key, secret) = library.invite(name)?;
        let (key, secret) = (key.to_string().to_uppercase(), secret.hex().to_uppercase());
        Some(format!("{QR_MARK}:{key}:{secret}:{address}"))
    }

    // To a device that is linked: the first messages to send. A key this device does not know is refused here, not
    // asked of the other.
    pub fn dial(library: &Arc<Library>, key: PublicKey) -> Result<(Self, Vec<Vec<u8>>), Refused> {
        if let Some(refused) = Said::of(library.standing(&key))?.refused() {
            return Err(refused);
        }
        let identity = library.identity().ok_or(Refused::Locked)?;
        Self::open(library, &identity, key, Mode::Linked, None)
    }

    // To the device of a QR just scanned, as `name`. Removed from each other, here or there, the two are linked again
    // by new keys: this device asks for the other's to be renewed if it forgot it, and offers a spare of its own in case
    // the other forgot this one's, to a device whose word it heeds.
    pub fn join(library: &Arc<Library>, scanned: &Scanned, name: &str) -> Result<(Self, Vec<Vec<u8>>), Refused> {
        let identity = library.pairing_identity().ok_or(Refused::Locked)?;
        if scanned.key == identity.public() {
            return Err(Refused::Broken);
        }
        let renew = library.standing(&scanned.key) == Standing::Forgotten;
        let spare = if library.heeds(&scanned.key) { Some(Identity::draw().map_err(said)?) } else { None };
        let asking = Asking { card: Card::new(library.device(), name), renew, spare };
        Self::open(library, &identity, scanned.key, Mode::Pairing(&scanned.secret), Some(asking))
    }

    fn open(
        library: &Arc<Library>,
        identity: &Identity,
        key: PublicKey,
        mode: Mode,
        asking: Option<Asking>,
    ) -> Result<(Self, Vec<Vec<u8>>), Refused> {
        let header = header(if asking.is_some() { PAIRING } else { LINKED });
        let mut handshake = Handshake::initiate(identity, &key, mode, &header).map_err(said)?;
        let one = handshake.write(b"").map_err(said)?;
        let to = Aim { key, own: identity.public() };
        let pairing = asking.is_some();
        let state = State::Two { handshake, to, asking };
        Ok((Self { library: library.clone(), state, pairing }, vec![header.to_vec(), one]))
    }

    // The side that answers: it has nothing to send until the first messages come.
    pub fn answer(library: &Arc<Library>) -> Self {
        Self { library: library.clone(), state: State::Header, pairing: false }
    }

    // Whether this is a pairing, as far as this device knows: an app tells the end of one apart from a synchronisation.
    pub fn pairing(&self) -> bool {
        self.pairing
    }

    pub fn receive(&mut self, message: &[u8]) -> Step {
        let state = mem::replace(&mut self.state, State::Over);
        match self.advance(state, message) {
            Ok(Moved::On(state, send)) => {
                self.state = *state;
                Step { send, end: None }
            }
            Ok(Moved::Over(send, end)) => Step { send, end: Some(end) },
            Err(refused) => Step { send: Vec::new(), end: Some(End::Refused(refused)) },
        }
    }

    fn advance(&mut self, state: State, message: &[u8]) -> Result<Moved, Refused> {
        match state {
            State::Header => self.header(message),
            State::One { mut handshake, secret, own } => {
                nothing(handshake.read(message).map_err(said)?)?;
                let two = handshake.write(b"").map_err(said)?;
                Ok(Moved::On(Box::new(State::Three { handshake, secret, own }), vec![two]))
            }
            State::Three { handshake, secret, own } => self.three(handshake, secret, own, message),
            State::Two { handshake, to, asking } => self.two(handshake, to, asking, message),
            State::Verdict { channel, to, asking } => self.verdict(channel, &to, asking, message),
            State::Over => Ok(Moved::On(Box::new(State::Over), Vec::new())),
        }
    }

    // The mark and the version are read before anything is encrypted, so that the older of two apps can tell the
    // newer is, and say so back. The length and the mode are this version's alone to check.
    fn header(&mut self, message: &[u8]) -> Result<Moved, Refused> {
        let version = version_of(message).ok_or(Refused::Broken)?;
        let mode = message.get(HEADER_BYTES - 1).copied().filter(|mode| [PAIRING, LINKED].contains(mode));
        // Both ways, so that whichever of the two is older learns it from the other's header, before any encryption.
        if version != Ordering::Equal {
            let refused = if version == Ordering::Greater { Refused::Newer } else { Refused::Older };
            return Ok(Moved::Over(vec![header(mode.unwrap_or(LINKED)).to_vec()], End::Refused(refused)));
        }
        let mode = mode.filter(|_| message.len() == HEADER_BYTES).ok_or(Refused::Broken)?;
        // Before what may refuse it: a QR used up or a lock is the end of this pairing, for the app to say.
        self.pairing = mode == PAIRING;
        // Not drawn for a stranger: a device that was never paired has no key to answer with, and answers nobody.
        let identity = self.library.identity().ok_or(Refused::Locked)?;
        let secret = match mode {
            PAIRING => Some(self.library.invitation().ok_or(Refused::Expired)?),
            _ => None,
        };
        let mode = secret.as_ref().map_or(Mode::Linked, Mode::Pairing);
        let handshake = Handshake::respond(&identity, mode, message).map_err(said)?;
        Ok(Moved::On(Box::new(State::One { handshake, secret, own: identity.public() }), Vec::new()))
    }

    // The key of the one who opens, and its secret if it was a pairing, are proven: now it is told what it is to
    // this device. For a pairing, the QR is used up in one move, so that of two devices that scanned the same one only
    // one is linked.
    fn three(
        &self,
        mut handshake: Handshake,
        secret: Option<Secret>,
        own: PublicKey,
        message: &[u8],
    ) -> Result<Moved, Refused> {
        let payload = handshake.read(message).map_err(said)?;
        let peer = handshake.peer().ok_or(Refused::Broken)?;
        let joining = match secret {
            Some(_) => {
                let joining =
                    serde_json::from_slice::<Joining>(&payload).ok().filter(|joining| joining.card.is_sound());
                Some(joining.ok_or(Refused::Broken)?)
            }
            None => {
                nothing(payload)?;
                None
            }
        };
        let mut channel = handshake.channel().map_err(said)?;
        let (verdict, peer) = match (secret, joining) {
            (Some(secret), Some(joining)) => self.pair(&secret, peer, own, &joining)?,
            _ => (Verdict::of(Said::of(self.library.standing(&peer))?), peer),
        };
        let refused = verdict.verdict.refused();
        let sealed = channel.seal(&serde_json::to_vec(&verdict).map_err(|_| Refused::Broken)?).map_err(said)?;
        Ok(Moved::Over(vec![sealed], refused.map_or(End::Opened { channel, peer }, End::Refused)))
    }

    // Taking the QR, then linking, never at once: the locks of the link are not held together. After a removal, the one
    // who scans is linked by its spare key if its own is forgotten here, and this device renews its own if the one who
    // scans forgot it. The verdict, and the key the other is linked by.
    fn pair(
        &self,
        secret: &Secret,
        peer: PublicKey,
        own: PublicKey,
        joining: &Joining,
    ) -> Result<(Verdict, PublicKey), Refused> {
        // Before the QR is used up: a link that cannot be read burns none, and a key forgotten here, with no spare,
        // changes nothing.
        let linked = match Said::of(self.library.standing(&peer))? {
            Said::Forgotten => match joining.spare {
                Some(spare) if spare != own && self.library.standing(&spare) != Standing::Forgotten => spare,
                _ => return Ok((Verdict::of(Said::Forgotten), peer)),
            },
            _ => peer,
        };
        let Some(name) = self.library.take_invitation(secret) else { return Ok((Verdict::of(Said::Expired), peer)) };
        // Only the one that took the QR renews anything: of two that scanned it, the other changes nothing.
        let key = if joining.renew {
            Some(self.library.renewed_identity(own).ok_or(Refused::Locked)?.public())
        } else {
            None
        };
        let verdict = match self.library.link_device(linked, &joining.card) {
            Some(Linking::Forgotten) => Verdict::of(Said::Forgotten),
            Some(_) => {
                let card = Some(Card::new(self.library.device(), &name));
                Verdict { verdict: Said::Linked, card, key, spare: linked != peer }
            }
            None => return Err(Refused::Locked),
        };
        Ok((verdict, linked))
    }

    fn two(&self, mut handshake: Handshake, to: Aim, asking: Option<Asking>, message: &[u8]) -> Result<Moved, Refused> {
        // An answerer that does not speak this version says so, in clear, in place of the second message. A real
        // second message starts with a key drawn at random: it starts with the mark once in 2^56, and is refused then.
        if let Some(version) = version_of(message) {
            return Err(match version {
                Ordering::Greater => Refused::Newer,
                Ordering::Less => Refused::Older,
                Ordering::Equal => Refused::Broken,
            });
        }
        nothing(handshake.read(message).map_err(said)?)?;
        let joining = asking.as_ref().map(Asking::joining);
        let payload = joining.map(|joining| serde_json::to_vec(&joining).map_err(|_| Refused::Broken)).transpose()?;
        let three = handshake.write(payload.as_deref().unwrap_or_default()).map_err(said)?;
        let channel = handshake.channel().map_err(said)?;
        Ok(Moved::On(Box::new(State::Verdict { channel, to, asking }), vec![three]))
    }

    fn verdict(
        &self,
        mut channel: Channel,
        to: &Aim,
        asking: Option<Asking>,
        message: &[u8],
    ) -> Result<Moved, Refused> {
        let frame = channel.open(message).map_err(said)?;
        let Verdict { verdict, card, key, spare } = serde_json::from_slice(&frame).map_err(|_| Refused::Broken)?;
        let renew = asking.as_ref().is_some_and(|asking| asking.renew);
        // What this device did not ask for, it does not take.
        if key.is_some() && !renew || spare && asking.as_ref().is_none_or(|asking| asking.spare.is_none()) {
            return Err(Refused::Broken);
        }
        match verdict {
            Said::Linked => {
                let Some(asking) = asking else {
                    return Ok(Moved::Over(Vec::new(), End::Opened { channel, peer: to.key }));
                };
                let card = card.filter(Card::is_sound).ok_or(Refused::Broken)?;
                // An answerer that knows no renewal linked this device, and kept the key it showed, forgotten here.
                if renew && key.is_none() {
                    return Err(Refused::Older);
                }
                if let Some(spare) = asking.spare.filter(|_| spare)
                    && !self.library.adopt(to.own, spare)
                {
                    return Err(Refused::Locked);
                }
                let peer = key.unwrap_or(to.key);
                match self.library.link_device(peer, &card) {
                    Some(Linking::Forgotten) => Err(Refused::Forgotten),
                    Some(_) => Ok(Moved::Over(Vec::new(), End::Opened { channel, peer })),
                    None => Err(Refused::Locked),
                }
            }
            // The key of this device is forgotten, if a device whose word it heeds says so: the next pairing draws a new
            // one, and the same QR serves.
            Said::Forgotten => {
                if self.library.heeds(&to.key) {
                    self.library.forget(to.own);
                }
                Err(Refused::Forgotten)
            }
            Said::Unknown => Err(Refused::Unknown),
            Said::Expired => Err(Refused::Expired),
            Said::Newer => Err(Refused::Newer),
        }
    }
}

// What the one who opens said must be nothing: the first two messages carry no payload, which nobody has proven yet.
fn nothing(payload: impl AsRef<[u8]>) -> Result<(), Refused> {
    payload.as_ref().is_empty().then_some(()).ok_or(Refused::Broken)
}

#[cfg(test)]
mod tests {
    use crate::library::Origin;
    use std::sync::Mutex;

    use tempfile::TempDir;
    use time::macros::utc_datetime;
    use time::{Duration, UtcDateTime};

    use super::*;
    use crate::library::link::{Document, Name};
    use crate::library::{Clock, Event, Listener};
    use crate::secret::testing::key as sealing;
    use crate::testing::each_damaged;

    const NOW: UtcDateTime = utc_datetime!(2026-12-03 10:00);
    const ADDRESS: &str = "192.168.1.20:4242";

    struct Mute;

    impl Listener for Mute {
        fn on_event(&self, _: &Event) {}
    }

    // A device of the user: its folder, its key of the app, its hour.
    struct Phone {
        folder: TempDir,
        library: Arc<Library>,
        hour: Arc<Mutex<UtcDateTime>>,
        seal: u8,
    }

    impl Phone {
        fn new(seal: u8) -> Self {
            Self::launched(tempfile::tempdir().unwrap(), Arc::new(Mutex::new(NOW)), seal)
        }

        fn launched(folder: TempDir, hour: Arc<Mutex<UtcDateTime>>, seal: u8) -> Self {
            let read = hour.clone();
            let clock: Clock = Box::new(move || *read.lock().unwrap());
            let library = Library::open_at(folder.path().into(), Some(sealing(seal)), Arc::new(Mute), clock).unwrap();
            Self { folder, library: Arc::new(library), hour, seal }
        }

        // The same device launched again, with what its folder holds. No connection of it can still be alive.
        fn relaunched(self) -> Self {
            let Self { folder, library, hour, seal } = self;
            drop(library);
            Self::launched(folder, hour, seal)
        }

        // The key of the device, drawn here if the test is the first to ask, as a pairing does.
        fn key(&self) -> PublicKey {
            self.library.identity().or_else(|| self.library.pairing_identity()).unwrap().public()
        }

        fn later(&self, by: Duration) {
            *self.hour.lock().unwrap() += by;
        }

        fn invitation(&self, name: &str) -> Scanned {
            Scanned::read(&Opening::invite(&self.library, name, ADDRESS).unwrap()).unwrap()
        }

        // Linked to `other`, by a pairing that went through.
        fn pair(&self, name: &str, other: &Phone, other_name: &str) {
            let ends = run(self, name, &other.invitation(other_name), other, |_, _| {});
            assert!(ends.opens.is_some_and(|end| end.opened()), "the pairing went through");
            assert!(ends.answers.is_some_and(|end| end.opened()));
        }
    }

    impl End {
        fn opened(&self) -> bool {
            matches!(self, End::Opened { .. })
        }

        fn refused(&self) -> Option<Refused> {
            match self {
                End::Refused(refused) => Some(*refused),
                End::Opened { .. } => None,
            }
        }
    }

    // What each end of a connection ended with, and every message that went between them, in order.
    struct Run {
        opens: Option<End>,
        answers: Option<End>,
        sent: Vec<Vec<u8>>,
    }

    // Every message goes through `alter` first, with its place in the order they were sent in: the header is 0, the
    // first message 1, the second 2, the third 3 and the first frame 4.
    fn carry(
        mut opens: Opening,
        first: Vec<Vec<u8>>,
        mut answers: Opening,
        mut alter: impl FnMut(usize, &mut Vec<u8>),
    ) -> Run {
        let mut run = Run { opens: None, answers: None, sent: Vec::new() };
        let (mut to_answer, mut to_open) = (first, Vec::new());
        for _ in 0..8 {
            for mut message in std::mem::take(&mut to_answer) {
                alter(run.sent.len(), &mut message);
                run.sent.push(message.clone());
                let step = answers.receive(&message);
                to_open.extend(step.send);
                run.answers = run.answers.or(step.end);
            }
            for mut message in std::mem::take(&mut to_open) {
                alter(run.sent.len(), &mut message);
                run.sent.push(message.clone());
                let step = opens.receive(&message);
                to_answer.extend(step.send);
                run.opens = run.opens.or(step.end);
            }
            if to_answer.is_empty() && to_open.is_empty() {
                break;
            }
        }
        run
    }

    // `phone` scans the QR of `other` as `name`.
    fn run(phone: &Phone, name: &str, scanned: &Scanned, other: &Phone, alter: impl FnMut(usize, &mut Vec<u8>)) -> Run {
        let (opens, first) = Opening::join(&phone.library, scanned, name).unwrap();
        carry(opens, first, Opening::answer(&other.library), alter)
    }

    // `phone` opens to `other`, which it knows.
    fn dial(phone: &Phone, other: &Phone, alter: impl FnMut(usize, &mut Vec<u8>)) -> Run {
        let (opens, first) = Opening::dial(&phone.library, other.key()).unwrap();
        carry(opens, first, Opening::answer(&other.library), alter)
    }

    fn refused(end: &Option<End>) -> Option<Refused> {
        end.as_ref().and_then(End::refused)
    }

    #[test]
    fn a_pairing_links_both_devices_and_opens_a_channel() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        let scanned = computer.invitation("Bureau");
        assert_eq!((scanned.key(), scanned.address()), (computer.key(), ADDRESS));
        assert_eq!(phone.library.standing(&computer.key()), Standing::Unknown);
        let ends = run(&phone, "Pixel 7", &scanned, &computer, |_, _| {});
        let (
            Some(End::Opened { channel: mut from_phone, peer: to_computer }),
            Some(End::Opened { channel: mut from_computer, peer: to_phone }),
        ) = (ends.opens, ends.answers)
        else {
            panic!("both sides open");
        };
        assert_eq!((to_computer, to_phone), (computer.key(), phone.key()));
        let sealed = from_phone.seal(b"made up for the tests").unwrap();
        assert_eq!(from_computer.open(&sealed).unwrap().as_slice(), b"made up for the tests");
        let back = from_computer.seal(b"and back").unwrap();
        assert_eq!(from_phone.open(&back).unwrap().as_slice(), b"and back");
        // Each knows the other, by its key, with the name and the device it gave.
        assert_eq!(phone.library.standing(&computer.key()), Standing::Linked);
        assert_eq!(computer.library.standing(&phone.key()), Standing::Linked);
        let on_computer = computer.library.card_of(&phone.key()).unwrap();
        assert_eq!((on_computer.name.as_str(), on_computer.device.as_str()), ("Pixel 7", phone.library.device()));
        let on_phone = phone.library.card_of(&computer.key()).unwrap();
        assert_eq!((on_phone.name.as_str(), on_phone.device.as_str()), ("Bureau", computer.library.device()));
    }

    #[test]
    fn linked_devices_open_a_channel_without_a_secret() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let ends = dial(&phone, &computer, |_, _| {});
        let (Some(End::Opened { channel: mut from_phone, .. }), Some(End::Opened { channel: mut from_computer, .. })) =
            (ends.opens, ends.answers)
        else {
            panic!("both sides open");
        };
        let sealed = from_computer.seal(b"made up for the tests").unwrap();
        assert_eq!(from_phone.open(&sealed).unwrap().as_slice(), b"made up for the tests");
        // The other way round, as a computer opens to a phone it knows.
        let ends = dial(&computer, &phone, |_, _| {});
        assert!(ends.opens.is_some_and(|end| end.opened()) && ends.answers.is_some_and(|end| end.opened()));
    }

    // A device that holds the key of another without having been linked by it.
    fn knows(phone: &Phone, other: &Phone) {
        let card = Card::new(other.library.device(), "Bureau");
        assert_eq!(phone.library.link_device(other.key(), &card), Some(Linking::Added));
        phone.key();
    }

    #[test]
    fn a_key_never_linked_is_refused_by_the_one_who_opens_and_by_the_one_who_answers() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        assert_eq!(Opening::dial(&phone.library, computer.key()).err(), Some(Refused::Unknown));
        knows(&phone, &computer);
        let unknown = dial(&phone, &computer, |_, _| {});
        assert_eq!(
            (refused(&unknown.opens), refused(&unknown.answers)),
            (Some(Refused::Unknown), Some(Refused::Unknown))
        );
        assert_eq!(computer.library.standing(&phone.key()), Standing::Unknown, "a refusal links nothing");
    }

    #[test]
    fn a_key_forgotten_is_refused_and_the_device_forgotten_is_told_so() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        assert!(computer.library.forget(phone.key()));
        let forgotten = dial(&phone, &computer, |_, _| {});
        assert_eq!(
            (refused(&forgotten.opens), refused(&forgotten.answers)),
            (Some(Refused::Forgotten), Some(Refused::Forgotten))
        );
        // The phone knows its own key is dead: it opens to no one with it, and the QR scanned again gets a new one.
        assert_eq!(phone.library.standing(&phone.key()), Standing::Forgotten);
        assert_eq!(computer.library.standing(&phone.key()), Standing::Forgotten);
        assert_eq!(computer.library.card_of(&phone.key()), None);
        let key = phone.key();
        phone.library.forget(computer.key());
        assert_eq!(Opening::dial(&phone.library, computer.key()).err(), Some(Refused::Forgotten));
        assert_eq!(key, phone.key(), "the key stays until a pairing renews it");
    }

    // `phone` and `computer` linked by the keys they hold now, each refusing every key of `old` for good, and still
    // after they sent each other "My devices".
    fn relinked(phone: &Phone, computer: &Phone, old: &[PublicKey]) {
        for _ in 0..2 {
            assert_eq!(phone.library.standing(&computer.key()), Standing::Linked);
            assert_eq!(computer.library.standing(&phone.key()), Standing::Linked);
            for key in old {
                let both = (phone.library.standing(key), computer.library.standing(key));
                assert_eq!(both, (Standing::Forgotten, Standing::Forgotten), "an old key is refused on both");
            }
            assert!(dial(phone, computer, |_, _| {}).opens.is_some_and(|end| end.opened()));
            assert!(dial(computer, phone, |_, _| {}).opens.is_some_and(|end| end.opened()));
            sync(phone, computer);
            sync(computer, phone);
        }
    }

    // What the phone asks of the pairing it opens with the QR of `computer`.
    fn asked(phone: &Phone, computer: &Phone) -> (bool, bool) {
        let (opens, _) = Opening::join(&phone.library, &computer.invitation("Bureau"), "Pixel 7").unwrap();
        let State::Two { asking: Some(asking), .. } = &opens.state else { panic!("a pairing is under way") };
        (asking.renew, asking.spare.is_some())
    }

    #[test]
    fn devices_removed_from_each_other_are_linked_again_by_one_scan_with_new_keys() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let old = [phone.key(), computer.key()];
        assert!(phone.library.forget_linked(old[1]) && computer.library.forget_linked(old[0]));
        assert_eq!(asked(&phone, &computer), (true, true));
        phone.pair("Pixel 7", &computer, "Bureau");
        let new = [phone.key(), computer.key()];
        assert!(new.iter().all(|key| !old.contains(key)), "both keys were forgotten, both are renewed");
        relinked(&phone, &computer, &old);
        // Each new key was written before the other linked it: a launch reads it back.
        let (phone, computer) = (phone.relaunched(), computer.relaunched());
        assert_eq!([phone.key(), computer.key()], new);
        relinked(&phone, &computer, &old);
    }

    // Only the key the other forgot is renewed: a key renewed for nothing would lose the links it has with the others.
    #[test]
    fn a_device_that_removed_the_other_links_it_again_by_one_scan_and_keeps_its_key() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let (kept, old) = (phone.key(), computer.key());
        assert!(phone.library.forget_linked(old));
        phone.pair("Pixel 7", &computer, "Bureau");
        assert_eq!(phone.key(), kept);
        assert_ne!(computer.key(), old, "the computer learns from the phone that its key is forgotten");
        relinked(&phone, &computer, &[old]);
    }

    #[test]
    fn a_device_removed_by_the_other_is_linked_again_by_one_scan_with_its_spare_key() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let (old, kept) = (phone.key(), computer.key());
        assert!(computer.library.forget_linked(old));
        assert_eq!(asked(&phone, &computer), (false, true));
        phone.pair("Pixel 7", &computer, "Bureau");
        assert_ne!(phone.key(), old);
        assert_eq!(computer.key(), kept);
        relinked(&phone, &computer, &[old]);
    }

    // The phone lost "My devices", and the computer forgot it since: the phone knows nobody, so it has no link to lose,
    // and it heeds the computer it does not know.
    #[test]
    fn a_device_that_lost_its_devices_and_was_removed_is_linked_again_by_one_scan() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let old = phone.key();
        assert!(computer.library.forget_linked(old));
        std::fs::write(phone.folder.path().join("devices"), b"damaged, and no seal at all").unwrap();
        let phone = phone.relaunched();
        assert_eq!(phone.library.standing(&computer.key()), Standing::Unknown);
        phone.pair("Pixel 7", &computer, "Bureau");
        assert_ne!(phone.key(), old);
        relinked(&phone, &computer, &[old]);
    }

    // A device linked to no other loses nothing by a new key: any QR may give it one, a stranger's too.
    #[test]
    fn a_device_linked_to_no_other_heeds_any_device_it_pairs_with() {
        let (phone, stranger) = (Phone::new(1), Phone::new(3));
        let old = phone.key();
        assert!(stranger.library.forget(old));
        phone.pair("Pixel 7", &stranger, "Inconnu");
        assert_ne!(phone.key(), old);
        relinked(&phone, &stranger, &[old]);
    }

    // C renews the key P forgot: T, which knew C by it, learns the new one from any device that holds it.
    #[test]
    fn a_device_that_knew_the_old_key_learns_the_new_one_with_my_devices() {
        let (p, c, t) = (Phone::new(1), Phone::new(2), Phone::new(3));
        p.pair("Pixel", &c, "Bureau");
        t.pair("Tablette", &c, "Bureau");
        let old = c.key();
        assert!(p.library.forget_linked(old));
        p.pair("Pixel", &c, "Bureau");
        // C no longer holds the key T aims at, and answers nothing.
        let (opens, first) = Opening::dial(&t.library, old).unwrap();
        let lost = carry(opens, first, Opening::answer(&c.library), |_, _| {});
        assert!(lost.opens.is_none() && refused(&lost.answers) == Some(Refused::Broken));
        sync(&p, &t);
        assert_eq!(t.library.standing(&old), Standing::Forgotten);
        assert!(dial(&t, &c, |_, _| {}).opens.is_some_and(|end| end.opened()));
    }

    // Only a device that is linked speaks for "My devices": a stranger's QR that says the key of this device is
    // forgotten is not believed, or it would be forgotten on every device after the next sync.
    #[test]
    fn a_stranger_cannot_make_a_device_forget_its_own_key() {
        let (phone, computer, stranger) = (Phone::new(1), Phone::new(2), Phone::new(3));
        phone.pair("Pixel 7", &computer, "Bureau");
        assert!(stranger.library.forget(phone.key()));
        assert_eq!(asked(&phone, &stranger), (false, false), "nothing is renewed for a stranger");
        let scanned = stranger.invitation("Inconnu");
        let ends = run(&phone, "Pixel 7", &scanned, &stranger, |_, _| {});
        assert_eq!(refused(&ends.opens), Some(Refused::Forgotten), "it is told, and it stops there");
        assert_eq!(phone.library.standing(&phone.key()), Standing::Unknown, "its own key is not forgotten");
        let document = phone.library.document(&Name::Devices).unwrap();
        assert!(computer.library.receive(document, &Origin::first_sync()).unwrap().conflicts.is_empty());
        assert_eq!(computer.library.standing(&phone.key()), Standing::Linked);
        assert_eq!(phone.library.standing(&computer.key()), Standing::Linked);
        assert_eq!(phone.library.standing(&stranger.key()), Standing::Unknown);
    }

    #[test]
    fn a_key_the_answerer_does_not_own_gets_nothing() {
        let (phone, computer, other) = (Phone::new(1), Phone::new(2), Phone::new(3));
        // The phone holds a key for the computer that is the other device's.
        knows(&phone, &other);
        computer.key();
        let (opens, first) = Opening::dial(&phone.library, other.key()).unwrap();
        let ends = carry(opens, first, Opening::answer(&computer.library), |_, _| {});
        assert_eq!(refused(&ends.answers), Some(Refused::Broken));
        assert!(ends.opens.is_none(), "the one who opens learns nothing, and the computer sent nothing");
        assert_eq!(ends.sent.len(), 2);
    }

    #[test]
    fn a_qr_serves_once() {
        let (phone, tablet, computer) = (Phone::new(1), Phone::new(2), Phone::new(3));
        let scanned = computer.invitation("Bureau");
        assert!(run(&phone, "Pixel 7", &scanned, &computer, |_, _| {}).opens.is_some_and(|end| end.opened()));
        // The second device to scan it finds no QR: the computer closes the connection and says nothing.
        let second = run(&tablet, "Tablette", &scanned, &computer, |_, _| {});
        assert_eq!(refused(&second.answers), Some(Refused::Expired));
        assert!(second.opens.is_none() && second.sent.len() == 2, "only the header and the first message were sent");
        assert_eq!(computer.library.standing(&tablet.key()), Standing::Unknown);
    }

    // Two connections each hold the QR when the third message of each arrives: one of them uses it up, and only that
    // one renews anything, after a removal too.
    #[test]
    fn two_devices_that_scanned_the_same_qr_are_not_both_linked() {
        for removed in [false, true] {
            let (phone, tablet, computer) = (Phone::new(1), Phone::new(2), Phone::new(3));
            if removed {
                for (phone, name) in [(&phone, "Pixel 7"), (&tablet, "Tablette")] {
                    phone.pair(name, &computer, "Bureau");
                    assert!(phone.library.forget_linked(computer.key()) && computer.library.forget_linked(phone.key()));
                }
            }
            let old = [phone.key(), tablet.key(), computer.key()];
            let scanned = computer.invitation("Bureau");
            let mut halves = Vec::new();
            for (phone, name) in [(&phone, "Pixel 7"), (&tablet, "Tablette")] {
                let (mut opens, first) = Opening::join(&phone.library, &scanned, name).unwrap();
                let mut answers = Opening::answer(&computer.library);
                let one: Vec<Vec<u8>> = first.iter().flat_map(|message| answers.receive(message).send).collect();
                let three = opens.receive(&one[0]).send;
                halves.push((opens, answers, three));
            }
            // What each end of each connection ended with, the answerer's first.
            let mut ends = Vec::new();
            for (opens, answers, three) in &mut halves {
                let verdict = answers.receive(&three[0]);
                ends.push((verdict.end, opens.receive(&verdict.send[0]).end));
            }
            let both_opened = |(answers, opens): &&(Option<End>, Option<End>)| {
                answers.as_ref().is_some_and(End::opened) && opens.as_ref().is_some_and(End::opened)
            };
            let both_expired = |(answers, opens): &&(Option<End>, Option<End>)| {
                (refused(answers), refused(opens)) == (Some(Refused::Expired), Some(Refused::Expired))
            };
            assert_eq!((ends.iter().filter(both_opened).count(), ends.iter().filter(both_expired).count()), (1, 1));
            let linked = [&phone, &tablet].map(|phone| computer.library.standing(&phone.key()) == Standing::Linked);
            assert_eq!(linked.iter().filter(|linked| **linked).count(), 1);
            let renewed = [phone.key() != old[0], tablet.key() != old[1], computer.key() != old[2]];
            assert_eq!(renewed, [removed && linked[0], removed && linked[1], removed], "removed: {removed}");
            let winner = if linked[0] { &phone } else { &tablet };
            assert_eq!(winner.library.standing(&computer.key()), Standing::Linked);
        }
    }

    #[test]
    fn a_qr_is_good_for_five_minutes_and_a_new_one_replaces_it() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        let scanned = computer.invitation("Bureau");
        computer.later(Duration::minutes(5));
        // Still good at the last millisecond of its five minutes, over the next.
        assert!(computer.library.invitation().is_some());
        computer.later(Duration::milliseconds(1));
        let late = run(&phone, "Pixel 7", &scanned, &computer, |_, _| {});
        assert_eq!(refused(&late.answers), Some(Refused::Expired));
        assert_eq!(phone.library.standing(&computer.key()), Standing::Unknown);
        // The one that came after replaced the one before, which the secret no longer fits.
        let old = computer.invitation("Bureau");
        let new = computer.invitation("Bureau");
        let replaced = run(&phone, "Pixel 7", &old, &computer, |_, _| {});
        assert_eq!(refused(&replaced.answers), Some(Refused::Broken));
        assert!(run(&phone, "Pixel 7", &new, &computer, |_, _| {}).opens.is_some_and(|end| end.opened()));
    }

    #[test]
    fn another_secret_links_nothing_and_does_not_use_the_qr_up() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        let scanned = computer.invitation("Bureau");
        let guess = Scanned { secret: Secret::draw().unwrap(), key: scanned.key, address: scanned.address.clone() };
        let failed = run(&phone, "Pixel 7", &guess, &computer, |_, _| {});
        assert_eq!(refused(&failed.answers), Some(Refused::Broken));
        assert!(failed.opens.is_none());
        assert_eq!(computer.library.standing(&phone.key()), Standing::Unknown);
        assert_eq!(phone.library.standing(&computer.key()), Standing::Unknown);
        assert!(computer.library.invitation().is_some(), "a guess does not burn the QR of the user");
        assert!(run(&phone, "Pixel 7", &scanned, &computer, |_, _| {}).opens.is_some_and(|end| end.opened()));
    }

    // The answerer linked the other and used the QR up, but the verdict never came: a new QR sets both right.
    #[test]
    fn a_pairing_whose_verdict_was_lost_is_done_again() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        let scanned = computer.invitation("Bureau");
        let (mut opens, first) = Opening::join(&phone.library, &scanned, "Pixel 7").unwrap();
        let mut answers = Opening::answer(&computer.library);
        let one: Vec<Vec<u8>> = first.iter().flat_map(|message| answers.receive(message).send).collect();
        let three = opens.receive(&one[0]).send;
        let _lost = answers.receive(&three[0]);
        assert_eq!(computer.library.standing(&phone.key()), Standing::Linked);
        assert_eq!(phone.library.standing(&computer.key()), Standing::Unknown);
        assert!(Opening::dial(&phone.library, computer.key()).is_err());
        // Renamed since, and linked again: the cards are the ones just told.
        phone.pair("Pixel de Léa", &computer, "Bureau de Léa");
        assert_eq!(phone.library.card_of(&computer.key()).unwrap().name, "Bureau de Léa");
        let on_computer = computer.library.card_of(&phone.key()).unwrap();
        assert_eq!((on_computer.name.as_str(), on_computer.device.as_str()), ("Pixel de Léa", phone.library.device()));
        // And a pairing between devices already linked, as the first one.
        phone.pair("Pixel 7", &computer, "Bureau");
        assert_eq!(computer.library.card_of(&phone.key()).unwrap().name, "Pixel 7");
        assert!(dial(&phone, &computer, |_, _| {}).opens.is_some_and(|end| end.opened()));
    }

    // `to` receives the "My devices" of `from`, as a sync sends it.
    fn sync(from: &Phone, to: &Phone) {
        let document = from.library.document(&Name::Devices).unwrap();
        let received = to.library.receive(document, &Origin::first_sync()).unwrap();
        assert!(received.conflicts.is_empty(), "a name told twice by two devices is no conflict");
    }

    // P is linked to C, then C to T, and C sends "My devices" to the others: T opens to P. P forgets T, and C is told.
    #[test]
    fn a_device_linked_on_one_is_known_to_all_and_forgetting_wins() {
        let (p, c, t) = (Phone::new(1), Phone::new(2), Phone::new(3));
        p.pair("Pixel", &c, "Bureau");
        t.pair("Tablette", &c, "Bureau");
        // T and P have never met: C tells each what it knows of the other.
        assert_eq!(p.library.standing(&t.key()), Standing::Unknown);
        sync(&c, &p);
        sync(&c, &t);
        assert_eq!(p.library.standing(&t.key()), Standing::Linked);
        assert_eq!(t.library.standing(&p.key()), Standing::Linked);
        assert!(dial(&t, &p, |_, _| {}).opens.is_some_and(|end| end.opened()));
        // P forgets T and tells C: C refuses T, whose copy of the document still lists everyone.
        assert!(p.library.forget(t.key()));
        sync(&p, &c);
        let refused_by_c = dial(&t, &c, |_, _| {});
        assert_eq!(refused(&refused_by_c.opens), Some(Refused::Forgotten));
        // A document from T, which holds P and itself linked, brings nothing back.
        sync(&t, &c);
        sync(&t, &p);
        assert_eq!(c.library.standing(&t.key()), Standing::Forgotten);
        assert_eq!(p.library.standing(&t.key()), Standing::Forgotten);
        // T renews its key by a new pairing, and is a new device to the others.
        let old = t.key();
        t.pair("Tablette", &c, "Bureau");
        assert_ne!(t.key(), old);
        assert_eq!(c.library.standing(&t.key()), Standing::Linked);
        let Some(Document::Devices(documents)) = c.library.document(&Name::Devices) else { panic!("no document") };
        assert!(documents.forgets(&old) && documents.trusts(&t.key()));
    }

    // A file of "My devices" that does not open is made again empty, and an empty one knows nobody: nobody opens a
    // channel to it, and no sync brings the others back. A pairing with one of them does, and its document the rest.
    #[test]
    fn a_devices_file_that_was_lost_is_repaired_by_a_pairing_with_one_of_the_others() {
        let (p, c, t) = (Phone::new(1), Phone::new(2), Phone::new(3));
        p.pair("Pixel", &c, "Bureau");
        t.pair("Tablette", &c, "Bureau");
        sync(&c, &p);
        assert_eq!(p.library.standing(&t.key()), Standing::Linked);
        let key = p.key();
        std::fs::write(p.folder.path().join("devices"), b"damaged, and no seal at all").unwrap();
        let p = p.relaunched();
        assert_eq!(p.key(), key, "its own key is another file");
        for other in [&c, &t] {
            assert_eq!(p.library.standing(&other.key()), Standing::Unknown);
            assert_eq!(Opening::dial(&p.library, other.key()).err(), Some(Refused::Unknown));
        }
        // C still takes P for linked, and P, which knows nobody, answers that it does not know C: no channel opens.
        let from_c = dial(&c, &p, |_, _| {});
        assert_eq!(refused(&from_c.opens), Some(Refused::Unknown));
        assert_eq!(refused(&from_c.answers), Some(Refused::Unknown));
        p.pair("Pixel", &c, "Bureau");
        assert_eq!(p.key(), key, "the same key is linked again");
        assert_eq!(p.library.standing(&t.key()), Standing::Unknown, "only C is known so far");
        sync(&c, &p);
        assert_eq!(p.library.standing(&t.key()), Standing::Linked, "the document of C brings the others back");
        assert!(dial(&c, &p, |_, _| {}).opens.is_some_and(|end| end.opened()));
    }

    // `bytes` as the answerer reads them first, then what it answers.
    fn greeted(computer: &Phone, bytes: &[u8]) -> Step {
        Opening::answer(&computer.library).receive(bytes)
    }

    #[test]
    fn the_version_is_read_before_anything_is_encrypted() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        // A newer app: the older answers with its own header and stops, in clear, and both know who updates. A mode or
        // a length it does not know is the newer's to have changed, not damage.
        for (newer, mode) in [
            (&b"NTTLINK3L"[..], LINKED),
            (b"NTTLINK3P", PAIRING),
            (b"NTTLINK9L", LINKED),
            (b"NTTLINK3S", LINKED),
            (b"NTTLINK3X", LINKED),
            (b"NTTLINK3", LINKED),
            (b"NTTLINK3Pxyz", PAIRING),
            (b"NTTLINK3Sxyz", LINKED),
        ] {
            let step = greeted(&computer, newer);
            assert_eq!(refused(&step.end), Some(Refused::Newer), "{newer:?}");
            assert_eq!(step.send, [header(mode).to_vec()], "{newer:?}");
        }
        // And an older one, which a newer app is told of by the header it gets back.
        for older in [&b"NTTLINK1L"[..], b"NTTLINK0L", b"NTTLINK0P", b"NTTLINK0", b"NTTLINK0Zlonger"] {
            let step = greeted(&computer, older);
            assert_eq!(refused(&step.end), Some(Refused::Older), "{older:?}");
            assert_eq!(step.send.len(), 1);
        }
        // The one who opens, newer, reads the header of an older answerer where the second message goes.
        knows(&phone, &computer);
        for older in [&b"NTTLINK0L"[..], b"NTTLINK0", b"NTTLINK0Pmore"] {
            let (mut opens, _) = Opening::dial(&phone.library, computer.key()).unwrap();
            assert_eq!(refused(&opens.receive(older).end), Some(Refused::Older), "{older:?}");
        }
        // And an older one that opens to a newer answerer, which answers with its own version, however long.
        for newer in [&b"NTTLINK3L"[..], b"NTTLINK3", b"NTTLINK3Pmuch longer than a header"] {
            let (mut opens, _) = Opening::dial(&phone.library, computer.key()).unwrap();
            assert_eq!(refused(&opens.receive(newer).end), Some(Refused::Newer), "{newer:?}");
        }
        // The same version in that place is nobody's answer.
        let (mut opens, _) = Opening::dial(&phone.library, computer.key()).unwrap();
        assert_eq!(refused(&opens.receive(b"NTTLINK2L").end), Some(Refused::Broken));
    }

    // A connection of `phone` to `computer` brought to where the third message is next to be read: the one who opens,
    // the one who answers, and that message.
    fn at_the_third(phone: &Phone, computer: &Phone, pairing: bool) -> (Opening, Opening, Vec<u8>) {
        let (mut opens, first) = if pairing {
            Opening::join(&phone.library, &computer.invitation("Bureau"), "Pixel 7").unwrap()
        } else {
            Opening::dial(&phone.library, computer.key()).unwrap()
        };
        let mut answers = Opening::answer(&computer.library);
        let _ = answers.receive(&first[0]);
        let two = answers.receive(&first[1]).send;
        let three = opens.receive(&two[0]).send;
        (opens, answers, three.into_iter().next().unwrap())
    }

    // What the one who opens makes of `verdict`, sealed on the channel the answerer of a real connection opened.
    fn told(phone: &Phone, computer: &Phone, verdict: &[u8]) -> Step {
        told_in(phone, computer, false, verdict)
    }

    fn told_in(phone: &Phone, computer: &Phone, pairing: bool, verdict: &[u8]) -> Step {
        let (mut opens, mut answers, three) = at_the_third(phone, computer, pairing);
        let State::Three { mut handshake, .. } = mem::replace(&mut answers.state, State::Over) else {
            panic!("the third message is next");
        };
        handshake.read(&three).unwrap();
        let mut channel = handshake.channel().unwrap();
        opens.receive(&channel.seal(verdict).unwrap())
    }

    #[test]
    fn a_verdict_the_app_does_not_know_is_a_newer_apps() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        assert!(told(&phone, &computer, br#"{"verdict":"linked"}"#).end.is_some_and(|end| end.opened()));
        for newer in [&br#"{"verdict":"busy"}"#[..], br#"{"verdict":"busy","retry":5}"#, br#"{"verdict":"linked2"}"#] {
            assert_eq!(refused(&told(&phone, &computer, newer).end), Some(Refused::Newer), "{newer:?}");
        }
        // What is not a verdict at all is damage.
        for broken in [&br#"{"verdict":7}"#[..], br#"{"verdict":null}"#, br#"{}"#, b"junk", b""] {
            assert_eq!(refused(&told(&phone, &computer, broken).end), Some(Refused::Broken), "{broken:?}");
        }
    }

    // A new key, or a spare taken, that this device did not ask for is forged: it would link a key nobody showed.
    #[test]
    fn a_renewal_that_was_not_asked_for_is_refused() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let key = Identity::draw().unwrap().public();
        let card = r#""card":{"device":"device-2","name":"Bureau"}"#;
        for unasked in [
            format!(r#"{{"verdict":"linked","key":"{key}"}}"#),
            r#"{"verdict":"linked","spare":true}"#.to_owned(),
            format!(r#"{{"verdict":"forgotten","key":"{key}"}}"#),
        ] {
            assert_eq!(refused(&told(&phone, &computer, unasked.as_bytes()).end), Some(Refused::Broken), "{unasked}");
        }
        // Asked to renew the key of its QR, an answerer that links the phone without a new key knows no renewal.
        assert!(phone.library.forget_linked(computer.key()));
        let older = format!(r#"{{"verdict":"linked",{card}}}"#);
        assert_eq!(refused(&told_in(&phone, &computer, true, older.as_bytes()).end), Some(Refused::Older));
        assert_eq!(phone.library.standing(&computer.key()), Standing::Forgotten, "nothing is linked");
    }

    #[test]
    fn a_header_that_is_not_one_is_refused_without_a_word() {
        let computer = Phone::new(2);
        for bad in [
            &b""[..],
            b"N",
            b"NTTLINK",
            b"NTTLINK2",
            b"NTTLINK2LL",
            b"NTTLINK2X",
            b"nttlink1l",
            b"NTTLINKxL",
            b"NTTLINKx",
            b"\0\0\0\0\0\0\0\0\0",
        ] {
            let step = greeted(&computer, bad);
            assert_eq!(refused(&step.end), Some(Refused::Broken), "{bad:?}");
            assert!(step.send.is_empty());
        }
    }

    #[test]
    fn the_header_changed_on_the_way_fails_the_handshake() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        // The mode is part of what both sides hash: a pairing made to look like a linking, and the other way round.
        let to_linked = dial(&phone, &computer, |at, message| {
            if at == 0 {
                message[HEADER_BYTES - 1] = PAIRING;
            }
        });
        assert_eq!(refused(&to_linked.answers), Some(Refused::Expired), "no QR is shown");
        let scanned = computer.invitation("Bureau");
        let to_pairing = run(&phone, "Pixel 7", &scanned, &computer, |at, message| {
            if at == 0 {
                message[HEADER_BYTES - 1] = LINKED;
            }
        });
        assert_eq!(refused(&to_pairing.answers), Some(Refused::Broken));
    }

    // The bytes a key is written from.
    fn raw(key: PublicKey) -> Vec<u8> {
        let text = key.to_string();
        (0..text.len() / 2).map(|at| u8::from_str_radix(&text[2 * at..2 * at + 2], 16).unwrap()).collect()
    }

    // Nothing of who a device is, nor what it is called, goes in the clear: only the header and the ephemeral keys.
    #[test]
    fn nothing_that_names_a_device_goes_in_the_clear() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        // A first pairing, then one after a removal on both sides, whose third message and verdict carry the new keys.
        for removal in [false, true] {
            if removal {
                assert!(phone.library.forget_linked(computer.key()) && computer.library.forget_linked(phone.key()));
            }
            let scanned = computer.invitation("Bureau secret");
            let ends = run(&phone, "Pixel secret", &scanned, &computer, |_, _| {});
            assert_eq!(ends.sent.len(), 5);
            assert!(ends.opens.is_some_and(|end| end.opened()));
            let seen = ends.sent.concat();
            let has = |needle: &[u8]| seen.windows(needle.len()).any(|window| window == needle);
            for key in [phone.key(), computer.key()] {
                assert!(!has(&raw(key)) && !has(key.to_string().as_bytes()), "no static key in the clear");
            }
            for text in ["Pixel secret", "Bureau secret", phone.library.device(), computer.library.device()] {
                assert!(!has(text.as_bytes()), "{text}");
            }
            assert!(seen.starts_with(b"NTTLINK2P"));
        }
    }

    #[test]
    fn one_changed_bit_of_any_message_ends_the_connection_and_links_nothing() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        let opened = |end: &Option<End>| end.as_ref().is_some_and(End::opened);
        // Every byte of every message of a pairing, one bit each, a fresh QR each time.
        let tablet = Phone::new(3);
        let lengths: Vec<usize> = {
            let scanned = computer.invitation("Bureau");
            run(&tablet, "Autre", &scanned, &computer, |_, _| {}).sent.iter().map(Vec::len).collect()
        };
        for (message, length) in lengths.iter().enumerate() {
            for at in 0..*length {
                let stranger = Phone::new(4);
                let scanned = computer.invitation("Bureau");
                let ends = run(&stranger, "Autre", &scanned, &computer, |index, bytes| {
                    if index == message {
                        bytes[at] ^= 1 << (at % 8);
                    }
                });
                assert!(!opened(&ends.opens), "message {message}, byte {at}");
                // The verdict is the last word: by then the answerer has linked the one who opens, which a new QR
                // repairs.
                if message < 4 {
                    assert!(!opened(&ends.answers), "message {message}, byte {at}");
                    let standing = computer.library.standing(&stranger.key());
                    assert_eq!(standing, Standing::Unknown, "message {message}, byte {at}");
                }
            }
        }
        // And of a linking.
        let lengths: Vec<usize> = dial(&phone, &computer, |_, _| {}).sent.iter().map(Vec::len).collect();
        for (message, length) in lengths.iter().enumerate() {
            for at in 0..*length {
                let ends = dial(&phone, &computer, |index, bytes| {
                    if index == message {
                        bytes[at] ^= 1 << (at % 8);
                    }
                });
                assert!(!opened(&ends.opens), "message {message}, byte {at}");
                assert!(message == 4 || !opened(&ends.answers), "message {message}, byte {at}");
            }
        }
    }

    #[test]
    fn a_connection_over_says_nothing_more() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        let mut over = Opening::answer(&computer.library);
        assert!(over.receive(b"junk").end.is_some());
        for message in [&b""[..], b"NTTLINK2L", b"junk"] {
            let step = over.receive(message);
            assert!(step.send.is_empty() && step.end.is_none());
        }
        phone.pair("Pixel 7", &computer, "Bureau");
        let (mut opens, first) = Opening::dial(&phone.library, computer.key()).unwrap();
        let mut answers = Opening::answer(&computer.library);
        assert!(answers.receive(&first[0]).send.is_empty());
        let two = answers.receive(&first[1]).send;
        let three = opens.receive(&two[0]).send;
        let verdict = answers.receive(&three[0]);
        assert!(verdict.end.is_some_and(|end| end.opened()));
        assert!(opens.receive(&verdict.send[0]).end.is_some_and(|end| end.opened()));
        let again = opens.receive(&verdict.send[0]);
        assert!(again.send.is_empty() && again.end.is_none());
    }

    // The connection of `phone` and `computer` brought to where message `step` is next, and the one that reads it.
    fn stage(phone: &Phone, computer: &Phone, pairing: bool, step: usize) -> Opening {
        let (mut opens, first) = if pairing {
            Opening::join(&phone.library, &computer.invitation("Bureau"), "Pixel 7").unwrap()
        } else {
            Opening::dial(&phone.library, computer.key()).unwrap()
        };
        let mut answers = Opening::answer(&computer.library);
        if step == 0 {
            return answers;
        }
        let _ = answers.receive(&first[0]);
        if step == 1 {
            return answers;
        }
        let two = answers.receive(&first[1]).send;
        if step == 2 {
            return opens;
        }
        let three = opens.receive(&two[0]).send;
        if step == 3 {
            return answers;
        }
        let _ = answers.receive(&three[0]);
        opens
    }

    #[test]
    fn bytes_cut_or_damaged_are_refused_never_a_panic() {
        let (phone, computer) = (Phone::new(1), Phone::new(2));
        phone.pair("Pixel 7", &computer, "Bureau");
        for pairing in [false, true] {
            let good = if pairing {
                run(&phone, "Pixel 7", &computer.invitation("Bureau"), &computer, |_, _| {}).sent
            } else {
                dial(&phone, &computer, |_, _| {}).sent
            };
            let slices: Vec<&[u8]> = good.iter().map(Vec::as_slice).collect();
            // At every step, the damage of every message: bytes of the right length and of the right shape, from
            // another run.
            each_damaged(&slices, 150, |bytes| {
                for step in [0, 1, 2, 3, 4] {
                    let step = stage(&phone, &computer, pairing, step).receive(bytes);
                    assert!(!step.end.is_some_and(|end| end.opened()), "bytes of another run open nothing");
                }
            });
            // Cut at every length, where a key or a tag ends on it.
            for (index, message) in good.iter().enumerate() {
                let step = [0, 1, 2, 3, 4][index];
                for cut in 0..message.len() {
                    let step = stage(&phone, &computer, pairing, step).receive(&message[..cut]);
                    assert!(!step.end.is_some_and(|end| end.opened()));
                }
            }
        }
    }

    #[test]
    fn the_text_of_a_qr_is_read_or_refused_without_a_panic() {
        let (computer, key) = (Phone::new(2), "ab".repeat(32));
        let text = Opening::invite(&computer.library, "Bureau", ADDRESS).unwrap();
        assert!(text.starts_with("NOTITIA1:"));
        // In capitals but for the address, which is the app's.
        let rest = text.strip_prefix("NOTITIA1:").unwrap();
        assert_eq!(rest.matches(':').count(), 3, "the key, the secret, and the port of the address");
        assert!(rest[..97].chars().all(|c| c == ':' || c.is_ascii_digit() || c.is_ascii_uppercase()));
        let scanned = Scanned::read(&text).unwrap();
        assert_eq!((scanned.key(), scanned.address()), (computer.key(), ADDRESS));
        assert!(Scanned::read(&text.to_lowercase().replace("notitia1", "NOTITIA1")).is_some(), "either case");
        let secret = "cd".repeat(16);
        let bad = [
            String::new(),
            "NOTITIA1".into(),
            "NOTITIA1:".into(),
            format!("NOTITIA2:{key}:{secret}:{ADDRESS}"),
            format!("notitia1:{key}:{secret}:{ADDRESS}"),
            format!("NOTITIA1:{key}:{secret}"),
            format!("NOTITIA1:{key}:{secret}:"),
            format!("NOTITIA1:{key}:{secret}: x"),
            format!("NOTITIA1:{}:{secret}:{ADDRESS}", &key[2..]),
            format!("NOTITIA1:{key}:{}:{ADDRESS}", &secret[2..]),
            format!("NOTITIA1:{key}:{secret}:{}", "a".repeat(300)),
            format!("NOTITIA1:{key}:{secret}:{}", "é".repeat(2_000)),
            format!("NOTITIA1:{key}:{secret}:a\nb"),
        ];
        for text in &bad {
            assert!(Scanned::read(text).is_none(), "{text:?}");
        }
        assert!(Scanned::read(&format!("NOTITIA1:{key}:{secret}:a:b:c")).is_some(), "an address holds colons");
        assert!(Opening::invite(&computer.library, "Bureau", "").is_none());
        assert!(Opening::invite(&computer.library, "Bureau", "a b").is_none());
        each_damaged(&[text.as_bytes()], 3_000, |bytes| {
            if let Some(scanned) = std::str::from_utf8(bytes).ok().and_then(Scanned::read) {
                assert!(!scanned.address().is_empty());
            }
        });
    }

    #[test]
    fn nothing_is_linked_without_the_key_of_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let clock: Clock = Box::new(|| NOW);
        let library = Arc::new(Library::open_at(folder.path().into(), None, Arc::new(Mute), clock).unwrap());
        assert!(Opening::invite(&library, "Bureau", ADDRESS).is_none());
        assert!(library.identity().is_none());
        let other = Phone::new(2);
        let scanned = other.invitation("Bureau");
        assert_eq!(Opening::join(&library, &scanned, "Pixel").err(), Some(Refused::Locked));
        assert_eq!(Opening::dial(&library, other.key()).err(), Some(Refused::Locked));
        let mut answers = Opening::answer(&library);
        assert_eq!(refused(&answers.receive(b"NTTLINK2L").end), Some(Refused::Locked));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2, "only the device and the lock are there");
    }

    // The file of "My devices" becomes a newer app's while the connection is under way, which it never does by
    // itself: the third message must not be answered as if nobody were known.
    #[test]
    fn a_link_that_is_locked_at_the_third_message_is_told_so_without_a_verdict() {
        for pairing in [false, true] {
            let (phone, computer) = (Phone::new(1), Phone::new(2));
            phone.pair("Pixel 7", &computer, "Bureau");
            let (mut opens, mut answers, three) = at_the_third(&phone, &computer, pairing);
            computer.library.lock_devices();
            let step = answers.receive(&three);
            assert_eq!(refused(&step.end), Some(Refused::Locked), "pairing: {pairing}");
            assert!(step.send.is_empty(), "no verdict, which would be a false one");
            assert!(opens.receive(&[0; 40]).end.is_some_and(|end| !end.opened()));
            if pairing {
                assert!(computer.library.invitation().is_some(), "the QR of the user is not burned by a file");
            }
        }
    }

    #[test]
    fn a_connection_can_live_on_its_own_thread() {
        fn on_a_thread<T: Send + 'static>() {}
        fn shared<T: Sync>() {}
        on_a_thread::<Opening>();
        on_a_thread::<Step>();
        shared::<Library>();
    }
}
