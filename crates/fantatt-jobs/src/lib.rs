//! Scheduler and worker processes.
//!
//! The Postgres-backed queue carries the work list discovery plans: the sweep
//! walks the portal, records every page it fetched in the ingest ledger, and
//! enqueues the fetch jobs the worker drains. The same queue carries the cost
//! recompute, which publishes one league's cost index. Job state lives in the
//! database, so a restart re-reads the queue and nothing is lost
//! (docs/06-data-pipeline.md §4).

pub mod config;
pub mod cost;
pub mod discovery;
pub mod identity;
pub mod ids;
pub mod leagues;
pub mod scheduler;
pub mod store;
pub mod sweep;
pub mod worker;

pub use discovery::{DiscoveryStore, SeedStore};
pub use identity::{Applied, IdentityStore, QueuedAmbiguity};
pub use store::{ClaimedJob, NewJob, Outcome, Store};
