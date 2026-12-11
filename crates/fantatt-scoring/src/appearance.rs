//! The points one appearance contributes (docs/05-scoring-spec.md §3–§4).

use fantatt_core::appearance::{AppearanceKind, Outcome};
use fantatt_core::division::DivisionTier;
use serde::{Deserialize, Serialize};

use crate::points::{Score, points};
use crate::ratio::{self, Contestants, UNIT_MULTIPLIER};

/// The multiplier an away appearance carries.
pub const AWAY_FACTOR: f64 = 1.2;

/// The multiplier a comeback win carries.
pub const COMEBACK_FACTOR: f64 = 1.3;

/// The multiplier a deciding singles win carries.
pub const DECIDER_FACTOR: f64 = 1.3;

/// The share of its points a doubles appearance carries.
pub const DOUBLES_DIVISOR: f64 = 2.0;

/// The base points each band's win and loss carry, strongest band first.
const WIN_POINTS: [f64; 5] = [15.0, 12.0, 10.0, 8.0, 6.0];
const LOSS_POINTS: [f64; 5] = [3.0, 3.0, 2.0, 2.0, 1.0];

/// The contextual conditions an appearance carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceConditions {
    pub is_away: bool,
    pub is_comeback: bool,
    pub is_decider: bool,
}

/// Everything one appearance contributes to a matchday score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppearanceScoreInput {
    pub tier: DivisionTier,
    pub kind: AppearanceKind,
    pub outcome: Outcome,
    pub played: bool,
    pub contestants: Contestants,
    pub conditions: AppearanceConditions,
}

/// The multipliers one appearance carries, as the spec §2 names them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Multipliers {
    pub away: f64,
    pub rating: f64,
    pub comeback: f64,
    pub decider: f64,
}

/// The trace a worked example prints for one appearance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppearanceBreakdown {
    pub base_points: Score,
    pub multipliers: Multipliers,
    pub points: Score,
}

/// One scored appearance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppearanceScore {
    breakdown: AppearanceBreakdown,
}

impl AppearanceScore {
    /// The points the appearance contributes.
    pub fn points(&self) -> Score {
        self.breakdown.points
    }

    /// The trace the points were built from.
    pub fn breakdown(&self) -> &AppearanceBreakdown {
        &self.breakdown
    }
}

/// Scores one appearance.
///
/// Answers None when the player did not contest it, so a walkover or an
/// absence contributes nothing rather than a zero.
pub fn score_appearance(input: &AppearanceScoreInput) -> Option<AppearanceScore> {
    let breakdown = appearance_breakdown(input)?;
    Some(AppearanceScore { breakdown })
}

/// The base points an appearance's band and outcome carry.
pub fn base_points(tier: DivisionTier, outcome: Outcome) -> Score {
    let value = match outcome {
        Outcome::Win => WIN_POINTS[band_strength(tier)],
        Outcome::Loss => LOSS_POINTS[band_strength(tier)],
    };
    points(value)
}

fn appearance_breakdown(input: &AppearanceScoreInput) -> Option<AppearanceBreakdown> {
    if !input.played {
        return None;
    }
    let multipliers = multipliers(input);
    Some(AppearanceBreakdown {
        base_points: base_points(input.tier, input.outcome),
        points: points_for(
            base_points(input.tier, input.outcome),
            input.kind,
            &multipliers,
        ),
        multipliers,
    })
}

/// The multipliers one appearance carries.
fn multipliers(input: &AppearanceScoreInput) -> Multipliers {
    let won = is_winner(input);
    let comeback = contextual(won && input.conditions.is_comeback, COMEBACK_FACTOR);
    let decider = contextual(
        won && input.conditions.is_decider && input.kind == AppearanceKind::Singles,
        DECIDER_FACTOR,
    );
    Multipliers {
        away: contextual(input.conditions.is_away, AWAY_FACTOR),
        rating: ratio::rating_multiplier(&input.contestants, input.kind),
        comeback,
        decider,
    }
}

/// The points one appearance's base and multipliers compose into.
fn points_for(base: Score, kind: AppearanceKind, multipliers: &Multipliers) -> Score {
    let composed = match kind {
        AppearanceKind::Singles => {
            base.raw()
                * multipliers.away
                * multipliers.rating
                * multipliers.comeback
                * multipliers.decider
        }
        AppearanceKind::Doubles => {
            (base.raw() * multipliers.away * multipliers.comeback) / DOUBLES_DIVISOR
        }
    };
    points(composed)
}

/// The multiplier a condition lifts to when it holds.
fn contextual(holds: bool, factor: f64) -> f64 {
    if holds { factor } else { UNIT_MULTIPLIER }
}

fn is_winner(input: &AppearanceScoreInput) -> bool {
    input.outcome == Outcome::Win
}

