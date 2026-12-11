//! The opponent rating adjustment and the rating multiplier
//! (docs/05-scoring-spec.md §2.1–§2.2).

use fantatt_core::appearance::AppearanceKind;
use fantatt_core::player::Gender;
use fantatt_core::rating::PROVISIONAL_RATING;
use serde::{Deserialize, Serialize};

/// The share a female opponent counts for against a male player.
pub const FEMALE_OPPONENT_FACTOR: f64 = 0.75;

/// The rating points one step of rating ratio spans.
pub const RATING_RATIO_DIVISOR: f64 = 400.0;

/// The rating multiplier an appearance whose ratio does not clear the floor
/// carries.
pub const UNIT_MULTIPLIER: f64 = 1.0;

/// The two sides of one appearance: who played and what is known about them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Contestants {
    pub player_rating: Option<i64>,
    pub opponent_rating: Option<i64>,
    pub player_gender: Option<Gender>,
    pub opponent_gender: Option<Gender>,
}

/// The rating a player's appearances are scored against.
///
/// A player the source names no rating for plays on the provisional rating.
pub fn player_rating(contestants: &Contestants) -> i64 {
    contestants.player_rating.unwrap_or(PROVISIONAL_RATING)
}

/// The opponent rating an appearance faces after the gender adjustment.
///
/// Answers None when the source states no opponent rating.
pub fn adjusted_opponent_rating(contestants: &Contestants) -> Option<f64> {
    let opponent_rating = contestants.opponent_rating? as f64;
    Some(if counts_against_a_female_opponent(contestants) {
        opponent_rating * FEMALE_OPPONENT_FACTOR
    } else {
        opponent_rating
    })
}

/// The rating ratio the spec defines from an adjusted opponent rating.
pub fn rating_ratio(player_rating: i64, adjusted_opponent_rating: f64) -> f64 {
    (adjusted_opponent_rating - player_rating as f64) / RATING_RATIO_DIVISOR
}

/// The multiplier a rating ratio lifts to.
pub fn multiplier_for_ratio(ratio: f64) -> f64 {
    if ratio > UNIT_MULTIPLIER {
        ratio
    } else {
        UNIT_MULTIPLIER
    }
}

/// The rating multiplier one appearance carries.
///
/// Doubles carry none whatever the ratings say.
pub fn rating_multiplier(contestants: &Contestants, kind: AppearanceKind) -> f64 {
    if kind == AppearanceKind::Doubles {
        return UNIT_MULTIPLIER;
    }
    match adjusted_opponent_rating(contestants) {
        Some(adjusted) => multiplier_for_ratio(rating_ratio(player_rating(contestants), adjusted)),
        None => UNIT_MULTIPLIER,
    }
}

/// Whether the adjustment applies: a male player against a female opponent,
/// both stated.
// why: the rule bundle's unadjusted branch fires whenever the pair does not
// state both genders, so an unstated gender leaves the rating untouched
// instead of guessing.
fn counts_against_a_female_opponent(contestants: &Contestants) -> bool {
    matches!(contestants.player_gender, Some(Gender::Male))
        && matches!(contestants.opponent_gender, Some(Gender::Female))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contestants(player_rating: Option<i64>, opponent_rating: Option<i64>) -> Contestants {
        Contestants {
            player_rating,
            opponent_rating,
            player_gender: Some(Gender::Male),
            opponent_gender: Some(Gender::Male),
        }
    }

    #[test]
    fn a_male_player_faces_a_quarter_of_a_female_opponents_rating() {
        let mut sided = contestants(Some(4070), Some(5900));
        sided.opponent_gender = Some(Gender::Female);
        assert_eq!(adjusted_opponent_rating(&sided), Some(4425.0));
    }

    #[test]
    fn every_other_pairing_keeps_the_opponents_rating() {
        let same_gender = contestants(Some(4070), Some(5200));
        assert_eq!(adjusted_opponent_rating(&same_gender), Some(5200.0));

        let mut women = contestants(Some(4070), Some(5900));
        women.player_gender = Some(Gender::Female);
        assert_eq!(adjusted_opponent_rating(&women), Some(5900.0));

        let mut women_both = contestants(Some(4070), Some(5900));
        women_both.player_gender = Some(Gender::Female);
        women_both.opponent_gender = Some(Gender::Female);
        assert_eq!(adjusted_opponent_rating(&women_both), Some(5900.0));
    }

    #[test]
    fn an_unstated_gender_leaves_the_opponents_rating_untouched() {
        let mut silent_player = contestants(Some(4070), Some(5900));
        silent_player.player_gender = None;
        silent_player.opponent_gender = Some(Gender::Female);
        assert_eq!(adjusted_opponent_rating(&silent_player), Some(5900.0));

        let mut silent_opponent = contestants(Some(4070), Some(5900));
        silent_opponent.opponent_gender = None;
        assert_eq!(adjusted_opponent_rating(&silent_opponent), Some(5900.0));
    }

    #[test]
    fn a_silent_source_names_no_opponent_rating() {
        assert_eq!(
            adjusted_opponent_rating(&contestants(Some(4070), None)),
            None
        );
    }

    #[test]
    fn a_player_the_source_names_no_rating_for_plays_provisionally() {
        assert_eq!(
            player_rating(&contestants(None, Some(5900))),
            PROVISIONAL_RATING
        );
        assert_eq!(player_rating(&contestants(Some(4070), Some(5900))), 4070);
    }

    #[test]
    fn a_ratio_clears_the_floor_only_above_it() {
        assert_eq!(multiplier_for_ratio(0.8875), UNIT_MULTIPLIER);
        assert_eq!(multiplier_for_ratio(UNIT_MULTIPLIER), UNIT_MULTIPLIER);
        assert_eq!(multiplier_for_ratio(1.9425), 1.9425);
    }

    #[test]
    fn the_ratio_is_the_adjusted_difference_over_its_step() {
        assert_eq!(rating_ratio(4070, 4847.0), 1.9425);
        assert_eq!(rating_ratio(4070, 4425.0), 0.8875);
        assert_eq!(rating_ratio(4070, 4470.0), UNIT_MULTIPLIER);
    }

    #[test]
    fn a_singles_player_against_a_stronger_opponent_scores_the_ratio() {
        let sided = contestants(Some(4070), Some(4847));
        assert_eq!(rating_multiplier(&sided, AppearanceKind::Singles), 1.9425);
    }

    #[test]
    fn a_doubles_appearance_carries_no_rating_multiplier() {
        let sided = contestants(Some(4070), Some(4847));
        assert_eq!(
            rating_multiplier(&sided, AppearanceKind::Doubles),
            UNIT_MULTIPLIER
        );
    }

    #[test]
    fn a_singles_player_without_an_opponent_rating_keeps_the_floor() {
        let sided = contestants(Some(4070), None);
        assert_eq!(
            rating_multiplier(&sided, AppearanceKind::Singles),
            UNIT_MULTIPLIER
        );
    }

    #[test]
    fn a_female_opponent_stops_the_multiplier_at_the_floor() {
        let mut sided = contestants(Some(4070), Some(5900));
        sided.opponent_gender = Some(Gender::Female);
        assert_eq!(
            rating_multiplier(&sided, AppearanceKind::Singles),
            UNIT_MULTIPLIER
        );
    }

    #[test]
    fn a_provisional_player_enters_the_ratio_on_the_provisional_rating() {
        let sided = contestants(None, Some(4847));
        assert_eq!(
            rating_multiplier(&sided, AppearanceKind::Singles),
            (4847 - PROVISIONAL_RATING) as f64 / RATING_RATIO_DIVISOR
        );
    }
}
