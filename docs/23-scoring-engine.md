# Scoring Engine

Status: active | Refines: [05-scoring-spec.md](05-scoring-spec.md) | Audience: development agents, client

## Purpose

`fantatt-scoring` computes the points one player's appearances earn in one
matchday. It is pure arithmetic over the facts the discovery read surface serves:
no I/O, no clock, no database, no network. It is the single implementation of the
scoring specification, and the reference the reasoning bundle's scoring rules
agree with: the parity suite runs the same inputs through both engines and
asserts they store the same four-decimal values (docs/04-reasoning-rules.md §9.1).

## Interface

Two entry points, both free functions taking one grouping struct:

```rust
pub fn score_appearance(input: &AppearanceScoreInput) -> Option<AppearanceScore>;
pub fn score_matchday(input: &MatchdayInput) -> MatchdayContribution;
```

`score_appearance` answers `None` when the player did not contest the appearance,
so an absence and a walkover contribute nothing rather than a zero.

### Inputs

```rust
pub struct AppearanceScoreInput {
    pub tier: DivisionTier,        // the player's active competition band
    pub kind: AppearanceKind,      // Singles or Doubles
    pub outcome: Outcome,          // Win or Loss
    pub played: bool,
    pub contestants: Contestants,  // both ratings and both genders
    pub conditions: AppearanceConditions, // away, comeback, decider
}

pub struct Contestants {
    pub player_rating: Option<i64>,
    pub opponent_rating: Option<i64>,
    pub player_gender: Option<Gender>,
    pub opponent_gender: Option<Gender>,
}

pub struct MatchdayInput {
    pub appearances: Vec<AppearanceScoreInput>,
    pub team_won: bool,
    pub date: Date,
    pub played_before: Vec<Date>,  // the matchdays the season already played
}
```

The engine consumes the flags the assert pipeline derives (`is_comeback`,
`is_decider`, `is_away`) and never re-derives them from a scoreline, so no set
score reaches it. The caller resolves the player's rating as of the matchday and
the tier of the player's active competition.

### Outputs

```rust
pub struct AppearanceScore { breakdown: AppearanceBreakdown } // points(), breakdown()

pub struct AppearanceBreakdown {
    pub base_points: Score,
    pub multipliers: Multipliers, // away, rating, comeback, decider
    pub points: Score,
}

pub struct MatchdayScore {
    pub appearances: Vec<AppearanceScore>,
    pub match_points: Score,
    pub team_win_bonus: Score,
    pub doublet_bonus: Score,     // total()
}

pub enum MatchdayContribution {
    Counted(MatchdayScore),
    Excluded(MatchdayScore),     // contributing() answers 0
}
```

`Score` is one unrounded `f64`. `StoredScore` is the same value as integer
ten-thousandths, serde-transparent, so a database column and a rule-engine
comparison both read the exact value.

## Behavior

### Singles and doubles

```
Points_singles = BasePoints × Mult_away × Mult_rating × Mult_comeback × Mult_decider
Points_doubles = (BasePoints × Mult_away × Mult_comeback) / 2
```

`BasePoints` is the win column of the player's band, or the loss column on a
loss: B2 15/3, C1 12/3, C2 10/2, D1 8/2, D2 6/1.

`Mult_rating` is the ratio `(adjusted opponent rating - player rating) / 400`
when that ratio is strictly above 1.0, and 1.0 otherwise. It applies to singles
only; a doubles appearance carries no rating multiplier, and its breakdown
records 1.0.

`Mult_away` 1.2, `Mult_comeback` 1.3, and `Mult_decider` 1.3 compose
multiplicatively. A decider multiplier applies to a singles appearance only.

### Losses

A lost appearance scores its base loss points with the away multiplier and, for
singles, the rating multiplier; a lost doubles appearance halves them. The
comeback and decider conditions cannot hold on a loss, so a loss carries 1.0 for
both whatever the flags say.

### Bonuses

Per matchday: +3 when the player's team won the tie, and +2 when the player won
exactly two singles in that matchday. The team bonus lands even for a player who
was absent; an absent player scores no match points.

### Missing facts

| Fact | Behaviour |
| --- | --- |
| Opposition gender unstated, or player gender unstated | No adjustment: the opponent's rating stands |
| Both stated, player male and opponent female | Opponent rating × 0.75 |
| Opponent rating absent | Rating multiplier 1.0 |
| Player rating absent | The provisional rating 2000 |
| Appearance not played | No points at all |

The adjustment needs both genders stated because the rule bundle's unadjusted
branch fires whenever the pair does not state both, and the Rust engine mirrors
it exactly (G2.2 parity).

### The year's opening week

The first matchday played in each calendar year contributes 0 to every
aggregation. The engine decides it from the matchday's own date and the dates
the season already played: a matchday is the first of its year when no earlier
date shares that calendar year. An excluded matchday still computes every
appearance, so a breakdown view can show what it would have scored.

### Rounding and summation order

No intermediate rounding: every multiplier and ratio stays an unrounded `f64`,
and the score rounds once — to four decimal places for storage and to one
decimal place for presentation, both half away from zero. A matchday's
appearance points add in ascending order, so the total is a function of the
appearances themselves rather than the order a caller lists them in; the
determinism suite asserts it.

## Configuration

None. Every multiplier is a constant of the crate.

## Dependencies

`fantatt-core` for `DivisionTier`, `Gender`, `AppearanceKind`, `Outcome`, and
`PROVISIONAL_RATING`; `serde` for the golden corpus and the wire forms; `time`
for the matchday date. Property tests use `proptest`.

## Tests

- Unit tests sit beside the code in `src/`.
- Golden cases: `tests/golden/*.json` carries one matchday each — every worked
  example of the scoring specification, the rating boundary at 5960 and 5970,
  the contextual multipliers, doubles, losses, absence, the year's opening week,
  every band's base points, the doublet threshold, a provisional player rating,
  and each unstated-gender combination. Unrounded values sit in a case as
  strings, which is the only form that carries the engine's exact `f64` rather
  than a neighbouring double a JSON number rounds to. `tests/scoring_golden.rs`
  scores every case and compares bit for bit.
- Determinism: `tests/rounding_determinism.rs` generates matchdays with proptest
  and asserts that the stored value and the display string never move with the
  appearance order, that storage keeps exactly four decimal places, that display
  keeps exactly one, and that no score leaves the finite range.
- Parity with the rule bundle: `tests/parity.rs` converts the golden cases the
  golden directory carries and the matchdays proptest generates into the
  open-world Turtle document the `scoring.matchday` entry point reads, decides
  each through the rules, re-checks the certificate of each derivation, and
  asserts the two engines store the same four-decimal values. Per appearance the
  stored points match exactly, because one appearance is one arithmetic step;
  the summed matchday total is compared with a tolerance of one ten-thousandth,
  because the rules sum appearance points as exact decimals while this engine
  accumulates f64, and a total landing exactly on a half-way ten-thousandth is
  the same real number accumulated in a different order. The exclusion the rules
  derive matches the week-one verdict and the contributing points follow it
  (docs/04-reasoning-rules.md §9.1).