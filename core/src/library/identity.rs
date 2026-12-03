use serde::Deserialize;
use zeroize::Zeroizing;

use super::store::Decoded;
use crate::secret::noise::Identity;

// The file of the key pair of this device, which only its private half fills: `{"version":1,"x25519":"<64 hex>"}`. A
// field a newer app adds is ignored, and never lost, as this file is only ever replaced whole.
const VERSION: u32 = 1;

// Borrowed from the bytes: the text of a private key is never copied out of the buffer that is wiped.
#[derive(Deserialize)]
struct Held<'a> {
    x25519: &'a str,
}

pub(super) fn decode(bytes: &[u8]) -> Decoded<Identity> {
    Decoded::of(bytes, VERSION, |bytes| {
        serde_json::from_slice::<Held>(bytes).ok().and_then(|held| Identity::parse(held.x25519))
    })
}

pub(super) fn encode(identity: &Identity) -> Zeroizing<Vec<u8>> {
    let private = identity.private_hex();
    Zeroizing::new([br#"{"version":1,"x25519":""#.as_slice(), private.as_bytes(), br#""}"#].concat())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::each_damaged;

    // The private key of Alice in the RFC 7748, as the first app to keep a key wrote it.
    const V1: &[u8] = include_bytes!("../../tests/fixtures/link-v1.json");
    const ALICE_PUBLIC: &str = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";

    fn read(value: serde_json::Value) -> Decoded<Identity> {
        decode(value.to_string().as_bytes())
    }

    #[test]
    fn the_witness_of_the_first_version_is_read_and_written_back_to_the_byte() {
        let Decoded::Read(identity) = decode(V1) else { panic!("the witness is read") };
        assert_eq!(identity.public().to_string(), ALICE_PUBLIC);
        assert_eq!(encode(&identity).as_slice(), V1);
    }

    #[test]
    fn a_newer_version_is_told_from_a_damaged_file() {
        let key = "ab".repeat(32);
        assert!(matches!(read(json!({"version": 2, "x25519": key})), Decoded::Foreign));
        assert!(matches!(read(json!({"version": 9})), Decoded::Foreign), "a newer file may not hold the key at all");
        for damaged in [
            json!({"version": 1}),
            json!({"version": 1, "x25519": "ab"}),
            json!({"version": 1, "x25519": 7}),
            json!({"version": 1, "x25519": format!("{key}0")}),
            json!({"version": 0, "x25519": key}),
            json!({"x25519": key}),
            json!({"version": "1", "x25519": key}),
            json!([1]),
        ] {
            assert!(matches!(read(damaged.clone()), Decoded::Damaged), "{damaged}");
        }
        for bytes in [&b""[..], b"{\"version\":1,", b"\xff\xfe"] {
            assert!(matches!(decode(bytes), Decoded::Damaged));
        }
        // A field a newer app added to version 1 is ignored.
        assert!(matches!(read(json!({"version": 1, "x25519": key, "label": "phone"})), Decoded::Read(_)));
    }

    #[test]
    fn what_is_written_is_read_back() {
        let identity = Identity::draw().unwrap();
        let Decoded::Read(read) = decode(&encode(&identity)) else { panic!("read back") };
        assert_eq!(read.public(), identity.public());
    }

    #[test]
    fn damaged_bytes_are_refused_or_read_without_a_panic() {
        each_damaged(&[V1], 5_000, |bytes| {
            if let Decoded::Read(identity) = decode(bytes) {
                assert!(decode(&encode(&identity)).is_read());
            }
        });
    }

    impl<T> Decoded<T> {
        fn is_read(&self) -> bool {
            matches!(self, Decoded::Read(_))
        }
    }
}
