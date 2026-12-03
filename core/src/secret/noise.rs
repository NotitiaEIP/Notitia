use std::fmt;

use hkdf::Hkdf;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::Sha256;
use snow::params::{DHChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{Builder, HandshakeState, TransportState};
use zeroize::Zeroizing;

use super::{KEY_BYTES, SecretError, random};

// Two devices prove who they are and open a channel here (docs/adr/0020-lien-entre-appareils.md), and this is the only
// file that knows `snow`: Noise over X25519, ChaCha20-Poly1305 and SHA-256, all standard.
//
// Both patterns send three messages, and the one who opens already knows the key of the one who answers: from the QR
// the first time, from "My devices" after. A key the answerer does not own fails at message 1, and the key of the one
// who opens only leaves in message 3, sealed for the answerer alone.
const LINKED: &str = "Noise_XK_25519_ChaChaPoly_SHA256";
// The secret of the QR is mixed in at the end of message 3: whoever has not seen the QR never gets through it.
const PAIRING: &str = "Noise_XKpsk3_25519_ChaChaPoly_SHA256";
// The place of the psk token in XKpsk3.
const PSK_PLACE: u8 = 3;
const PSK_PURPOSE: &[u8] = b"notitia pairing 1";

pub(crate) const PUBLIC_BYTES: usize = 32;
pub(crate) const SECRET_BYTES: usize = 16;
const TAG_BYTES: usize = 16;
// What a Noise message holds at most, tag included.
pub(crate) const FRAME_BYTES: usize = 65_535;
// What a frame of the channel holds of clear bytes: the tag takes the rest.
pub(crate) const CLEAR_BYTES: usize = FRAME_BYTES - TAG_BYTES;
// Two keys and two tags, then the tag of the payload: more than any message of the two patterns adds.
const HANDSHAKE_BYTES: usize = 2 * PUBLIC_BYTES + 3 * TAG_BYTES;

fn failed(error: snow::Error) -> SecretError {
    match error {
        snow::Error::Rng => SecretError::NoRandom,
        // What the other side sent, what it was sent in, or its turn: a handshake cannot tell which, and says nothing.
        _ => SecretError::Forged,
    }
}

fn hex(bytes: &[u8]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    for byte in bytes {
        text.extend(
            [char::from_digit(u32::from(byte >> 4), 16), char::from_digit(u32::from(byte & 15), 16)]
                .into_iter()
                .flatten(),
        );
    }
    text
}

// Read where it lies: the text of a private key is never copied.
fn unhex<const N: usize>(text: &str) -> Option<Zeroizing<[u8; N]>> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return None;
    }
    let mut bytes = Zeroizing::new([0; N]);
    let (pairs, _) = digits.as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        let digit = |digit: u8| char::from(digit).to_digit(16).and_then(|digit| u8::try_from(digit).ok());
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}

/// The public key of a device: what a QR carries, what "My devices" lists, and what a channel is proven to talk to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct PublicKey([u8; PUBLIC_BYTES]);

impl PublicKey {
    // Lower case, 64 digits: what the files hold. A QR upper-cases it to stay in its dense mode.
    pub fn parse(text: &str) -> Option<Self> {
        unhex::<PUBLIC_BYTES>(text).map(|bytes| Self(*bytes))
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl Serialize for PublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

// Only the text it is written as: a file that spells a key another way is not read, so that what is read is written
// back as it was.
impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).filter(|key| key.to_string() == text).ok_or_else(|| D::Error::custom("not a public key"))
    }
}

/// The key pair of this device, whose private half is wiped from memory when it is dropped.
///
/// No `Debug` and no `Clone`: no log can print one, and no copy outlives it.
pub(crate) struct Identity {
    private: Zeroizing<[u8; KEY_BYTES]>,
    public: PublicKey,
}

impl Identity {
    pub fn draw() -> Result<Self, SecretError> {
        Self::from_private(Zeroizing::new(random()?))
    }

    // As the file of the key holds it.
    pub fn parse(private: &str) -> Option<Self> {
        Self::from_private(unhex(private)?).ok()
    }

