//! Measures one 4 MiB `hash.sha1` and `hash.sha256` call.
//!
//! Run with `cargo run -p plugin-host --release --example hash_time`.

use std::time::Instant;

use plugin_host::{HashAlgorithm, digest_hex};

fn main() {
    let bytes = vec![0x5a_u8; 4 * 1024 * 1024];
    for (name, algorithm) in [
        ("sha1", HashAlgorithm::Sha1),
        ("sha256", HashAlgorithm::Sha256),
    ] {
        let runs = 20;
        let mut best = u128::MAX;
        for _ in 0..runs {
            let started = Instant::now();
            let _ = digest_hex(algorithm, &bytes);
            best = best.min(started.elapsed().as_micros());
        }
        println!("{name} 4 MiB: {best} us best of {runs}");
    }
}
