//! Reusable test support: an in-memory fake platform, decorators that observe
//! any platform, and the fixture API that the contract suite runs against.

mod contract;
mod decorators;
mod fake;
mod fixture;

pub use contract::run_contract_suite;
pub use decorators::{CountingPlatform, Gate, GatedPlatform, PlatformOp, RecordedCall};
pub use fake::{FakePlatform, FakePlatformBuilder};
pub use fixture::{Capabilities, Fixture, FixtureEnv, FixtureFactory, FixtureNode, SuiteReport};
