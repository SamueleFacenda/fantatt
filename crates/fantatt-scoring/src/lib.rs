//! Matchday scoring engine: the points a player's appearances earn, computed
//! as unrounded f64 arithmetic and rounded once where storage and presentation
//! take them (docs/05-scoring-spec.md, docs/23-scoring-engine.md).
#![forbid(unsafe_code)]

pub mod appearance;
pub mod matchday;
pub mod points;
pub mod ratio;
pub mod week_one;

pub use appearance::{
    AppearanceBreakdown, AppearanceConditions, AppearanceScore, AppearanceScoreInput, base_points,
    score_appearance,
};
pub use matchday::{MatchdayContribution, MatchdayInput, MatchdayScore, score_matchday};
pub use points::{Score, StoredScore};
pub use ratio::{Contestants, adjusted_opponent_rating, rating_multiplier, rating_ratio};
pub use week_one::is_first_matchday_of_year;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {}
}
