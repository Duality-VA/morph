//! The real OS keychain, touched only when explicitly enabled.
//!
//! Run with `MORPH_KEYCHAIN_TESTS=1`; the default run skips with a message so
//! CI and a developer without a session keyring stay green.

use ai_host::key_store::{KeyPersistence, KeyStore, OsKeyStore};
use ai_host::provider::SecretString;
use view_model::assistant::ConnectionId;

#[tokio::test]
async fn the_os_keychain_round_trips_when_enabled() {
    if std::env::var_os("MORPH_KEYCHAIN_TESTS").as_deref() != Some(std::ffi::OsStr::new("1")) {
        eprintln!("skipping the OS keychain test: set MORPH_KEYCHAIN_TESTS=1 to enable it");
        return;
    }

    let store = OsKeyStore::new();
    let id = ConnectionId::from_bytes([0x42; 16]);
    let secret = SecretString::new("morph-keychain-test-value");

    let persistence = store
        .set(&id, secret)
        .await
        .expect("the OS keychain accepts a test key");
    assert!(matches!(
        persistence,
        KeyPersistence::Persisted | KeyPersistence::SessionOnly
    ));

    let read = store
        .get(&id)
        .await
        .expect("read the test key")
        .expect("the test key is present");
    assert_eq!(read.expose_secret(), "morph-keychain-test-value");

    store.delete(&id).await.expect("delete the test key");
    assert!(store.get(&id).await.expect("read after delete").is_none());
}
