//! API-key storage: the OS keychain, with memory doubles for tests.
//!
//! Keys are never part of settings, a chat file or a log. [`KeyStore`] is the
//! only way to read or write one, and every OS call runs through
//! `spawn_blocking` because the platform keychain is synchronous.
//!
//! On Linux, a Secret Service that is unavailable when the store is first used
//! selects a process-memory map for the session and reports
//! [`KeyPersistence::SessionOnly`]; a locked or inaccessible store stays an
//! error. Windows never falls back silently.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use view_model::assistant::ConnectionId;

use crate::provider::SecretString;

/// Where a key was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPersistence {
    /// The OS keychain holds it across restarts.
    Persisted,
    /// Only this process holds it; it disappears on exit.
    SessionOnly,
}

/// A key-store failure that never contains the key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyStoreError {
    /// No backend is available on this system.
    #[error("the system key store is unavailable")]
    Unavailable,
    /// The backend exists but is locked or inaccessible.
    #[error("the system key store is locked or inaccessible")]
    Locked,
    /// The backend refused the request for another reason.
    #[error("the system key store refused the request")]
    Refused,
}

/// Stores one secret per Connection.
#[async_trait]
pub trait KeyStore: Send + Sync {
    /// Reads the saved key, or `None` when none exists.
    async fn get(&self, id: &ConnectionId) -> Result<Option<SecretString>, KeyStoreError>;

    /// Saves `secret`, replacing any previous value.
    async fn set(
        &self,
        id: &ConnectionId,
        secret: SecretString,
    ) -> Result<KeyPersistence, KeyStoreError>;

    /// Removes the saved key; removing an absent key succeeds.
    async fn delete(&self, id: &ConnectionId) -> Result<(), KeyStoreError>;
}

/// A process-memory key store for tests and the Linux session fallback.
#[derive(Debug, Clone, Default)]
pub struct MemoryKeyStore {
    values: Arc<Mutex<HashMap<ConnectionId, SecretString>>>,
}

impl MemoryKeyStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ConnectionId, SecretString>> {
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl KeyStore for MemoryKeyStore {
    async fn get(&self, id: &ConnectionId) -> Result<Option<SecretString>, KeyStoreError> {
        Ok(self.lock().get(id).cloned())
    }

    async fn set(
        &self,
        id: &ConnectionId,
        secret: SecretString,
    ) -> Result<KeyPersistence, KeyStoreError> {
        self.lock().insert(*id, secret);
        Ok(KeyPersistence::Persisted)
    }

    async fn delete(&self, id: &ConnectionId) -> Result<(), KeyStoreError> {
        self.lock().remove(id);
        Ok(())
    }
}

/// Whether this build may keep keys in memory when the OS store is absent.
const SESSION_FALLBACK: bool = cfg!(target_os = "linux");

/// The real key store over the OS keychain.
///
/// The keychain is opened lazily, on the first call, never at application
/// start. Service `morph`, account `connection/<uuid>`.
#[derive(Debug, Clone, Default)]
pub struct OsKeyStore {
    session: Arc<Mutex<HashMap<ConnectionId, SecretString>>>,
}

impl OsKeyStore {
    /// A store that opens the OS keychain on its first call.
    pub fn new() -> Self {
        Self::default()
    }