    fn from_private(private: Zeroizing<[u8; KEY_BYTES]>) -> Result<Self, SecretError> {
        // The public key is the one `snow` computes, which the tests hold to the RFC 7748.
        let mut dh = DefaultResolver.resolve_dh(&DHChoice::Curve25519).ok_or(SecretError::Forged)?;
        dh.set(private.as_slice());
        let public = <[u8; PUBLIC_BYTES]>::try_from(dh.pubkey()).map_err(|_| SecretError::Forged)?;
        Ok(Self { private, public: PublicKey(public) })
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }

    pub fn private_hex(&self) -> Zeroizing<String> {
        hex(self.private.as_slice())
    }
}

/// What a QR carries to prove it was scanned: 128 bits, drawn for one pairing.
///
/// No `Debug` either.
#[derive(Clone)]
pub(crate) struct Secret(Zeroizing<[u8; SECRET_BYTES]>);

impl Secret {
    pub fn draw() -> Result<Self, SecretError> {
        random().map(|bytes| Self(Zeroizing::new(bytes)))
    }

    pub fn parse(text: &str) -> Option<Self> {
        unhex(text).map(Self)
    }

    pub fn hex(&self) -> Zeroizing<String> {
        hex(self.0.as_slice())
    }

    // The key of the pairing handshake: one purpose, so this secret opens nothing else.
    fn psk(&self) -> Result<Zeroizing<[u8; KEY_BYTES]>, SecretError> {
        let mut psk = Zeroizing::new([0; KEY_BYTES]);
        Hkdf::<Sha256>::new(None, self.0.as_slice())
            .expand(PSK_PURPOSE, psk.as_mut_slice())
            .map_err(|_| SecretError::KeySize)?;
        Ok(psk)
    }
}

// Not early out: how soon two secrets differ is not told by how long the answer takes.
impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        self.0.iter().zip(other.0.iter()).fold(0, |different, (one, other)| different | (one ^ other)) == 0
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Mode<'a> {
    // Two devices that never met: the secret of the QR the one who opens has scanned.
    Pairing(&'a Secret),
    // Two devices that know each other's key.
    Linked,
}

/// Three messages, the first from the one who opens, then a channel.
pub(crate) struct Handshake {
    state: HandshakeState,
}

impl Handshake {
    // `prologue` is hashed in by both sides: they only get through with the same bytes in it, so what was said before
    // the first message (the header of the connection) cannot be changed on the way.
    pub fn initiate(
        identity: &Identity,
        responder: &PublicKey,
        mode: Mode,
        prologue: &[u8],
    ) -> Result<Self, SecretError> {
        Self::build(identity, Some(responder), mode, prologue, true)
    }

    pub fn respond(identity: &Identity, mode: Mode, prologue: &[u8]) -> Result<Self, SecretError> {
        Self::build(identity, None, mode, prologue, false)
    }

    fn build(
        identity: &Identity,
        remote: Option<&PublicKey>,
        mode: Mode,
        prologue: &[u8],
        opens: bool,
    ) -> Result<Self, SecretError> {
        let psk = match mode {
            Mode::Pairing(secret) => Some(secret.psk()?),
            Mode::Linked => None,
        };
        let params: NoiseParams = if psk.is_some() { PAIRING } else { LINKED }.parse().map_err(failed)?;
        let mut builder = Builder::new(params).local_private_key(identity.private.as_slice()).map_err(failed)?;
        builder = builder.prologue(prologue).map_err(failed)?;
        if let Some(remote) = remote {
            builder = builder.remote_public_key(&remote.0).map_err(failed)?;
        }
        if let Some(psk) = &psk {
            builder = builder.psk(PSK_PLACE, psk).map_err(failed)?;
        }
        let state = if opens { builder.build_initiator() } else { builder.build_responder() };
        Ok(Self { state: state.map_err(failed)? })
    }

    pub fn write(&mut self, payload: &[u8]) -> Result<Vec<u8>, SecretError> {
        let mut message = vec![0; (payload.len() + HANDSHAKE_BYTES).min(FRAME_BYTES)];
        let written = self.state.write_message(payload, &mut message).map_err(failed)?;
        message.truncate(written);
        Ok(message)
    }

