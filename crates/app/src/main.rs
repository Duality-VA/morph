//! The `morph` binary: a thin shell over the library target.

#![allow(unused_crate_dependencies)]

fn main() -> anyhow::Result<()> {
    morph::run(morph::config::Startup::from_args(std::env::args().skip(1)))
}
