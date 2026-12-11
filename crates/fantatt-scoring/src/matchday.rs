//! The matchday score, its bonuses, and the year's opening week
//! (docs/05-scoring-spec.md §5–§7).

use fantatt_core::appearance::{AppearanceKind, Outcome};
use serde::{Deserialize, Serialize};
use time::Date;

use crate::appearance::{self, AppearanceScore, AppearanceScoreInput};
use crate::points::{Score, points};
use crate::week_one;

/// The bonus a player's team winning the tie adds.
pub const TEAM_WIN_BONUS: f64 = 3.0;

/// The bonus a player winning both singles of a matchday adds.
pub const DOUBLET_BONUS: f64 = 2.0;

/// The singles wins an individual doublet needs.
const DOUBLET_TARGET: usize = 2;

/// One player's matchday: the appearances it carries and its context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchdayInput {
    pub appearances: Vec<AppearanceScoreInput>,
    pub team_won: bool,
    pub date: Date,
    pub played_before: Vec<Date>,
}

/// The points one matchday contributed for one player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchdayScore {
    pub appearances: Vec<AppearanceScore>,
    pub match_points: Score,
    pub team_win_bonus: Score,
    pub doublet_bonus: Score,
}

impl MatchdayScore {
    /// The points the matchday contributes to every aggregation.
    pub fn total(&self) -> Score {
        self.match_points
            .checked_add(self.team_win_bonus)
            .and_then(|sum| sum.checked_add(self.doublet_bonus))
            .expect("finite matchday points")
    }
}

/// What one matchday contributed to a player's season.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "contribution", rename_all = "snake_case")]
pub enum MatchdayContribution {
    /// The matchday counts.
    Counted(MatchdayScore),
    /// The year's opening matchday: computed for a breakdown view, and
    /// contributing nothing to every aggregation.
    Excluded(MatchdayScore),
}

impl MatchdayContribution {
    /// The points an aggregation sums.
    pub fn contributing(&self) -> Score {
        match self {
            Self::Counted(score) => score.total(),
            Self::Excluded(_) => Score::zero(),
        }
    }

    /// The score the matchday computed, excluded or not.
    pub fn score(&self) -> &MatchdayScore {
        match self {
            Self::Counted(score) | Self::Excluded(score) => score,
        }
    }
}

/// Scores one player's matchday.
pub fn score_matchday(input: &MatchdayInput) -> MatchdayContribution {
    let score = matchday_score(input);
    if week_one::is_first_matchday_of_year(input.date, &input.played_before) {
        MatchdayContribution::Excluded(score)
    } else {
        MatchdayContribution::Counted(score)
    }
}

fn matchday_score(input: &MatchdayInput) -> MatchdayScore {
    let appearances = scored_appearances(input);
    MatchdayScore {
        team_win_bonus: team_win_bonus(input.team_won),
        doublet_bonus: doublet_bonus(&input.appearances),
        match_points: summed_points(&appearances),
        appearances,
    }
}

fn scored_appearances(input: &MatchdayInput) -> Vec<AppearanceScore> {
    input
        .appearances
        .iter()
        .filter_map(appearance::score_appearance)
        .collect()
}

/// The appearance points one matchday sums.
// why: the points add in ascending order, so the total is a function of the
// appearances themselves rather than the order a caller lists them in.
fn summed_points(appearances: &[AppearanceScore]) -> Score {
    let mut ordered: Vec<Score> = appearances.iter().map(AppearanceScore::points).collect();
    ordered.sort_by(|left, right| left.raw().total_cmp(&right.raw()));
    ordered.into_iter().fold(Score::zero(), |total, points| {
        total.checked_add(points).expect("finite appearance points")
    })
}

fn team_win_bonus(team_won: bool) -> Score {
    if team_won {
        points(TEAM_WIN_BONUS)
    } else {
        Score::zero()
    }
}

/// The doublet bonus: the player won both singles of the matchday.
fn doublet_bonus(appearances: &[AppearanceScoreInput]) -> Score {
    let singles_won = appearances
        .iter()
        .filter(|appearance| is_singles_win(appearance))
        .count();
    if singles_won == DOUBLET_TARGET {
        points(DOUBLET_BONUS)
    } else {
        Score::zero()
    }
}

