# Player Cost Index

Normative reference for the player cost index. The cost model is a separate
model from FITET ranking points, and the formula lives in the `fantatt-core`
rule bundle: the `cost.index` entry point derives a player's price from the
facts the recompute job assembles, holding every value at the four-decimal
storage precision of docs/05-scoring-spec.md §9, so a cost-model change is
explicit and re-derivable.

## 1. Purpose

A league prices its players before its managers roster them. The cost index is
the salary estimate every player in every league carries: a versioned,
reproducible number derived from eight inputs, normalized to the league's
starting budget so a budget of 1000 and a budget of 10000 both produce
meaningful prices.

## 2. Inputs

| Input | Source | Direction | Read as |
| --- | --- | --- | --- |
| Base FITET ranking points | `fantatt.player_ratings`, latest `as_of` | higher rating → more expensive | `tt:rating` |
| League tier played | the player's active competition | higher tier → more expensive | `tt:playsIn/tt:divisionTier/tt:tierOrder` |
| Recent form | last 5 matchdays, share of played appearances won | improving form → more expensive | `r:recentWinRate` |
| Match difficulty | last 5 matchdays, average opponent rating | harder schedule → cheaper | `r:averageOpponentRating` |
| Schedule placement | last 5 matchdays, average opponent tier order | tougher weekly matchups → cheaper | `r:averageOpponentTierOrder` |
| Availability | last 5 matchdays, share of scheduled appearances played | unreliable → cheaper | `r:availability` |
| Depth | league pool players at the same tier, other than the player | few alternatives → expensive | `r:sameTierAlternatives` |
| League scarcity | players at that tier owned by rival squads (exclusive mode) | scarce → expensive | `r:ownedRivalsAtTier` |

A player with no asserted rating plays provisionally on 2000, the provisional
rating docs/05-scoring-spec.md §2.2 names. A player with no appearance carries
the entry tier D2 and an empty window: the neutral floors below.

The tier order of a division is the ontology's: B2 is 1, C1 is 2, C2 is 3, D1
is 4, D2 is 5. A higher tier is a lower order.

## 3. The cost model

### 3.1 Sub-index functions

Each input maps to a unit sub-index. The bounds are facts the input document
carries, one per ceiling the model names, so a changed bound is a changed
document rather than an edited rule.

| Sub-index | Function |
| --- | --- |
| `r:ratingIndex` | (rating − ratingFloor) / (ratingCeiling − ratingFloor) |
| `r:tierIndex` | (tierCeiling − order) / (tierCeiling − tierFloor) |
| `r:difficultyIndex` | (ratingCeiling − averageOpponentRating) / (ratingCeiling − ratingFloor) |
| `r:scheduleIndex` | (averageOpponentTierOrder − tierFloor) / (tierCeiling − tierFloor) |
| `r:depthIndex` | (alternativesCeiling − sameTierAlternatives) / alternativesCeiling |
| `r:scarcityIndex` | ownedRivalsAtTier / rivalsCeiling |

Recent form and availability need no transformation: the share the window
states is the sub-index.

| Bound | Value | Names |
| --- | --- | --- |
| `r:ratingFloor` | 1000 | the provisional band opens here |
| `r:ratingCeiling` | 5000 | the top of the FITET rating range |
| `r:tierFloor` | 1 | B2 |
| `r:tierCeiling` | 5 | D2 |
| `r:alternativesCeiling` | 10 | a tier with ten alternatives is never scarce |
| `r:rivalsCeiling` | 10 | ten rivals at a tier saturate scarcity |

The directions follow the table in §2: the rating and tier sub-indices rise
with strength, the difficulty and schedule sub-indices fall as the opposition
hardens, and depth and scarcity fall as the player's tier fills.

### 3.2 Weights

| Input | Weight |
| --- | --- |
| Rating | 0.25 |
| Tier | 0.15 |
| Form | 0.10 |
| Difficulty | 0.10 |
| Schedule | 0.05 |
| Availability | 0.10 |
| Depth | 0.10 |
| Scarcity | 0.15 |

The weights sum to 1, so the composite index is a unit fraction.

### 3.3 Composite and price

```
composite = Σ weight_i × subIndex_i
cost      = startingBudget × composite
```

