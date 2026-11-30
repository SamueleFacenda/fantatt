//! Rule bundles: game logic as immutable, content-addressed artifacts.
//!
//! A bundle is a directory `rules/<name>/<semver>/` whose `manifest.toml`
//! declares the entry points an engine may call. Loading a bundle hashes its
//! manifest and every file it carries into one ruleset version, so a derived
//! score always names the exact rules that produced it and an edited rule
//! reads as a new version rather than a silent change
//! (docs/04-reasoning-rules.md §3).

pub mod bundle;
pub mod error;
pub mod manifest;
pub mod ruleset;
pub mod shapes;

pub use bundle::{Bundle, BundleFile, BundleSet, Verification};
pub use error::BundleError;
pub use manifest::{Evidence, Manifest};
pub use ruleset::RulesetVersion;
pub use shapes::{CaseOutcome, ShapeViolation, Shapes};

/// The serialisation formats a document can arrive in when the shapes validate
/// it: the canonical N-Triples the assert pipeline feeds the commit id, and the
/// readable Turtle the conformance golden cases carry.
pub use rudof_rdf::rdf_core::RDFFormat;
