use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use notitia::Key;
use zeroize::Zeroizing;

// The key of the app, as the phones keep theirs (docs/adr/0007-cle-de-l-app.md): 32 bytes drawn once per
// installation, held by the system, never written beside the meetings it seals.
const SERVICE: &str = "com.notitia.desktop";
const ACCOUNT: &str = "meetings-key";
const BYTES: usize = 32;

#[derive(Debug, PartialEq)]
pub enum VaultError {
    // The vault does not answer: locked, absent on this Linux, refused. A later launch may find it back.
    Unavailable,
}

// What holds the key, under an account name. The system's, and a stand-in for the tests.
pub trait Vault {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, VaultError>;
    fn write(&self, account: &str, secret: &[u8]) -> Result<(), VaultError>;
}

pub struct SystemVault;

impl SystemVault {
    fn entry(account: &str) -> Result<Entry, VaultError> {
        let (store, modifiers) = system_store()?;
        Entry::new_in_store_with_modifiers(&store, SERVICE, account, &modifiers).map_err(|_| VaultError::Unavailable)
    }
}

// Local: the credential stays on this computer. The store's default, Enterprise, follows a domain profile to every
// computer it roams to (product rule 3).
#[cfg(target_os = "windows")]
fn system_store() -> Result<(Arc<CredentialStore>, HashMap<&'static str, &'static str>), VaultError> {
    let store: Arc<CredentialStore> =
        windows_native_keyring_store::Store::new().map_err(|_| VaultError::Unavailable)?;
    Ok((store, HashMap::from([("persistence", "Local")])))
}

#[cfg(target_os = "linux")]
fn system_store() -> Result<(Arc<CredentialStore>, HashMap<&'static str, &'static str>), VaultError> {
    let store: Arc<CredentialStore> =
        zbus_secret_service_keyring_store::Store::new().map_err(|_| VaultError::Unavailable)?;
    Ok((store, HashMap::new()))
}

// The app ships for Windows and Linux only: elsewhere it opens, and records nothing.
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn system_store() -> Result<(Arc<CredentialStore>, HashMap<&'static str, &'static str>), VaultError> {
    Err(VaultError::Unavailable)
}

impl Vault for SystemVault {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, VaultError> {
        match Self::entry(account)?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(_) => Err(VaultError::Unavailable),
        }
    }

    fn write(&self, account: &str, secret: &[u8]) -> Result<(), VaultError> {
        Self::entry(account)?.set_secret(secret).map_err(|_| VaultError::Unavailable)
    }
}

// Why there is no key. Nothing here holds a byte of one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoKey {
    // The vault of the system does not answer: nothing is recorded, and the next launch asks again.
    Vault,
}

impl NoKey {
    pub fn code(self) -> &'static str {
        match self {
            NoKey::Vault => "vault",
        }
    }
}

impl fmt::Display for NoKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

// The key of the app, wiped from memory when it is dropped. It is given to the core, and opens the file in which this
// computer kept the organisation before the core held it (import.rs). No `Debug`: no log can print it.
pub struct Material(Zeroizing<[u8; BYTES]>);

impl Material {
    fn new(bytes: &[u8]) -> Option<Self> {
        <[u8; BYTES]>::try_from(bytes).ok().map(|key| Self(Zeroizing::new(key)))
    }

    pub fn key(&self) -> Option<Key> {
        Key::new(self.0.as_slice()).ok()
    }

    pub fn bytes(&self) -> &[u8; BYTES] {
        &self.0
    }
}

// A vault that does not answer never costs the key: nothing is recorded, and the next launch reads it again
// (ADR 0007, point 5). A secret of another size will never be a key: it is set aside, and a new key is drawn (point 6).
pub fn load_or_create(vault: &dyn Vault, now_ms: u64) -> Result<Material, NoKey> {
    match vault.read(ACCOUNT).map_err(|_| NoKey::Vault)? {
        Some(secret) => {
            let secret = Zeroizing::new(secret);
            if let Some(material) = Material::new(&secret) {
                return Ok(material);
            }
            keep(vault, &format!("{ACCOUNT}.lost-{now_ms}"), &secret)?;
            draw(vault)
        }
        None => draw(vault),
    }
}

