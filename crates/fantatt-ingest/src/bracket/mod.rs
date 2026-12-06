//! The tournament bracket parsers: the tabellone home a bracket home links
//! and the section pages it lists — the round-robin groups, the elimination
//! tables, the Top AB placement brackets, and the final classification a Top
//! AB gara prints beside them — become the canonical records of the model
//! module (docs/06-data-pipeline.md §2, §3.4).

pub mod error;
pub mod grid;
pub mod model;
pub mod parse;

pub use error::BracketParseError;
pub use model::{
    BracketPhase, BracketSet, Completeness, EliminationBracket, EliminationMatch, Entrant,
    FinalRow, Girone, GironeMatch, ParsedBracketSection, ParsedTabelloneHome, PlacementBranch,
    SkippedSection, StandingRow, TabelloneEntry,
};
pub use parse::{BracketCoordinates, parse_bracket_section, parse_tabellone_home};