    // The payload of a message nobody has proven yet is not trusted: the caller reads it knowing that.
    pub fn read(&mut self, message: &[u8]) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        if message.len() > FRAME_BYTES {
            return Err(SecretError::Forged);
        }
        let mut payload = Zeroizing::new(vec![0; message.len()]);
        let read = self.state.read_message(message, &mut payload).map_err(failed)?;
        payload.truncate(read);
        Ok(payload)
    }

    // Who is on the other end: the key given to the one who opens, and the one read in message 3 by the one who answers.
    pub fn peer(&self) -> Option<PublicKey> {
        self.state.get_remote_static().and_then(|key| <[u8; PUBLIC_BYTES]>::try_from(key).ok()).map(PublicKey)
    }

    #[cfg(test)]
    pub fn is_finished(&self) -> bool {
        self.state.is_handshake_finished()
    }

    pub fn channel(self) -> Result<Channel, SecretError> {
        let peer = self.peer().ok_or(SecretError::Forged)?;
        let state = self.state.into_transport_mode().map_err(failed)?;
        Ok(Channel { state, closed: false, peer })
    }
}

/// Frames of a stream that keeps its order: each is sealed under a count, so a frame replayed, moved or changed is
/// refused, and the channel is closed from then on: what follows a frame that was tampered with is not trusted.
pub(crate) struct Channel {
    state: TransportState,
    closed: bool,
    #[cfg_attr(not(test), expect(dead_code, reason = "the link tells who a channel talks to from T-124 on"))]
    peer: PublicKey,
}

impl Channel {
    #[cfg_attr(not(test), expect(dead_code, reason = "the link tells who a channel talks to from T-124 on"))]
    pub fn peer(&self) -> PublicKey {
        self.peer
    }

    // A frame holds `CLEAR_BYTES` at most: the layer that frames the stream cuts what is longer.
    pub fn seal(&mut self, clear: &[u8]) -> Result<Vec<u8>, SecretError> {
        if self.closed || clear.len() > CLEAR_BYTES {
            return Err(SecretError::Forged);
        }
        let mut sealed = vec![0; clear.len() + TAG_BYTES];
        let written = self.state.write_message(clear, &mut sealed).map_err(failed)?;
        sealed.truncate(written);
        Ok(sealed)
    }