fn draw(vault: &dyn Vault) -> Result<Material, NoKey> {
    let mut drawn = Zeroizing::new([0_u8; BYTES]);
    getrandom::fill(drawn.as_mut_slice()).map_err(|_| NoKey::Vault)?;
    keep(vault, ACCOUNT, drawn.as_slice())?;
    Material::new(drawn.as_slice()).ok_or(NoKey::Vault)
}

// Written, then read back before anything relies on it: a key the vault lost would seal what nobody could reopen.
fn keep(vault: &dyn Vault, account: &str, secret: &[u8]) -> Result<(), NoKey> {
    vault.write(account, secret).map_err(|_| NoKey::Vault)?;
    let kept = vault.read(account).map_err(|_| NoKey::Vault)?.map(Zeroizing::new);
    if kept.as_ref().map(|kept| kept.as_slice()) == Some(secret) { Ok(()) } else { Err(NoKey::Vault) }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Default)]
    struct Memory {
        accounts: RefCell<BTreeMap<String, Vec<u8>>>,
        refuses: bool,
        forgets: Option<&'static str>,
    }

    impl Memory {
        fn holding(secret: &[u8]) -> Self {
            let memory = Memory::default();
            memory.accounts.borrow_mut().insert(ACCOUNT.to_owned(), secret.to_vec());
            memory
        }

        fn key(&self) -> Option<Vec<u8>> {
            self.accounts.borrow().get(ACCOUNT).cloned()
        }
    }

    impl Vault for Memory {
        fn read(&self, account: &str) -> Result<Option<Vec<u8>>, VaultError> {
            if self.refuses { Err(VaultError::Unavailable) } else { Ok(self.accounts.borrow().get(account).cloned()) }
        }

        fn write(&self, account: &str, secret: &[u8]) -> Result<(), VaultError> {
            if self.refuses {
                return Err(VaultError::Unavailable);
            }
            if self.forgets.is_none_or(|forgotten| !account.starts_with(forgotten)) {
                self.accounts.borrow_mut().insert(account.to_owned(), secret.to_vec());
            }
            Ok(())
        }
    }

    #[test]
    fn the_first_launch_draws_a_key_and_the_next_ones_read_it() {
        let vault = Memory::default();
        assert!(load_or_create(&vault, 1).is_ok());
        let drawn = vault.key();
        assert_eq!(drawn.as_ref().map(Vec::len), Some(32));
        assert!(load_or_create(&vault, 2).is_ok());
        assert_eq!(vault.key(), drawn);
        assert_eq!(vault.accounts.borrow().len(), 1);
    }

    #[test]
    fn two_installations_draw_two_keys() {
        let (first, second) = (Memory::default(), Memory::default());
        assert!(load_or_create(&first, 1).is_ok() && load_or_create(&second, 1).is_ok());
        assert_ne!(first.key(), second.key());
    }

    #[test]
    fn a_vault_that_does_not_answer_gives_no_key_and_is_not_written() {
        let vault = Memory { refuses: true, ..Memory::default() };
        assert!(matches!(load_or_create(&vault, 1), Err(NoKey::Vault)));
        assert!(vault.accounts.borrow().is_empty());
    }

    #[test]
    fn a_secret_that_will_never_be_a_key_is_set_aside_and_a_new_key_drawn() {
        let vault = Memory::holding(&[1, 2, 3]);
        assert!(load_or_create(&vault, 1_700_000_000_000).is_ok());
        let accounts = vault.accounts.borrow();
        assert_eq!(accounts.get("meetings-key.lost-1700000000000"), Some(&vec![1, 2, 3]));
        assert_eq!(accounts.get(ACCOUNT).map(Vec::len), Some(32));
    }

    #[test]
    fn a_secret_that_cannot_be_set_aside_is_left_as_it_is() {
        let vault = Memory { forgets: Some("meetings-key.lost-"), ..Memory::holding(&[1, 2, 3]) };
        assert!(matches!(load_or_create(&vault, 1), Err(NoKey::Vault)));
        assert_eq!(vault.key(), Some(vec![1, 2, 3]));
    }

    #[test]
    fn a_key_the_vault_does_not_keep_is_not_used() {
        let vault = Memory { forgets: Some(ACCOUNT), ..Memory::default() };
        assert!(matches!(load_or_create(&vault, 1), Err(NoKey::Vault)));
    }
}