    fn session(&self) -> std::sync::MutexGuard<'_, HashMap<ConnectionId, SecretString>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the OS backend initialized.
    fn available() -> bool {
        keyring::Entry::store_status().is_ok()
    }
}

#[async_trait]
impl KeyStore for OsKeyStore {
    async fn get(&self, id: &ConnectionId) -> Result<Option<SecretString>, KeyStoreError> {
        if SESSION_FALLBACK && !Self::available() {
            return Ok(self.session().get(id).cloned());
        }
        let id = *id;
        tokio::task::spawn_blocking(move || {
            let entry = entry_for(&id)?;
            match entry.get_password() {
                Ok(password) => Ok(Some(SecretString::new(password))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(map_error(error)),
            }
        })
        .await
        .map_err(|_| KeyStoreError::Refused)?
    }

    async fn set(
        &self,
        id: &ConnectionId,
        secret: SecretString,
    ) -> Result<KeyPersistence, KeyStoreError> {
        if SESSION_FALLBACK && !Self::available() {
            self.session().insert(*id, secret);
            return Ok(KeyPersistence::SessionOnly);
        }
        let id = *id;
        let password = secret.expose_secret().to_owned();
        let result = tokio::task::spawn_blocking(move || {
            let entry = entry_for(&id)?;
            entry.set_password(&password).map_err(map_error)
        })
        .await
        .map_err(|_| KeyStoreError::Refused)?;
        result.map(|()| KeyPersistence::Persisted)
    }

    async fn delete(&self, id: &ConnectionId) -> Result<(), KeyStoreError> {
        if SESSION_FALLBACK && !Self::available() {
            self.session().remove(id);
            return Ok(());
        }
        let id = *id;
        tokio::task::spawn_blocking(move || {
            let entry = entry_for(&id)?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(map_error(error)),
            }
        })
        .await
        .map_err(|_| KeyStoreError::Refused)?
    }
}

/// The keychain entry for one Connection.
fn entry_for(id: &ConnectionId) -> Result<keyring::Entry, KeyStoreError> {
    let account = format!("connection/{}", uuid::Uuid::from_bytes(*id.as_bytes()));
    keyring::Entry::new("morph", &account).map_err(map_error)
}

fn map_error(error: keyring::Error) -> KeyStoreError {
    match error {
        keyring::Error::NoStorageAccess(_) => KeyStoreError::Locked,
        keyring::Error::NoDefaultStore | keyring::Error::PlatformFailure(_) => {
            KeyStoreError::Unavailable
        }
        _ => KeyStoreError::Refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> ConnectionId {
        ConnectionId::from_bytes([byte; 16])
    }

    /// A store whose backend reports itself unavailable.
    struct UnavailableStore;

    #[async_trait]
    impl KeyStore for UnavailableStore {
        async fn get(&self, _id: &ConnectionId) -> Result<Option<SecretString>, KeyStoreError> {
            Err(KeyStoreError::Unavailable)
        }

        async fn set(
            &self,
            _id: &ConnectionId,
            _secret: SecretString,
        ) -> Result<KeyPersistence, KeyStoreError> {
            Err(KeyStoreError::Unavailable)
        }

        async fn delete(&self, _id: &ConnectionId) -> Result<(), KeyStoreError> {
            Err(KeyStoreError::Unavailable)
        }
    }

    #[tokio::test]
    async fn the_memory_store_round_trips_and_deletes() {
        let store = MemoryKeyStore::new();
        assert_eq!(store.get(&id(1)).await, Ok(None));

        let persistence = store
            .set(&id(1), SecretString::new("secret-value"))
            .await
            .expect("the memory store accepts a key");
        assert_eq!(persistence, KeyPersistence::Persisted);
        let read = store.get(&id(1)).await.expect("read").expect("a value");
        assert_eq!(read.expose_secret(), "secret-value");

        store.delete(&id(1)).await.expect("delete");
        assert_eq!(store.get(&id(1)).await, Ok(None));
        store
            .delete(&id(1))
            .await
            .expect("deleting twice is harmless");
    }

    #[tokio::test]
    async fn an_unavailable_backend_reports_the_typed_failure() {
        let store = UnavailableStore;
        assert_eq!(store.get(&id(2)).await, Err(KeyStoreError::Unavailable));
    }

    #[tokio::test]
    async fn one_connection_never_sees_another_key() {
        let store = MemoryKeyStore::new();
        store
            .set(&id(3), SecretString::new("three"))
            .await
            .expect("set");
        store
            .set(&id(4), SecretString::new("four"))
            .await
            .expect("set");
        assert_eq!(
            store
                .get(&id(3))
                .await
                .expect("read")
                .expect("a value")
                .expose_secret(),
            "three"
        );
    }
}
