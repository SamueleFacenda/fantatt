//! The Turtle document a cost document states: one league and its starting
//! budget, the bounds and the tier orders every document carries, and one node
//! per player naming its rating, its active tier through a per-tier
//! competition, and the window and pool aggregates
//! (docs/24-cost-index.md §7).

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::cost::inputs::CostInput;

const DATA: &str = "https://fantatt.org/data";

/// The decimals a window fraction carries.
const FRACTION_DIGITS: usize = 6;

/// The decimals an average tier order carries.
const ORDER_DIGITS: usize = 1;

/// The document header, the bounds, and the tier order of every tier.
const PRELUDE: &str = "\
@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/cost/1.0.0#> .

<https://fantatt.org/data/cost/bounds> a r:CostBounds ;
  r:ratingFloor 1000 ; r:ratingCeiling 5000 ;
  r:tierFloor 1 ; r:tierCeiling 5 ;
  r:alternativesCeiling 10 ; r:rivalsCeiling 10 .

tt:B2 tt:tierOrder 1 . tt:C1 tt:tierOrder 2 . tt:C2 tt:tierOrder 3 .
tt:D1 tt:tierOrder 4 . tt:D2 tt:tierOrder 5 .
";

/// The document the `cost.index` entry point reads for one league: every input
/// of every player, priced inside the league's budget.
pub fn document(league_id: &str, inputs: &[CostInput], budget_major: f64) -> String {
    let mut text = String::from(PRELUDE);
    let _ = writeln!(
        text,
        "<{DATA}/league/{league_id}> a tt:League ; tt:startingBudget {budget_major} ."
    );
    for tier in used_tiers(inputs) {
        let _ = writeln!(
            text,
            "<{DATA}/competition/tier-{tier}> a tt:Competition ; tt:divisionTier tt:{tier} ."
        );
    }
    for input in inputs {
        let _ = writeln!(text, "{}", player(input, league_id));
    }
    text
}

/// The tiers the pool carries, so the document names a competition for each
/// and no other.
fn used_tiers(inputs: &[CostInput]) -> BTreeSet<&'static str> {
    inputs
        .iter()
        .map(|input| tier_name(input.tier_order))
        .collect()
}

/// The division name of a tier order.
fn tier_name(tier_order: i64) -> &'static str {
    match tier_order {
        1 => "B2",
        2 => "C1",
        3 => "C2",
        4 => "D1",
        _ => "D2",
    }
}

/// The URL of one player node the document names.
fn player_url(player_id: &str) -> String {
    format!("{DATA}/player/{player_id}")
}

/// The player id one player node URL names.
pub fn player_id_of(url: &str) -> Option<&str> {
    url.strip_prefix(&format!("{DATA}/player/"))
}

/// One player node: the rating, the active tier, the window and pool
/// aggregates, and the league it is priced inside.
fn player(input: &CostInput, league_id: &str) -> String {
    format!(
        "{} {} {} r:pricedIn <{DATA}/league/{league_id}> .",
        identity(input),
        window(input),
        pool_facts(input),
    )
}

/// The player's rating and its active tier.
fn identity(input: &CostInput) -> String {
    format!(
        "<{player}> a tt:Player ; tt:rating {rating} ; \
         tt:playsIn <{DATA}/competition/tier-{tier}> ;",
        player = player_url(&input.player_id),
        rating = input.rating,
        tier = tier_name(input.tier_order),
    )
}

/// The window aggregates.
fn window(input: &CostInput) -> String {
    format!(
        "r:recentWinRate {win_rate:.FRACTION_DIGITS$} ; \
         r:averageOpponentRating {opponent} ; \
         r:averageOpponentTierOrder {opponent_tier:.ORDER_DIGITS$} ;",
        win_rate = input.win_rate,
        opponent = input.average_opponent_rating,
        opponent_tier = input.average_opponent_tier_order,
    )
}

/// The availability and the pool aggregates.
fn pool_facts(input: &CostInput) -> String {
    format!(
        "r:availability {availability:.FRACTION_DIGITS$} ; \
         r:sameTierAlternatives {alternatives} ; \
         r:ownedRivalsAtTier {rivals} ;",
        availability = input.availability,
        alternatives = input.alternatives,
        rivals = input.rivals,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(player_id: &str) -> CostInput {
        CostInput {
            player_id: player_id.to_owned(),
            rating: 4070,
            tier_order: 2,
            win_rate: 0.6,
            average_opponent_rating: 4070,
            average_opponent_tier_order: 2.2,
            availability: 0.8,
            alternatives: 4,
            rivals: 2,
        }
    }

    #[test]
    fn the_document_states_every_input_and_the_budget() {
        let text = document("lg_1", &[input("plr_1")], 10000.0);
        assert!(text.contains("tt:startingBudget 10000"), "{text}");
        assert!(
            text.contains("tt:playsIn <https://fantatt.org/data/competition/tier-C1>"),
            "{text}"
        );
        assert!(text.contains("r:recentWinRate 0.600000"), "{text}");
        assert!(text.contains("r:averageOpponentRating 4070"), "{text}");
        assert!(text.contains("r:averageOpponentTierOrder 2.2"), "{text}");
        assert!(text.contains("r:ownedRivalsAtTier 2"), "{text}");
        assert!(
            text.contains("r:pricedIn <https://fantatt.org/data/league/lg_1>"),
            "{text}"
        );
    }

    #[test]
    fn one_tier_is_named_once_per_document() {
        let text = document("lg_1", &[input("plr_1"), input("plr_2")], 1000.0);
        assert_eq!(
            text.matches("competition/tier-C1>").count(),
            3,
            "one competition node and two players naming it: {text}"
        );
    }
}