    pub fn open(&mut self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        if self.closed {
            return Err(SecretError::Forged);
        }
        if sealed.len() > FRAME_BYTES {
            self.closed = true;
            return Err(SecretError::Forged);
        }
        let mut clear = Zeroizing::new(vec![0; sealed.len()]);
        let read = self.state.read_message(sealed, &mut clear).inspect_err(|_| self.closed = true).map_err(failed)?;
        clear.truncate(read);
        Ok(clear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::each_damaged;

    // The private key of Alice in the RFC 7748, section 6.1, and the public key it gives.
    const ALICE_PRIVATE: &str = "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a";
    const ALICE_PUBLIC: &str = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";
    const HEADER: &[u8] = b"NTTLINK1L";

    fn identity(byte: u8) -> Identity {
        Identity::from_private(Zeroizing::new([byte; KEY_BYTES])).unwrap()
    }

    fn secret(byte: u8) -> Secret {
        Secret(Zeroizing::new([byte; SECRET_BYTES]))
    }

    // The three messages, each read by the other side, and the channels they leave.
    fn open(
        opens: &Identity,
        answers: &Identity,
        mode: Mode,
        answers_with: Mode,
    ) -> Result<(Channel, Channel), SecretError> {
        let mut first = Handshake::initiate(opens, &answers.public(), mode, HEADER)?;
        let mut second = Handshake::respond(answers, answers_with, HEADER)?;
        let one = first.write(b"")?;
        second.read(&one)?;
        let two = second.write(b"")?;
        first.read(&two)?;
        let three = first.write(b"opening")?;
        assert_eq!(second.read(&three)?.as_slice(), b"opening");
        Ok((first.channel()?, second.channel()?))
    }

    #[test]
    fn the_public_key_is_the_one_of_the_standard() {
        let alice = Identity::parse(ALICE_PRIVATE).unwrap();
        assert_eq!(alice.public().to_string(), ALICE_PUBLIC);
        assert_eq!(PublicKey::parse(ALICE_PUBLIC), Some(alice.public()));
        assert_eq!(alice.private_hex().as_str(), ALICE_PRIVATE);
    }

    #[test]
    fn a_key_is_read_from_exactly_its_digits() {
        let alice = Identity::parse(ALICE_PRIVATE).unwrap();
        assert_eq!(Identity::parse(&ALICE_PRIVATE.to_uppercase()).map(|key| key.public()), Some(alice.public()));
        let nots = [
            String::new(),
            "7".into(),
            ALICE_PRIVATE[1..].into(),
            format!("{ALICE_PRIVATE}0"),
            ALICE_PRIVATE.replace('7', "g"),
            "é".repeat(32),
            format!(" {}", &ALICE_PRIVATE[1..]),
        ];
        for not in &nots {
            assert!(Identity::parse(not).is_none(), "{not:?}");
            assert!(PublicKey::parse(not).is_none(), "{not:?}");
        }
        assert!(Secret::parse(&"ab".repeat(SECRET_BYTES)).is_some());
        assert!(Secret::parse(&"ab".repeat(SECRET_BYTES + 1)).is_none());
    }

    #[test]
    fn two_drawn_keys_and_secrets_are_not_the_same() {
        assert_ne!(Identity::draw().unwrap().public(), Identity::draw().unwrap().public());
        assert!(Secret::draw().unwrap() != Secret::draw().unwrap());
        let drawn = Secret::draw().unwrap();
        assert!(Secret::parse(&drawn.hex()).unwrap() == drawn);
    }

    // The two patterns the design rests on exist in snow with the crates of the core, and nothing else is asked of it.
    #[test]
    fn both_patterns_are_read_and_open_a_channel_in_both_directions() {
        let (opens, answers, shared) = (identity(1), identity(2), secret(3));
        for (mode, answers_with) in [(Mode::Linked, Mode::Linked), (Mode::Pairing(&shared), Mode::Pairing(&shared))] {
            let (mut first, mut second) = open(&opens, &answers, mode, answers_with).unwrap();
            assert_eq!((first.peer(), second.peer()), (answers.public(), opens.public()));
            let sealed = first.seal(b"made up for the tests").unwrap();
            assert_eq!(second.open(&sealed).unwrap().as_slice(), b"made up for the tests");
            let back = second.seal(b"").unwrap();
            assert_eq!(back.len(), TAG_BYTES);
            assert!(first.open(&back).unwrap().is_empty());
        }
    }

    #[test]
    fn the_pairing_needs_the_same_secret_and_the_linking_none() {
        let (opens, answers) = (identity(1), identity(2));
        assert!(open(&opens, &answers, Mode::Pairing(&secret(3)), Mode::Pairing(&secret(4))).is_err());
        // One pattern with the secret, the other without: the first message already differs.
        assert!(open(&opens, &answers, Mode::Pairing(&secret(3)), Mode::Linked).is_err());
        assert!(open(&opens, &answers, Mode::Linked, Mode::Pairing(&secret(3))).is_err());
    }

    #[test]
    fn a_key_the_answerer_does_not_own_fails_at_the_first_message() {
        let (opens, answers, other) = (identity(1), identity(2), identity(3));
        let mut first = Handshake::initiate(&opens, &other.public(), Mode::Linked, HEADER).unwrap();
        let mut second = Handshake::respond(&answers, Mode::Linked, HEADER).unwrap();
        let one = first.write(b"").unwrap();
        assert_eq!(second.read(&one).err(), Some(SecretError::Forged));
    }

    #[test]
    fn one_who_does_not_own_the_private_key_does_not_answer() {
        let (opens, answers, faker) = (identity(1), identity(2), identity(3));
        let mut first = Handshake::initiate(&opens, &answers.public(), Mode::Linked, HEADER).unwrap();
        let mut second = Handshake::respond(&faker, Mode::Linked, HEADER).unwrap();
        let one = first.write(b"").unwrap();
        assert!(second.read(&one).is_err());
        // Even with a message 2 of its own: the one who opens cannot read it.
        let mut made = Handshake::initiate(&faker, &answers.public(), Mode::Linked, HEADER).unwrap();
        assert!(first.read(&made.write(b"").unwrap()).is_err());
    }

    #[test]
    fn what_was_said_before_the_first_message_is_part_of_the_handshake() {
        let (opens, answers) = (identity(1), identity(2));
        let mut first = Handshake::initiate(&opens, &answers.public(), Mode::Linked, b"NTTLINK1L").unwrap();
        let mut second = Handshake::respond(&answers, Mode::Linked, b"NTTLINK1P").unwrap();
        assert!(second.read(&first.write(b"").unwrap()).is_err());
    }

    #[test]
    fn nothing_is_in_the_clear_but_the_keys_of_the_first_two_messages() {
        let (opens, answers) = (identity(1), identity(2));
        let mut first = Handshake::initiate(&opens, &answers.public(), Mode::Linked, HEADER).unwrap();
        let mut second = Handshake::respond(&answers, Mode::Linked, HEADER).unwrap();
        let one = first.write(b"").unwrap();
        second.read(&one).unwrap();
        let two = second.write(b"").unwrap();
        first.read(&two).unwrap();
        let three = first.write(b"payload").unwrap();
        let seen = [one, two, three].concat();
        for key in [opens.public(), answers.public()] {
            assert!(!seen.windows(PUBLIC_BYTES).any(|window| window == key.0), "no static key goes in the clear");
        }
        assert!(!seen.windows(7).any(|window| window == b"payload"));
    }

    fn channels() -> (Channel, Channel) {
        open(&identity(1), &identity(2), Mode::Linked, Mode::Linked).unwrap()
    }

    // What a frame refused is: the channel is closed from then on, and what follows it, in order or not, is refused.
    #[test]
    fn a_frame_replayed_moved_or_changed_closes_the_channel() {
        let (mut first, mut second) = channels();
        let (one, two) = (first.seal(b"one").unwrap(), first.seal(b"two").unwrap());
        assert_eq!(second.open(&two).err(), Some(SecretError::Forged), "moved");
        assert_eq!(second.open(&one).err(), Some(SecretError::Forged), "closed");
        assert_eq!(second.seal(b"back").err(), Some(SecretError::Forged), "closed both ways");

        let (mut first, mut second) = channels();
        let (one, two) = (first.seal(b"one").unwrap(), first.seal(b"two").unwrap());
        assert_eq!(second.open(&one).unwrap().as_slice(), b"one");
        assert_eq!(second.open(&one).err(), Some(SecretError::Forged), "replayed");
        assert_eq!(second.open(&two).err(), Some(SecretError::Forged), "closed");

        let (mut first, _) = channels();
        let good = first.seal(b"two").unwrap();
        for at in 0..good.len() {
            let (mut first, mut second) = channels();
            let mut changed = first.seal(b"two").unwrap();
            changed[at] ^= 1;
            assert_eq!(second.open(&changed).err(), Some(SecretError::Forged), "byte {at}");
            assert_eq!(second.open(&good).err(), Some(SecretError::Forged), "closed after byte {at}");
        }

        // A frame is not read back by its own sender, nor in the other direction.
        let (mut first, _) = channels();
        let echo = first.seal(b"echo").unwrap();
        assert_eq!(first.open(&echo).err(), Some(SecretError::Forged));
    }

    #[test]
    fn a_frame_holds_what_the_standard_allows_and_not_a_byte_more() {
        let (mut first, mut second) = open(&identity(1), &identity(2), Mode::Linked, Mode::Linked).unwrap();
        let full = first.seal(&vec![7; CLEAR_BYTES]).unwrap();
        assert_eq!(full.len(), FRAME_BYTES);
        assert_eq!(second.open(&full).unwrap().len(), CLEAR_BYTES);
        assert_eq!(first.seal(&vec![7; CLEAR_BYTES + 1]).err(), Some(SecretError::Forged));
        let next = first.seal(b"next").unwrap();
        assert_eq!(second.open(&vec![7; FRAME_BYTES + 1]).err(), Some(SecretError::Forged));
        assert_eq!(
            second.open(&next).err(),
            Some(SecretError::Forged),
            "a refusal closes the channel, whatever it was"
        );
        let mut handshake = Handshake::respond(&identity(2), Mode::Linked, HEADER).unwrap();
        assert_eq!(handshake.read(&vec![7; FRAME_BYTES + 1]).err(), Some(SecretError::Forged));
        let mut opening = Handshake::initiate(&identity(1), &identity(2).public(), Mode::Linked, HEADER).unwrap();
        assert_eq!(opening.write(&vec![7; FRAME_BYTES]).err(), Some(SecretError::Forged));
    }

    #[test]
    fn a_handshake_does_not_run_out_of_turn() {
        let (opens, answers) = (identity(1), identity(2));
        let mut first = Handshake::initiate(&opens, &answers.public(), Mode::Linked, HEADER).unwrap();
        assert!(!first.is_finished());
        assert!(first.read(&[0; 48]).is_err(), "the one who opens writes first");
        first.write(b"").unwrap();
        assert!(first.write(b"").is_err(), "and does not write twice");
        assert!(first.channel().is_err(), "a channel needs the three messages");
    }

    #[test]
    fn bytes_cut_or_damaged_are_refused_never_a_panic() {
        let (opens, answers) = (identity(1), identity(2));
        for mode in [Mode::Linked, Mode::Pairing(&secret(3))] {
            let mut first = Handshake::initiate(&opens, &answers.public(), mode, HEADER).unwrap();
            let mut second = Handshake::respond(&answers, mode, HEADER).unwrap();
            let one = first.write(b"").unwrap();
            second.read(&one).unwrap();
            let two = second.write(b"").unwrap();
            first.read(&two).unwrap();
            let three = first.write(b"opening").unwrap();
            let again = |step: usize| {
                let mut first = Handshake::initiate(&opens, &answers.public(), mode, HEADER).unwrap();
                let mut second = Handshake::respond(&answers, mode, HEADER).unwrap();
                if step > 0 {
                    let one = first.write(b"").unwrap();
                    second.read(&one).unwrap();
                }
                if step > 1 {
                    let two = second.write(b"").unwrap();
                    first.read(&two).unwrap();
                }
                (first, second)
            };
            // Every cut of each message, with the lengths a key and a tag end on.
            for cut in 0..=three.len() {
                let (_, mut second) = again(2);
                let _ = second.read(&three[..cut]);
                let (mut first, _) = again(1);
                let _ = first.read(&two[..cut.min(two.len())]);
                let (_, mut second) = again(0);
                let _ = second.read(&one[..cut.min(one.len())]);
            }
            each_damaged(&[&one, &two, &three], 1_500, |bytes| {
                for step in 0..3 {
                    let (mut first, mut second) = again(step);
                    // Whoever's turn it is, a stranger's bytes are only refused.
                    if let Ok(payload) = second.read(bytes) {
                        assert!(bytes == one || bytes == three, "only a message in its place opens, got {payload:?}");
                    }
                    let _ = first.read(bytes);
                }
            });
        }
    }

    // A frame of the channel with a pattern of bytes of every length a tag or a count could fail on.
    #[test]
    fn frames_cut_or_damaged_are_refused_never_a_panic() {
        let (mut first, _) = open(&identity(1), &identity(2), Mode::Linked, Mode::Linked).unwrap();
        let good = first.seal(b"made up for the tests").unwrap();
        for cut in 0..good.len() {
            let (_, mut second) = open(&identity(1), &identity(2), Mode::Linked, Mode::Linked).unwrap();
            assert_eq!(second.open(&good[..cut]).err(), Some(SecretError::Forged));
        }
        let (_, mut second) = open(&identity(1), &identity(2), Mode::Linked, Mode::Linked).unwrap();
        each_damaged(&[&good], 1_000, |bytes| {
            let _ = second.open(bytes);
        });
    }

    // No Debug, as a compile error: ambiguous when the type prints.
    trait NotDebug<A> {
        fn check() {}
    }
    impl<T: ?Sized> NotDebug<()> for T {}
    impl<T: ?Sized + fmt::Debug> NotDebug<u8> for T {}

    #[test]
    fn what_holds_a_key_cannot_be_printed() {
        let _ = <Identity as NotDebug<_>>::check;
        let _ = <Secret as NotDebug<_>>::check;
        let _ = <Handshake as NotDebug<_>>::check;
        let _ = <Channel as NotDebug<_>>::check;
    }
}
