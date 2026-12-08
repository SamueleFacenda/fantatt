//! The discovery read model: competitions, matchdays, and players as the
//! `/api/v1` surface reads them (docs/07-api-spec.md §4).
//!
//! Postgres stays the system of record for these reads; the knowledge graph is
//! a projection (docs/03-knowledge-graph.md §8). The seed writes one recorded
//! matchday into the read tables — competition, teams, matchday, ties, and the
//! per-player appearances — from the canonical records the ingest parsers
//! produce, deriving only the values the schema cannot leave empty and stating
//! every such default in a comment. The queries read the same tables back with
//! opaque-cursor pagination.

pub mod derive;
pub mod error;
pub mod pagination;
pub mod query;
pub mod seed;

pub use derive::{MatchRow, MatchdayRecord, derive_matchday, matchday_status};
pub use error::DiscoveryError;
pub use pagination::{DEFAULT_LIMIT, MAX_LIMIT, Page, PaginationError};
pub use query::{
    AppearanceKeyset, AppearancePage, AppearanceRow, CompetitionDetail, CompetitionFilter,
    CompetitionKeyset, CompetitionPage, CompetitionRow, DiscoveryStore, MatchdayDetail,
    MatchdayKeyset, MatchdayPage, MatchdayRow, PlayerDetail, PlayerFilter, PlayerKeyset,
    PlayerPage, PlayerRow, RatingRow, TeamRef, TieRow,
};
pub use seed::{
    AppearanceSeed, CompetitionSeed, DerivedMatchday, DerivedTie, MatchdaySeed, PlayerSeed,
    RatingSeed, ScoringInputs, SeedStore, SeededMatchday, Side, TieSeed,
};
