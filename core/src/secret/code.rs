use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

use super::{KEY_BYTES, Key, SALT_BYTES, SecretError, random};

// A meeting sent as a file is sealed under a key drawn from a code, which the user gives the receiver another way
// (docs/adr/0020-lien-entre-appareils.md, rule 40). The file may sit in a chat's backup for years: Argon2id makes each
// guess cost memory and time, and the length of the code does the rest. This is the only file that knows argon2.

// Crockford's base 32: no I, L, O nor U, which a voice or a hand takes for another. 32 divides 256, so a random byte
// masked to five bits draws each character as often as the others.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
// Fifty bits.
const LENGTH: usize = 10;
// Argon2id, version 1.3: the variant RFC 9106 asks for first, against both kinds of guessing.
const ALGORITHM: Algorithm = Algorithm::Argon2id;
const VERSION: Version = Version::V0x13;
const GROUP: usize = 5;

// What drawing a key from a code costs: kibibytes of memory, passes over it, and lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    // The second option RFC 9106 recommends (section 4), for a device short of memory: a phone.
    pub const DRAWN: Self = Self { memory_kib: 64 * 1024, passes: 3, lanes: 4 };
    // The most a reader spends, checked before it spends anything: a file forged to ask 4 GiB of a phone is refused.
    const MOST: Self = Self { memory_kib: 128 * 1024, passes: 10, lanes: 4 };

    pub fn affordable(self) -> bool {
        (1..=Self::MOST.passes).contains(&self.passes)
            && (1..=Self::MOST.lanes).contains(&self.lanes)
            && self.memory_kib <= Self::MOST.memory_kib
            && Params::new(self.memory_kib, self.passes, self.lanes, Some(KEY_BYTES)).is_ok()
    }
}

// A code as the core reads it: ten characters of the alphabet, wiped from memory when it is dropped. No `Debug`: no
// log prints one.
pub(crate) struct Code(Zeroizing<String>);

impl Code {
    pub fn draw() -> Result<Self, SecretError> {
        let drawn = Zeroizing::new(random::<LENGTH>()?);
        Ok(Self(Zeroizing::new(drawn.iter().map(|byte| char::from(ALPHABET[usize::from(byte & 31)])).collect())))
    }

    // As the user typed it: in any case, with spaces and dashes anywhere, an O for a zero and an I or an L for a one.
    // None for anything else, or a length that is not the code's.
    pub fn read(typed: &str) -> Option<Self> {
        let mut code = Zeroizing::new(String::with_capacity(LENGTH));
        for typed in typed.chars().filter(|typed| !typed.is_whitespace() && *typed != '-') {
            let read = match typed.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            if !read.is_ascii() || !ALPHABET.contains(&(read as u8)) || code.len() == LENGTH {
                return None;
            }
            code.push(read);
        }
        (code.len() == LENGTH).then(|| Self(code))
    }

    // As the app shows it: two groups of five, which a voice reads in two breaths.
    pub fn shown(&self) -> String {
        let (first, second) = self.0.split_at(GROUP);
        format!("{first}-{second}")
    }