The price is the share of the league's starting budget the composite names: the
most expensive profile costs the whole budget, the cheapest profile costs
nothing. Whether a squad's total stays inside the budget is a roster concern
(the roster validator, not the cost model), so the cost model keeps one number
per player and lets later goals cap what a squad may spend.

## 4. Rounding and precision

The policy of docs/05-scoring-spec.md §9 applies unchanged: internal
computation carries no intermediate rounding, storage keeps four decimals,
presentation shows one, and rounding breaks a half away from zero. The rules
compute in double precision — a division that divides exactly in decimal
arithmetic may render the nearest double's digits — and scale the price by
10000 through `math:rounded` at storage, exactly where the scoring rules round,
so the stored cost is the ten-thousandths of the price
(`cost 5726.25` → `costStored 57262500`).

The recompute job's assembly rounds before the rules see a number: the window's
fractions to six decimals, the average opponent rating to an integer, and the
average opponent tier order to one decimal, each half away from zero. The
rounded inputs are what the document states, so two assemblies of the same rows
state the same document.

## 5. Worked example

A player rated 4070, active in a C1 competition, over a window of five
matchdays: three won of five played appearances, an average opponent rating of
4070, an average opponent tier order of 2.2, four appearances played of five
scheduled, four other pool players at the same tier, and two rival-owned
players at that tier. The league's starting budget is 10000.

| Sub-index | Arithmetic | Value |
| --- | --- | --- |
| `r:ratingIndex` | (4070 − 1000) / 4000 | 0.7675 |
| `r:tierIndex` | (5 − 2) / 4 | 0.75 |
| `r:difficultyIndex` | (5000 − 4070) / 4000 | 0.2325 |
| `r:scheduleIndex` | (2.2 − 1) / 4 | 0.3 |
| `r:depthIndex` | (10 − 4) / 10 | 0.6 |
| `r:scarcityIndex` | 2 / 10 | 0.2 |
| form | win rate | 0.6 |
| availability | played rate | 0.8 |

```
composite = 0.25×0.7675 + 0.15×0.75 + 0.10×0.6 + 0.10×0.2325
          + 0.05×0.3 + 0.10×0.8 + 0.10×0.6 + 0.15×0.2
          = 0.572625
cost      = 10000 × 0.572625 = 5726.25
```

The stored cost is 57262500 ten-thousandths; a display rounds to 5726.3. The
golden case at `rules/fantatt-core/1.0.0/tests/golden/cost.index/` is this
example, and `just rules` decides it.

## 6. Determinism and versioning

Evaluation is pure: the same document and the same rules derive the same
composite, price, and stored value, with no clock, no I/O, and no randomness
inside the rules. The rules hold every weight and every bound as data, so a
cost-model change is a bundle change: an edited rule file or manifest addresses
a new `rulesetVersion`, and every published index names the version that
produced it (docs/04-reasoning-rules.md §3). The recompute job is idempotent:
the same inputs publish the same rows, with the same four-decimal values and
the same ruleset version, however often it runs.

## 7. The recompute job

`fantatt-jobs` publishes the index. A `recompute.cost` job reads one league and
rewrites its published prices:

1. The league row: its starting budget in major units (`budget_minor / 100`)
   and its ownership mode.
2. Every player of the league's pool: the latest rating, the tier of the active
   competition, and the window aggregates of §2. The window is the player's
   last five matchdays with appearances, ordered by scheduled date; a matchday
   without a date sorts last; an opponent rating the source does not state is
   skipped by the difficulty average, and an empty window carries the neutral
   floors (win rate 0, availability 0, average opponent rating 1000, average
   opponent tier order 1).
3. The pool's depth: the count of pool players sharing the player's tier, other
   than the player. The league's scarcity: the distinct players rival squads
   own at the tier, other than the priced player, counted only in exclusive
   leagues, where ownership is exclusive; a shared league carries zero rivals.
4. The assembled document, decided by the `cost.index` entry point with its
   certificate re-checked, and one `fantatt.cost_index` row per player: the
   derived `r:costStored`, the bundle's ruleset version, and the derivation
   commit.

The job publishes one row per player per league — the addressed row is derived
from the pair — so a recompute replaces what it published rather than forking
history, and the row names the ruleset version and the derivation commit that
produced it. Until memberships exist, the league's pool is every player the
read model carries; the membership-scoped pool arrives with the leagues goal
without changing the model.