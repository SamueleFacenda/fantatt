//! The canonical bracket model: what a tabellone states, as typed records a
//! worker can assert and the predictor mode (G4.1) can rank against
//! (docs/06-data-pipeline.md §3.4).

use serde::{Deserialize, Serialize};
use time::Date;

/// The completeness marker a tabellone prints beside a section: how many of
/// its ties are decided, and how many it schedules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Completeness {
    pub played: u32,
    pub total: u32,
}

impl Completeness {
    /// The share of ties decided, as the page prints it.
    pub fn is_partial(self) -> bool {
        self.played < self.total
    }
}

/// One section a tabellone home links, with the marker it prints beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabelloneEntry {
    pub href: String,
    pub label: String,
    pub completeness: Option<Completeness>,
}

/// A tabellone home: the tournament, when and where it was played, and every
/// section page it links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedTabelloneHome {
    pub tournament: String,
    pub place: String,
    pub date: Date,
    pub sections: Vec<TabelloneEntry>,
}

/// Why a sweep skipped a section the home marked partial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedSection {
    pub href: String,
    pub completeness: Completeness,
}

/// What one section page carries: its phase and the records it parsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedBracketSection {
    pub tournament: String,
    pub section: String,
    pub phase: BracketPhase,
}

/// The phase a section page ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum BracketPhase {
    /// Round-robin groups: every girone's matches and its classification.
    Gironi { gironi: Vec<Girone> },
    /// Elimination tables: the main bracket and, when the tournament ran one,
    /// the consolation bracket.
    Eliminatorie { brackets: Vec<EliminationBracket> },
    /// The Top AB placement brackets: one branch per placement window.
    Placement { branches: Vec<PlacementBranch> },
    /// The final classification a Top AB gara prints beside its bracket.
    FinalClassification { rows: Vec<FinalRow> },
}

/// One round-robin group: its ties and the classification the page prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Girone {
    pub number: u32,
    pub matches: Vec<GironeMatch>,
    pub standings: Vec<StandingRow>,
}

/// One tie of a girone, from the first player's perspective.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GironeMatch {
    pub player_a: String,
    pub player_b: String,
    pub sets_won: Option<(u8, u8)>,
    pub sets: Vec<(u8, u8)>,
}

/// One classification row of a girone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingRow {
    pub rank: u32,
    pub player: String,
    pub points: u32,
    pub played: u32,
    pub wins: u32,
    pub losses: u32,
}

/// One elimination table: the label the page prints above it, and its ties.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EliminationBracket {
    pub label: String,
    pub matches: Vec<EliminationMatch>,
}

/// One tie of an elimination table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EliminationMatch {
    /// The round one-based: the bit count the span of the cell covers.
    pub round: u32,
    pub player_a: Option<Entrant>,
    pub player_b: Option<Entrant>,
    pub winner: Option<Entrant>,
    pub sets: Vec<BracketSet>,
    /// True when the page marks the tie retired; a retired set scores 0.
    pub retired: bool,
}

/// One player an elimination table names, with the code it prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entrant {
    pub name: String,
    pub code: Option<String>,
}

/// One set as the bracket prints it: the points and whose set it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BracketSet {
    pub points: u8,
    pub won: bool,
}

/// One Top AB branch: its placement window and the ties that decide it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementBranch {
    pub label: String,
    pub matches: Vec<EliminationMatch>,
}

/// One row of a final classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalRow {
    pub rank: u32,
    pub player: String,
}