    // Slow on purpose: a few tenths of a second, and the memory of the cost. An allocation the system refuses is a
    // failure, not the end of the app.
    pub fn key(&self, salt: &[u8; SALT_BYTES], cost: Cost) -> Result<Key, SecretError> {
        if !cost.affordable() {
            return Err(SecretError::Forged);
        }
        let params =
            Params::new(cost.memory_kib, cost.passes, cost.lanes, Some(KEY_BYTES)).map_err(|_| SecretError::Forged)?;
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        Argon2::new(ALGORITHM, VERSION, params)
            .hash_password_into(self.0.as_bytes(), salt, key.as_mut_slice())
            .map_err(|_| SecretError::Forged)?;
        Key::new(key.as_slice())
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::Cost;

    // The least Argon2 accepts: the tests write and read files by the hundred.
    pub const CHEAP: Cost = Cost { memory_kib: 8, passes: 1, lanes: 1 };
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::testing::CHEAP;
    use super::*;
    use crate::secret::testing::hex;

    const SALT: [u8; SALT_BYTES] = [7; SALT_BYTES];

    fn read(typed: &str) -> String {
        Code::read(typed).unwrap().shown()
    }

    #[test]
    fn a_code_drawn_is_ten_characters_of_the_alphabet_in_two_groups() {
        let shown = Code::draw().unwrap().shown();
        assert_eq!(shown.len(), LENGTH + 1);
        assert_eq!(&shown[GROUP..=GROUP], "-");
        assert!(shown.bytes().filter(|byte| *byte != b'-').all(|byte| ALPHABET.contains(&byte)));
        assert_eq!(read(&shown), shown);
    }

    // Every character comes, and none much more than another: 3 200 characters, 100 expected of each.
    #[test]
    fn codes_drawn_use_the_whole_alphabet_evenly() {
        let mut counts = [0usize; 32];
        let mut codes = BTreeSet::new();
        for _ in 0..320 {
            let code = Code::draw().unwrap();
            for byte in code.0.bytes() {
                counts[ALPHABET.iter().position(|letter| *letter == byte).unwrap()] += 1;
            }
            codes.insert(code.shown());
        }
        assert_eq!(codes.len(), 320);
        assert!(counts.iter().all(|count| (40..=170).contains(count)), "{counts:?}");
    }

    #[test]
    fn a_code_is_read_as_a_hand_types_it_or_a_voice_says_it() {
        for typed in ["K7Q2M-XR9PD", "k7q2m-xr9pd", "K7Q2MXR9PD", " k7q2m xr9pd ", "K-7-Q-2-M-X-R-9-P-D"] {
            assert_eq!(read(typed), "K7Q2M-XR9PD", "{typed}");
        }
        assert_eq!(read("O0IL1-ABCDE"), "00111-ABCDE");
    }

    #[test]
    fn what_is_not_a_code_is_refused() {
        for typed in ["", "K7Q2M-XR9P", "K7Q2M-XR9PDA", "K7Q2M-XR9PU", "K7Q2M_XR9PD", "K7Q2M-XR9PÉ", "K7Q2M\u{0}XR9PD"]
        {
            assert!(Code::read(typed).is_none(), "{typed:?}");
        }
    }

    #[test]
    fn the_same_code_salt_and_cost_give_the_same_key_and_nothing_else_does() {
        let sealed = |typed: &str, salt: &[u8; SALT_BYTES], cost: Cost| {
            let key = Code::read(typed).unwrap().key(salt, cost).unwrap();
            key.derive("notitia test 1", salt).unwrap().seal(b"", b"x").unwrap()
        };
        let one = sealed("K7Q2M-XR9PD", &SALT, CHEAP);
        let key = |typed: &str| Code::read(typed).unwrap().key(&SALT, CHEAP).unwrap();
        let open = |key: Key| key.derive("notitia test 1", &SALT).unwrap().open(b"", &one);
        assert_eq!(open(key("k7q2mxr9pd")).unwrap(), b"x");
        assert_eq!(open(key("K7Q2M-XR9PE")), Err(SecretError::Forged));
        let other_salt = Code::read("K7Q2M-XR9PD").unwrap().key(&[8; SALT_BYTES], CHEAP).unwrap();
        assert_eq!(open(other_salt), Err(SecretError::Forged));
        let other_cost = Code::read("K7Q2M-XR9PD").unwrap().key(&SALT, Cost { passes: 2, ..CHEAP }).unwrap();
        assert_eq!(open(other_cost), Err(SecretError::Forged));
    }

    // The example of RFC 9106 (section 5.3) for Argon2id, through the variant and version the code is drawn with: a file
    // written today opens with any library that follows the RFC.
    #[test]
    fn the_key_is_drawn_by_the_argon2id_of_the_rfc() {
        let params = argon2::ParamsBuilder::new()
            .m_cost(32)
            .t_cost(3)
            .p_cost(4)
            .data(argon2::AssociatedData::new(&[4; 12]).unwrap())
            .output_len(32)
            .build()
            .unwrap();
        let mut tag = [0; 32];
        Argon2::new_with_secret(&[3; 8], ALGORITHM, VERSION, params)
            .unwrap()
            .hash_password_into(&[1; 32], &[2; 16], &mut tag)
            .unwrap();
        assert_eq!(hex(&tag), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
    }

    #[test]
    fn a_cost_past_what_a_phone_affords_is_refused_before_anything_is_spent() {
        assert!(Cost::DRAWN.affordable());
        assert!(CHEAP.affordable());
        let code = Code::read("K7Q2M-XR9PD").unwrap();
        for cost in [
            Cost { memory_kib: 4 * 1024 * 1024, ..Cost::DRAWN },
            Cost { memory_kib: u32::MAX, ..Cost::DRAWN },
            Cost { passes: 11, ..Cost::DRAWN },
            Cost { passes: 0, ..Cost::DRAWN },
            Cost { lanes: 5, ..Cost::DRAWN },
            Cost { lanes: 0, ..Cost::DRAWN },
            Cost { memory_kib: 7, ..CHEAP },
        ] {
            assert!(!cost.affordable(), "{cost:?}");
            assert_eq!(code.key(&SALT, cost).err(), Some(SecretError::Forged), "{cost:?}");
        }
    }
}