// why: DivisionTier::ALL orders the bands strongest to weakest, the order the
// spec's base-point table carries.
fn band_strength(tier: DivisionTier) -> usize {
    DivisionTier::ALL
        .iter()
        .position(|candidate| *candidate == tier)
        .expect("a declared band")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opponents(rating: i64) -> Contestants {
        Contestants {
            player_rating: Some(4070),
            opponent_rating: Some(rating),
            player_gender: Some(fantatt_core::player::Gender::Male),
            opponent_gender: Some(fantatt_core::player::Gender::Male),
        }
    }

    fn conditions() -> AppearanceConditions {
        AppearanceConditions {
            is_away: false,
            is_comeback: false,
            is_decider: false,
        }
    }

    fn singles(
        tier: DivisionTier,
        outcome: Outcome,
        contestants: Contestants,
    ) -> AppearanceScoreInput {
        AppearanceScoreInput {
            tier,
            kind: AppearanceKind::Singles,
            outcome,
            played: true,
            contestants,
            conditions: conditions(),
        }
    }

    #[test]
    fn every_band_carries_its_base_points() {
        let expected = [
            (DivisionTier::B2, 15.0, 3.0),
            (DivisionTier::C1, 12.0, 3.0),
            (DivisionTier::C2, 10.0, 2.0),
            (DivisionTier::D1, 8.0, 2.0),
            (DivisionTier::D2, 6.0, 1.0),
        ];
        for (tier, win, loss) in expected {
            assert_eq!(base_points(tier, Outcome::Win).raw(), win);
            assert_eq!(base_points(tier, Outcome::Loss).raw(), loss);
        }
    }

    #[test]
    fn a_quiet_singles_win_scores_its_base_points() {
        let scored = score_appearance(&singles(DivisionTier::D1, Outcome::Win, opponents(4000)))
            .expect("played");
        assert_eq!(scored.points().raw(), 8.0);
        assert_eq!(scored.breakdown().multipliers.away, UNIT_MULTIPLIER);
        assert_eq!(scored.breakdown().multipliers.rating, UNIT_MULTIPLIER);
    }

    #[test]
    fn the_contextual_multipliers_compose_multiplicatively() {
        let mut input = singles(DivisionTier::D1, Outcome::Win, opponents(4000));
        input.conditions = AppearanceConditions {
            is_away: true,
            is_comeback: true,
            is_decider: true,
        };
        let scored = score_appearance(&input).expect("played");
        assert_eq!(scored.breakdown().multipliers.away, AWAY_FACTOR);
        assert_eq!(scored.breakdown().multipliers.comeback, COMEBACK_FACTOR);
        assert_eq!(scored.breakdown().multipliers.decider, DECIDER_FACTOR);
        assert_eq!(scored.points().raw(), 8.0 * 1.2 * 1.3 * 1.3);
    }

    #[test]
    fn a_lost_singles_appearance_scores_its_base_loss_points() {
        let scored = score_appearance(&singles(DivisionTier::D1, Outcome::Loss, opponents(4000)))
            .expect("played");
        assert_eq!(scored.points().raw(), 2.0);
    }

    #[test]
    fn a_lost_appearance_carries_no_comeback_or_decider_multiplier() {
        let mut input = singles(DivisionTier::D1, Outcome::Loss, opponents(4000));
        input.conditions = AppearanceConditions {
            is_away: true,
            is_comeback: true,
            is_decider: true,
        };
        let scored = score_appearance(&input).expect("played");
        assert_eq!(scored.breakdown().multipliers.comeback, UNIT_MULTIPLIER);
        assert_eq!(scored.breakdown().multipliers.decider, UNIT_MULTIPLIER);
        assert_eq!(scored.points().raw(), 2.0 * AWAY_FACTOR);
    }

    #[test]
    fn a_doubles_win_halves_its_base_points_and_carries_no_rating_multiplier() {
        let mut input = singles(DivisionTier::D1, Outcome::Win, opponents(6000));
        input.kind = AppearanceKind::Doubles;
        input.conditions.is_away = true;
        let scored = score_appearance(&input).expect("played");
        assert_eq!(scored.breakdown().multipliers.rating, UNIT_MULTIPLIER);
        assert_eq!(scored.breakdown().multipliers.decider, UNIT_MULTIPLIER);
        assert_eq!(scored.points().raw(), (8.0 * AWAY_FACTOR) / DOUBLES_DIVISOR);
    }

    #[test]
    fn a_doubles_comeback_win_keeps_its_comeback_multiplier() {
        let mut input = singles(DivisionTier::D1, Outcome::Win, opponents(6000));
        input.kind = AppearanceKind::Doubles;
        input.conditions.is_comeback = true;
        let scored = score_appearance(&input).expect("played");
        assert_eq!(
            scored.points().raw(),
            (8.0 * COMEBACK_FACTOR) / DOUBLES_DIVISOR
        );
    }

    #[test]
    fn an_unplayed_appearance_scores_nothing_at_all() {
        let mut input = singles(DivisionTier::D1, Outcome::Win, opponents(4000));
        input.played = false;
        assert!(score_appearance(&input).is_none());
    }
}