fn is_singles_win(appearance: &AppearanceScoreInput) -> bool {
    appearance.played
        && appearance.kind == AppearanceKind::Singles
        && appearance.outcome == Outcome::Win
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantatt_core::division::DivisionTier;
    use fantatt_core::player::Gender;
    use time::Month;

    use crate::appearance::AppearanceConditions;
    use crate::ratio::Contestants;

    fn played_on() -> time::Date {
        time::Date::from_calendar_date(2026, Month::September, 26).expect("valid date")
    }

    fn played_before() -> Vec<time::Date> {
        vec![time::Date::from_calendar_date(2026, Month::January, 10).expect("valid date")]
    }

    fn contestants() -> Contestants {
        Contestants {
            player_rating: Some(4070),
            opponent_rating: Some(4000),
            player_gender: Some(Gender::Male),
            opponent_gender: Some(Gender::Male),
        }
    }

    fn appearance(
        tier: DivisionTier,
        kind: AppearanceKind,
        outcome: Outcome,
    ) -> AppearanceScoreInput {
        AppearanceScoreInput {
            tier,
            kind,
            outcome,
            played: true,
            contestants: contestants(),
            conditions: AppearanceConditions {
                is_away: false,
                is_comeback: false,
                is_decider: false,
            },
        }
    }

    fn input(appearances: Vec<AppearanceScoreInput>, team_won: bool) -> MatchdayInput {
        MatchdayInput {
            appearances,
            team_won,
            date: played_on(),
            played_before: played_before(),
        }
    }

    #[test]
    fn a_matchday_sums_its_appearances_and_its_bonuses() {
        let appearances = vec![
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
            appearance(DivisionTier::D1, AppearanceKind::Doubles, Outcome::Loss),
        ];
        let contribution = score_matchday(&input(appearances, true));
        let score = contribution.score();
        assert_eq!(score.match_points.raw(), 8.0 + 8.0 + 1.0);
        assert_eq!(score.team_win_bonus.raw(), TEAM_WIN_BONUS);
        assert_eq!(score.doublet_bonus.raw(), DOUBLET_BONUS);
        assert_eq!(
            contribution.contributing().raw(),
            8.0 + 8.0 + 1.0 + 3.0 + 2.0
        );
    }

    #[test]
    fn a_player_who_did_not_contest_an_appearance_scores_nothing_for_it() {
        let mut unplayed = appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win);
        unplayed.played = false;
        let contribution = score_matchday(&input(vec![unplayed], true));
        assert_eq!(contribution.score().match_points.raw(), 0.0);
        assert_eq!(contribution.score().appearances.len(), 0);
        assert_eq!(contribution.contributing().raw(), TEAM_WIN_BONUS);
    }

    #[test]
    fn one_singles_win_carries_no_doublet() {
        let one = vec![appearance(
            DivisionTier::D1,
            AppearanceKind::Singles,
            Outcome::Win,
        )];
        assert_eq!(
            score_matchday(&input(one, false))
                .score()
                .doublet_bonus
                .raw(),
            0.0
        );
    }

    #[test]
    fn two_singles_wins_carry_the_doublet() {
        let two = vec![
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
        ];
        assert_eq!(
            score_matchday(&input(two, false))
                .score()
                .doublet_bonus
                .raw(),
            DOUBLET_BONUS
        );
    }

    #[test]
    fn three_singles_wins_carry_no_doublet() {
        let three = vec![
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win),
        ];
        assert_eq!(
            score_matchday(&input(three, false))
                .score()
                .doublet_bonus
                .raw(),
            0.0
        );
    }

    #[test]
    fn two_lost_singles_carry_no_doublet() {
        let losses = vec![
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Loss),
            appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Loss),
        ];
        assert_eq!(
            score_matchday(&input(losses, false))
                .score()
                .doublet_bonus
                .raw(),
            0.0
        );
    }

    #[test]
    fn the_years_opening_matchday_contributes_nothing() {
        let appearances = vec![appearance(
            DivisionTier::D1,
            AppearanceKind::Singles,
            Outcome::Win,
        )];
        let mut opening = input(appearances, true);
        opening.played_before = vec![];
        let contribution = score_matchday(&opening);
        assert!(matches!(contribution, MatchdayContribution::Excluded(_)));
        assert_eq!(contribution.contributing().raw(), 0.0);
        assert_eq!(contribution.score().match_points.raw(), 8.0);
    }

    #[test]
    fn the_appearance_order_does_not_move_the_total() {
        let singles_win = appearance(DivisionTier::D1, AppearanceKind::Singles, Outcome::Win);
        let doubles_loss = appearance(DivisionTier::D1, AppearanceKind::Doubles, Outcome::Loss);
        let forwards = score_matchday(&input(
            vec![singles_win.clone(), doubles_loss.clone()],
            true,
        ));
        let backwards = score_matchday(&input(vec![doubles_loss, singles_win], true));
        assert_eq!(
            forwards.contributing().stored(),
            backwards.contributing().stored()
        );
    }
}
