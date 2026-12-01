//! The content hash of a plugin tree (Requirement 15.3).
//!
//! The hash only detects a change between Morph's own copies, so it needs to be
//! stable across releases rather than resist attack. It is a 64-bit FNV-1a over
//! the files sorted by path, each contributing its path, a NUL byte, its length
//! and its bytes; a rename changes the hash.

/// The prefix every hash text carries.
pub const HASH_PREFIX: &str = "fnv1a64:";

/// Hashes the files of one tree, given their plugin-relative paths and bytes.
pub fn content_hash(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, bytes) in sorted {
        for byte in path.as_bytes().iter().copied().chain([0u8]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        for byte in (bytes.len() as u64).to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{HASH_PREFIX}{hash:016x}")
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(path: &str, bytes: &str) -> (String, Vec<u8>) {
        (path.to_owned(), bytes.as_bytes().to_vec())
    }

    #[test]
    fn the_order_of_the_files_does_not_matter() {
        let first = content_hash(&[file("init.lua", "a"), file("plugin.toml", "b")]);
        let second = content_hash(&[file("plugin.toml", "b"), file("init.lua", "a")]);
        assert_eq!(first, second);
    }

    #[test]
    fn a_rename_changes_the_hash() {
        let first = content_hash(&[file("views/a.lua", "return {}")]);
        let second = content_hash(&[file("views/b.lua", "return {}")]);
        assert_ne!(first, second);
    }

    #[test]
    fn a_content_change_changes_the_hash() {
        let first = content_hash(&[file("init.lua", "return {}")]);
        let second = content_hash(&[file("init.lua", "return { }")]);
        assert_ne!(first, second);
    }

    #[test]
    fn the_text_is_prefixed_and_sixteen_hex_digits() {
        let hash = content_hash(&[file("init.lua", "return {}")]);
        let hex = hash.strip_prefix(HASH_PREFIX).expect("the prefix");
        assert_eq!(hex.len(), 16);
        assert!(hex.chars().all(|character| character.is_ascii_hexdigit()));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn equal_files_hash_equal(
            files in prop::collection::vec(
                ("[a-z/]{1,12}", prop::collection::vec(any::<u8>(), 0..20)),
                0..8,
            ),
        ) {
            let files: Vec<(String, Vec<u8>)> = files;
            let mut reversed = files.clone();
            reversed.reverse();
            prop_assert_eq!(content_hash(&files), content_hash(&reversed));
        }
    }
}
