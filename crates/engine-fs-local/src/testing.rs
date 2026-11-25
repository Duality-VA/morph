//! Reusable test support: an in-memory fake platform, decorators that observe
//! any platform, and the fixture API that the contract suite runs against.

mod contract;
mod decorators;
mod fake;
mod fixture;

pub use contract::run_contract_suite;
pub use decorators::{CountingPlatform, Gate, GatedPlatform, PlatformOp, RecordedCall};
pub use fake::{FakePlatform, FakePlatformBuilder, Fault};
pub use fixture::{
    Capabilities, Fixture, FixtureChange, FixtureEnv, FixtureFactory, FixtureNode, SuiteReport,
    apply_on_disk,
};
