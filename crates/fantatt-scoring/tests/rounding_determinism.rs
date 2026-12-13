//! Property tests for the scoring engine: rounding determinism.
//!
//! The roadmap mandates a fuzz test asserting that rounding is deterministic,
//! so the same appearances score the same stored value whatever order a caller
//! lists them in, every time the engine runs.

use fantatt_core::appearance::{AppearanceKind, Outcome};
use fantatt_core::division::DivisionTier;
use fantatt_core::player::Gender;
use fantatt_scoring::appearance::{AppearanceConditions, AppearanceScoreInput};
use fantatt_scoring::matchday::MatchdayInput;
use fantatt_scoring::ratio::Contestants;
use fantatt_scoring::score_matchday;
use proptest::prelude::*;
use time::{Date, Month};

fn tier() -> impl Strategy<Value = DivisionTier> {
    prop_oneof![
        Just(DivisionTier::B2),
        Just(DivisionTier::C1),
        Just(DivisionTier::C2),
        Just(DivisionTier::D1),
        Just(DivisionTier::D2),
    ]
}

fn kind() -> impl Strategy<Value = AppearanceKind> {
    prop_oneof![Just(AppearanceKind::Singles), Just(AppearanceKind::Doubles),]
}

fn outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![Just(Outcome::Win), Just(Outcome::Loss)]
}

fn rating() -> impl Strategy<Value = Option<i64>> {
    prop_oneof![Just(None), (1i64..=8000).prop_map(Some)]
}

fn gender() -> impl Strategy<Value = Option<Gender>> {
    prop_oneof![
        Just(None),
        Just(Some(Gender::Male)),
        Just(Some(Gender::Female)),
    ]
}

fn conditions() -> impl Strategy<Value = AppearanceConditions> {
    (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(is_away, is_comeback, is_decider)| {
        AppearanceConditions {
            is_away,
            is_comeback,
            is_decider,
        }
    })
}

fn contestants() -> impl Strategy<Value = Contestants> {
    (rating(), rating(), gender(), gender()).prop_map(
        |(player_rating, opponent_rating, player_gender, opponent_gender)| Contestants {
            player_rating,
            opponent_rating,
            player_gender,
            opponent_gender,
        },
    )
}

fn appearance() -> impl Strategy<Value = AppearanceScoreInput> {
    (
        tier(),
        kind(),
        outcome(),
        any::<bool>(),
        contestants(),
        conditions(),
    )
        .prop_map(|(tier, kind, outcome, played, contestants, conditions)| {
            AppearanceScoreInput {
                tier,
                kind,
                outcome,
                played,
                contestants,
                conditions,
            }
        })
}

fn day() -> impl Strategy<Value = Date> {
    (2026i32..=2027, 1u8..=12, 1u8..=28).prop_map(|(year, month, day)| {
        Date::from_calendar_date(year, Month::try_from(month).expect("a month"), day)
            .expect("a valid date")
    })
}

fn matchday() -> impl Strategy<Value = MatchdayInput> {
    (
        prop::collection::vec(appearance(), 0..6),
        any::<bool>(),
        day(),
        prop::collection::vec(day(), 0..3),
    )
        .prop_map(
            |(appearances, team_won, date, played_before)| MatchdayInput {
                appearances,
                team_won,
                date,
                played_before,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_same_matchday_scores_the_same_every_time(input in matchday()) {
        let first = score_matchday(&input);
        let second = score_matchday(&input);
        prop_assert_eq!(
            first.contributing().stored(),
            second.contributing().stored()
        );
        prop_assert_eq!(first.contributing().display(), second.contributing().display());
    }

    #[test]
    fn the_appearance_order_does_not_move_the_stored_score(mut input in matchday()) {
        let forwards = score_matchday(&input);
        input.appearances.reverse();
        let backwards = score_matchday(&input);
        prop_assert_eq!(
            forwards.contributing().stored(),
            backwards.contributing().stored()
        );
        prop_assert_eq!(
            forwards.contributing().display(),
            backwards.contributing().display()
        );
    }

    #[test]
    fn a_stored_score_carries_exactly_four_decimal_places(input in matchday()) {
        let score = score_matchday(&input).contributing();
        let stored = score.stored().to_string();
        let fraction = stored.split_once('.').expect("a decimal point").1;
        prop_assert_eq!(fraction.len(), 4, "{}", stored);
        let scaled: i64 = format!(
            "{}{}",
            stored.split_once('.').expect("a decimal point").0,
            fraction
        )
        .parse()
        .expect("a scaled integer");
        prop_assert_eq!(scaled, score.stored().ten_thousandths());
    }

    #[test]
    fn a_displayed_score_carries_exactly_one_decimal_place(input in matchday()) {
        let display = score_matchday(&input).contributing().display();
        let fraction = display.split_once('.').expect("a decimal point").1;
        prop_assert_eq!(fraction.len(), 1, "{}", display);
        prop_assert!(fraction.chars().all(|digit| digit.is_ascii_digit()), "{display}");
    }

    #[test]
    fn a_displayed_score_never_moves_the_score_by_more_than_a_tenth(input in matchday()) {
        let score = score_matchday(&input).contributing();
        let displayed: f64 = score.display().parse().expect("a number");
        prop_assert!(
            (displayed - score.raw()).abs() <= 0.05 + 1e-9,
            "{} moved to {displayed}",
            score.raw()
        );
    }

    #[test]
    fn a_scored_matchday_never_leaves_the_finite_range(input in matchday()) {
        let score = score_matchday(&input).contributing();
        prop_assert!(score.raw().is_finite(), "{}", score.raw());
    }
}
