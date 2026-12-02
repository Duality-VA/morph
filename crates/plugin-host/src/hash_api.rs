//! The Lua `hash` namespace and the pure digest function.
//!
//! Why this file exists: scrapers check content identity and checksum files,
//! and Lua cannot hash a large byte string quickly or safely.

use mlua::{Lua, MultiValue, Value, Variadic};
use sha2::Digest;

use crate::api_args::{argument_error, error_result, one};
use crate::budget::Phase;
use crate::limits::{HASH_CALL_TOTAL, HASH_MAX_INPUT};
use crate::sandbox::SandboxContext;

/// The digests the namespace offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    /// SHA-1, 40 hex characters.
    Sha1,
    /// SHA-256, 64 hex characters.
    Sha256,
    /// MD5, 32 hex characters.
    Md5,
}

/// The lowercase hex digest of `bytes`.
pub fn digest_hex(algorithm: HashAlgorithm, bytes: &[u8]) -> String {
    let digest: Vec<u8> = match algorithm {
        HashAlgorithm::Sha1 => sha1::Sha1::digest(bytes).to_vec(),
        HashAlgorithm::Sha256 => sha2::Sha256::digest(bytes).to_vec(),
        HashAlgorithm::Md5 => md5_digest::Md5::digest(bytes).to_vec(),
    };
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Installs the locked `hash` table.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let hash = lua.create_table()?;
    for (name, algorithm) in [
        ("sha1", HashAlgorithm::Sha1),
        ("sha256", HashAlgorithm::Sha256),
        ("md5", HashAlgorithm::Md5),
    ] {
        let context = context.clone();
        hash.set(
            name,
            lua.create_function(move |lua, args: Variadic<Value>| {
                call(lua, &context, name, algorithm, args.into_iter().collect())
            })?,
        )?;
    }
    let hash = crate::ui_api::lock(lua, &hash, "hash")?;
    lua.globals().set("hash", hash)
}

fn call(
    lua: &Lua,
    context: &SandboxContext,
    name: &str,
    algorithm: HashAlgorithm,
    args: Vec<Value>,
) -> mlua::Result<MultiValue> {
    if matches!(context.phase.get(), None | Some(Phase::Load)) {
        return error_result(lua, "NotAvailable", format!("hash.{name}: NotAvailable"));
    }
    let bytes = match args.first() {
        Some(Value::String(value)) => value.as_bytes(),
        _ => {
            return Err(argument_error(format!(
                "hash.{name}: argument 1 must be a string"
            )));
        }
    };
    let length = bytes.len() as u64;
    if length > HASH_MAX_INPUT {
        return error_result(
            lua,
            "TooLarge",
            format!("hash.{name}: TooLarge ({length} bytes; limit {HASH_MAX_INPUT})"),
        );
    }
    if context.call_meter.hash_would_exceed(length) {
        return error_result(
            lua,
            "TooLarge",
            format!("hash.{name}: TooLarge (the call total would pass {HASH_CALL_TOTAL} bytes)"),
        );
    }
    context.call_meter.add_hashed(length);
    let hex = digest_hex(algorithm, &bytes);
    Ok(one(Value::String(lua.create_string(hex)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(algorithm: HashAlgorithm, text: &str) -> String {
        digest_hex(algorithm, text.as_bytes())
    }

    #[test]
    fn the_fips_and_rfc_vectors_match() {
        assert_eq!(
            hex(HashAlgorithm::Sha1, ""),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            hex(HashAlgorithm::Sha1, "abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(HashAlgorithm::Sha256, ""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(HashAlgorithm::Sha256, "abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(HashAlgorithm::Md5, ""),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
        assert_eq!(
            hex(HashAlgorithm::Md5, "abc"),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }

    #[test]
    fn the_million_a_vectors_match() {
        let million = "a".repeat(1_000_000);
        assert_eq!(
            hex(HashAlgorithm::Sha1, &million),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
        assert_eq!(
            hex(HashAlgorithm::Sha256, &million),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        assert_eq!(
            hex(HashAlgorithm::Md5, &million),
            "7707d6ae4e027c70eea2a935c2296f21"
        );
    }

    #[test]
    fn the_448_and_896_bit_messages_match() {
        let abc_448 = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            hex(HashAlgorithm::Sha1, abc_448),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        let abc_896 = concat!(
            "abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmn",
            "hijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
        );
        assert_eq!(
            hex(HashAlgorithm::Sha256, abc_896),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
    }

    #[test]
    fn the_digest_lengths_are_documented() {
        assert_eq!(digest_hex(HashAlgorithm::Sha1, b"x").len(), 40);
        assert_eq!(digest_hex(HashAlgorithm::Sha256, b"x").len(), 64);
        assert_eq!(digest_hex(HashAlgorithm::Md5, b"x").len(), 32);
    }

    fn oracle_hex(bytes: &[u8]) -> (String, String, String) {
        let sha1 = sha1_smol::Sha1::from(bytes).digest().to_string();
        let sha256 = hmac_sha256::Hash::hash(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let md5 = md5_oracle::compute(bytes)
            .0
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (sha1, sha256, md5)
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]

        /// Property 32: Hash digests match the standards, deterministically
        /// and within bounds.
        #[test]
        fn hash_digests_match_the_standards(
            length in proptest::prelude::prop_oneof![
                proptest::prelude::Just(0_usize),
                proptest::prelude::Just(55_usize),
                proptest::prelude::Just(56_usize),
                proptest::prelude::Just(63_usize),
                proptest::prelude::Just(64_usize),
                proptest::prelude::Just(65_usize),
                proptest::prelude::Just(1024_usize),
                0_usize..=128 * 1024,
            ],
        ) {
            let bytes: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
            let (sha1, sha256, md5) = oracle_hex(&bytes);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Sha1, &bytes), sha1);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Sha256, &bytes), sha256);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Md5, &bytes), md5);
            proptest::prop_assert_eq!(
                digest_hex(HashAlgorithm::Sha256, &bytes),
                digest_hex(HashAlgorithm::Sha256, &bytes)
            );
        }

        #[test]
        fn the_four_mib_bound_hashes_the_same_bytes(
            length in proptest::prelude::prop_oneof![
                proptest::prelude::Just(4 * 1024 * 1024 - 1),
                proptest::prelude::Just(4 * 1024 * 1024),
            ],
        ) {
            let bytes = vec![0x5a_u8; length];
            let (sha1, sha256, md5) = oracle_hex(&bytes);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Sha1, &bytes), sha1);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Sha256, &bytes), sha256);
            proptest::prop_assert_eq!(digest_hex(HashAlgorithm::Md5, &bytes), md5);
        }
    }
}
