# Reasoning Rules: Game Logic as Verifiable Rules

Game logic is not hand-written `if` statements in a service. It is a **rule
bundle**: a content-addressed, versioned set of rules that the reasoning engine
evaluates against the knowledge graph. Every score, every rejected bid, every
locked roster is the product of a rule evaluation that can be re-run and
independently checked.

## 1. Principles

| Principle | Consequence |
| --- | --- |
| Rules are data, not code | A ruleset is a file, versioned, diffable, reviewable in a PR. |
| Rules are content-addressed | `rulesetVersion` = hash of the rule bundle. A score records which bundle produced it. |
| Evaluation is pure | Same graph + same rules = same result. No clock, no I/O, no randomness inside rules. |
| Every decision carries a trace | A rejection returns the offending rule and the facts it read. |
| Proofs are checkable | Critical decisions (auction close, roster accept, matchday settle) emit a proof a third party can verify offline. |
| Contract | Rules may only fail *validation*; they never silently repair data. |

## 2. Rule languages and toolchain (verified versions)

| Concern | Tool | Version | Role |
| --- | --- | --- | --- |
| RDF store | `oxigraph` | 0.5.13 (2026-10-22) | SPARQL 1.1 query/update, atomic writes |
| Shape validation | `shacl` + `rudof_rdf` | 0.3.42 (2026-11-24) | SHACL validation of asserted facts on the native in-memory engine (docs/adr/0012) |
| Closure | `reasonable` | 0.5.0-a1 / 0.4.4 | RDFS + OWL 2 RL materialisation |
| Rules + proofs | `eyeron` | 0.9.3 (2026-11-28) | N3 rules with **checkable proof certificates** |
| Rule language (authored) | N3 / SPARQL CONSTRUCT | — | Declarative, reviewable |

**Decision:** three rule engines, one store. Oxigraph holds the graph and answers
SPARQL; N3 rules in eyeron express game logic and emit proofs; SHACL shapes in
the `shacl` crate guard data integrity on ingest. Rejected: `crepe` (rules fixed
at compile time — cannot be authored at runtime), `oxirs-rule` (pre-1.0, 3
breaking releases in 7 months), TypeDB 3.x (replaced inference with explicit
functions), TerminusDB (no SPARQL, Prolog core, no Rust embedding), Jena/Fuseki
(JVM), CozoDB and differential-datalog (both dormant).

## 3. Rule bundle format

```
rules/<rulesetName>/<semver>/
  manifest.toml        # name, version, provenance, entry points, artifacts
  ontology/*.ttl       # vocabulary
  shapes/*.ttl         # SHACL shapes the vocabulary satisfies
  rules/*.n3           # game logic
  queries/*.rq         # SPARQL derivations and reports
  tests/               # golden graph in, expected facts/proofs out
```

```toml
# manifest.toml
name = "fantatt-core"
version = "1.4.0"
entrypoints = ["roster.validate", "scoring.matchday", "cost.index", "auction.bid", "settle.standings"]
artifacts = ["shapes"]
requires = ["tt-ontology@1.0.0"]
evidence = { source = "git", commit = "…", spec = "docs/05-scoring-spec.md §3" }
```

A bundle either calls entry points or carries an artifact kind, and the manifest
says which: `tt-ontology` declares `artifacts = ["shapes"]` and no entry point,
because it holds the shared vocabulary and the SHACL shapes the assert pipeline
validates every document against (docs/03-knowledge-graph.md §3 and §6). A
manifest that declares neither, or an artifact kind the layout does not know, is
refused, as is a declared artifact the bundle does not carry.

`rulesetVersion` is the SHA-256 of the concatenation of the manifest and every
rule file. Changing one constant creates a new ruleset and forces a recompute of
every score derived from the old one.

An entry point names its rule file and its golden case: `roster.validate` reads
`rules/roster.validate.n3` and is tested by `tests/golden/roster.validate/`
(`input.ttl`, `expected.ttl`, `expected.proof`). The loader refuses a bundle
whose manifest disagrees with its directory, whose entry point has no rule file
or no golden case, or that carries a file the layout does not declare.

The digest covers the manifest bytes followed by every file the bundle carries,
in sorted relative-path order, each contribution prefixed with its name length
and its byte length so no two different file sets can hash alike. `just rules`
loads every committed bundle and prints the version each one addresses.

### 3.1 Shape conformance

A shapes bundle proves its constraints through conformance golden cases beside
its files: `tests/golden/<case>/input.ttl` is a document and
`expected.violations` is one line per violation the shapes must report for it,
each line naming the constraint component, the focus node, the property path,
and the offending value (`-` where the slot is absent). `just shapes` compiles
the shapes and validates every case: a case that answers exactly what it
records passes, an edited shape or an edited expectation fails the gate, and a
case with an empty expectation is a document the shapes must accept in full.
The `tt-ontology` bundle ships the valid document case, one case per constraint
family the shapes enforce, and the shapes the assert pipeline runs.

## 4. Core rule set

### 4.1 Roster validity

```n3
@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/roster/1.4.0#> .
@prefix math: <http://www.w3.org/2000/10/swap/math#> .

# INV-2: squad size is fixed
r:squadSize a r:Rule ;
  r:when {
    ?squad a tt:Squad .
    { SELECT ?squad (COUNT(?slot) AS ?n) WHERE { ?squad tt:hasSlot ?slot } GROUP BY ?squad }
  } ;
  r:assert { ?squad r:squadSlotCount ?n } ;
  r:check  { ?n = 15 } ;
  r:violation r:E_RosterSize .

# INV-3: tier match between slot and player's active division
r:slotTierMatchesPlayer a r:Rule ;
  r:when {
    ?slot tt:slotPlayer ?player ; tt:slotTier ?tier .
    ?player tt:playsIn/tt:divisionTier ?tier .
  } ;
  r:assert { ?slot r:eligible true } ;
  r:check  { ?slot r:eligible true } ;
  r:violation r:E_IneligiblePlayer .

# INV-6: no duplicate player in a squad
r:noDuplicatePlayer a r:Rule ;
  r:when {
    { SELECT ?squad ?player (COUNT(?slot) AS ?n) WHERE {
        ?squad tt:hasSlot ?slot . ?slot tt:slotPlayer ?player .
      } GROUP BY ?squad ?player }
  } ;
  r:check  { ?n = 1 } ;
  r:violation r:E_DuplicatePlayer .

# INV-4: exclusivity in exclusive ownership mode
r:noSharedPlayerInExclusiveLeague a r:Rule ;
  r:when {
    ?league tt:ownershipMode tt:Exclusive .
    { SELECT ?league ?player (COUNT(?squad) AS ?n) WHERE {
        ?league tt:hasSquad ?squad . ?squad tt:hasSlot ?slot . ?slot tt:slotPlayer ?player .
      } GROUP BY ?league ?player }
  } ;
  r:check  { ?n <= 1 } ;
  r:violation r:E_SharedPlayerNotAllowed .
```

### 4.2 Starter and bench structure

```n3
# per tier: exactly 2 starters and 1 bench (INV-2 decomposition)
r:starterCountPerTier a r:Rule ;
  r:when {
    ?squad tt:hasSlot ?slot . ?slot tt:slotTier ?tier ; tt:slotKind tt:Starter .
    { SELECT ?squad ?tier (COUNT(?s) AS ?n) WHERE {
        ?squad tt:hasSlot ?s . ?s tt:slotTier ?tier ; tt:slotKind tt:Starter .
      } GROUP BY ?squad ?tier }
  } ;
  r:check  { ?n = 2 } ;
  r:violation r:E_StarterCount .
```

### 4.3 Substitution (INV-9 and the bench rule)

```n3
# a bench player replaces an absent starter only within its own tier
r:benchSubstitution a r:Rule ;
  r:when {
    ?squad tt:month ?month .
    ?slot a tt:SquadSlot ; tt:slotKind tt:Starter ; tt:slotTier ?tier ;
          tt:slotPlayer ?starter ; tt:inSquad ?squad .
    ?bench a tt:SquadSlot ; tt:slotKind tt:Bench ; tt:slotTier ?tier ;
           tt:slotPlayer ?benchPlayer ; tt:inSquad ?squad .
    ?md a tt:Matchday ; tt:month ?month .
    # starter did not appear in this matchday
    { SELECT ?md WHERE {
        ?md a tt:Matchday .
        FILTER NOT EXISTS { ?md tt:hasAppearance ?a . ?a tt:player ?starter ; tt:played true . }
      } }
  } ;
  r:assert { ?squad r:substitutedSlot ?bench ; r:reason r:AbsentStarter ; r:tier ?tier } ;
  r:check  { ?bench tt:slotTier ?tier } ;      # same tier, enforced by the join itself
  r:violation r:E_BenchTierMismatch .
```

The tier equality is a **structural** guarantee of the join, not a check that can
pass by luck. That is the point of encoding it as a rule: the impossible state is
unrepresentable rather than validated.

### 4.4 Gender-adjusted rating (3.2 A)

```n3
r:adjustedOpponentRating a r:Rule ;
  r:when {
    ?app tt:player ?player ; tt:opponent ?opp .
    ?player tt:gender tt:Male .
    ?opp tt:gender tt:Female .
    ?opp tt:rating ?base .
  } ;
  r:assert { ?app tt:opponentRatingAdjusted (base * 0.75) } .

r:unadjustedOpponentRating a r:Rule ;
  r:when {
    ?app tt:player ?player ; tt:opponent ?opp .
    { FILTER NOT EXISTS { ?player tt:gender tt:Male . ?opp tt:gender tt:Female . } }
    ?opp tt:rating ?base .
  } ;
  r:assert { ?app tt:opponentRatingAdjusted ?base } .
```

### 4.5 Rating multiplier (3.2)

```n3
r:ratingMultiplier a r:Rule ;
  r:when {
    ?app a tt:PlayerAppearance ; tt:appearanceKind tt:Singles ;
         tt:player ?player ; tt:opponentRatingAdjusted ?adj .
    ?player tt:rating ?own .
    ?adj - ?own = (diff) .
    ?diff / 400 = (ratio) .
  } ;
  r:assert { ?app tt:ratingRatio ?ratio ;
             r:multiplier (if(ratio > 1.0, ratio, 1.0)) } .

# doubles exempt from rating multiplier: r:assertMultiplier 1.0 (default, no rule needed)
```

The 0.75 gender adjustment applies to the **opponent** when the player is male and
the opponent female, per the spec's example (`4425 = 5900 * 0.75`). Both genders
must be stated: an unstated gender on either side resolves to the unadjusted
branch, which is what the `FILTER NOT EXISTS` guard of `r:unadjustedOpponentRating`
decides. The reverse case (female player vs male opponent) is not adjusted, per the
spec text. The player joins through the appearance (`tt:player`) in both branches,
so the pair the rule decides is the appearance's own pair rather than any pairing
the document carries.

### 4.6 Matchday scoring (§3–§6 of the scoring spec)

`scoring.matchday` scores one player's matchday end to end. It reads an
open-world document — an appearance carries what the source states and nothing
more — and derives the facts `queries/matchday-breakdown.rq` reports:

| Rule | Derives |
| --- | --- |
| `r:adjustedOpponentRating`, `r:unadjustedOpponentRating`, `r:ratingMultiplier` | `tt:opponentRatingAdjusted`, `tt:ratingRatio`, `r:multiplier` (§4.4–§4.5) |
| `r:floorMultiplier` | the floor `r:multiplier` for a singles appearance whose source names no opponent rating |
| `r:basePointsB2Win` … `r:basePointsD2Loss` | `r:basePoints`, ten rules — one per band and outcome, the tier read from the appearance's competition |
| `r:awayMultiplier` / `r:homeMultiplier`, `r:comebackMultiplier` / `r:quietComebackMultiplier`, `r:deciderMultiplier` / `r:quietDeciderMultiplier` | the contextual `r:awayMultiplier`, `r:comebackMultiplier`, `r:deciderMultiplier`, each a positive rule and a default rule guarded by `FILTER NOT EXISTS` |
| `r:singlesPoints`, `r:doublesPoints` | `r:points`, the composed appearance points |
| `r:pointsStored` | `r:pointsStored`, the four-decimal storage value |
| `r:teamWinBonus` / `r:noTeamWinBonus`, `r:teamWinBonusStored` | the team victory bonus for the matchday |
| `r:doubletBonus`, `r:doubletBonusStored` | the individual doublet bonus |
| `r:matchdayPoints`, `r:matchdayPointsStored` | the summed matchday points and their stored value |
| `r:yearOpeningMatchday` | `r:excluded true` on the year's opening matchday |

The tier joins through the appearance — `?app tt:inCompetition/tt:divisionTier
?tier` — because the competition an appearance was contested in is a property of
that appearance, and the shapes stay open on which properties a node carries. The
multipliers compose in the order the spec spells them, one infix assignment per
step, so a chained rule holds the same value the engine's f64 chain holds:

```n3
r:singlesPoints a rule:Rule ;
  r:when {
    ?app tt:played true ; tt:appearanceKind tt:Singles ;
         r:basePoints ?base ; r:awayMultiplier ?away ; r:multiplier ?rating ;
         r:comebackMultiplier ?comeback ; r:deciderMultiplier ?decider .
    ?base * ?away = (step1) .
    ?step1 * ?rating = (step2) .
    ?step2 * ?comeback = (step3) .
    ?step3 * ?decider = (points) .
  } ;
  r:assert { ?app r:points ?points } .
```

Storage rounds where the spec rounds it — the scaled value through
`math:rounded`, which breaks a half away from zero exactly where a non-negative
score is stored:

```n3
r:pointsStored a rule:Rule ;
  r:when {
    ?app r:points ?points .
    ?points * 10000 = (scaled) .
    ?scaled math:rounded ?stored .
  } ;
  r:assert { ?app r:pointsStored ?stored } .
```

The bonuses aggregate. The doublet counts the singles wins of the matchday and
expresses the threshold in the `SELECT` itself, so one rule derives the value
every player carries — including the zero a matchday without a doublet reports:

```n3
r:doubletBonus a rule:Rule ;
  r:when {
    { SELECT ?md (COUNT(DISTINCT ?win) AS ?n) (IF(COUNT(DISTINCT ?win) = 2, 2.0, 0.0) AS ?bonus) WHERE {
        ?md a tt:Matchday .
        OPTIONAL { ?win tt:matchday ?md ; tt:appearanceKind tt:Singles ;
                   tt:outcome tt:Win ; tt:played true . }
      } GROUP BY ?md }
  } ;
  r:assert { ?md r:doubletBonus ?bonus } .
```

The matchday points sum with `COALESCE(SUM(?points), 0)`, because a SPARQL
aggregate over a matchday whose appearances scored nothing answers an unbound
`SUM` where the engine reports zero. The team victory flag sits on the typed
matchday node and every aggregate keys off that node, so a matchday the player
contested nothing in still scores its bonuses.

The year's opening week reaches for a fact a pattern cannot name: "no earlier
date inside the same calendar year". The rule therefore authors its whole
question as a SPARQL `SELECT`, where `FILTER NOT EXISTS` and `YEAR()` are
available, and the earlier dates of the calendar arrive as untyped dated nodes:

```n3
r:yearOpeningMatchday a rule:Rule ;
  r:when {
    { SELECT ?md WHERE {
        ?md a tt:Matchday ; tt:scheduledDate ?day .
        FILTER NOT EXISTS {
          ?earlier tt:scheduledDate ?before .
          FILTER(?before < ?day && YEAR(?before) = YEAR(?day))
        }
      } }
  } ;
  r:assert { ?md r:excluded true } .
```

### 4.7 Player cost index

`cost.index` prices one player inside one league. It reads the facts the
recompute job assembles — the rating, the active tier, the window aggregates,
the pool counts, and the bounds the document carries — and derives the facts of
docs/24-cost-index.md:

| Rule | Derives |
| --- | --- |
| `r:ratingIndex` | the rating sub-index, the rating band the bounds name |
| `r:tierIndex` | the tier sub-index, the tier read through `tt:playsIn/tt:divisionTier/tt:tierOrder` |
| `r:difficultyIndex` | the difficulty sub-index, inverted so harder opposition prices cheaper |
| `r:scheduleIndex` | the schedule sub-index, from the average opponent tier order |
| `r:depthIndex` | the depth sub-index, inverted so a thin bench prices dear |
| `r:scarcityIndex` | the scarcity sub-index, the rival-owned share of the ceiling |
| `r:compositeCost` | the weighted composite, the price, and the four-decimal stored cost |

The bounds are document facts (`r:ratingFloor`, `r:ratingCeiling`, `r:tierFloor`,
`r:tierCeiling`, `r:alternativesCeiling`, `r:rivalsCeiling`), so a changed bound
is a changed document. The weights and the composition are the rules' own
constants. Each sub-index is one subtraction and one division over the bounds,
and the composite chains one infix assignment per step — the weights, the sum,
the price, and the scaled value rounded through `math:rounded` at storage:

```n3
r:compositeCost a rule:Rule ;
  r:when {
    ?p r:pricedIn ?league ; r:ratingIndex ?ratingIndex ; r:tierIndex ?tierIndex ;
       r:recentWinRate ?winRate ; r:difficultyIndex ?difficultyIndex ;
       r:scheduleIndex ?scheduleIndex ; r:availability ?availability ;
       r:depthIndex ?depthIndex ; r:scarcityIndex ?scarcityIndex .
    ?league tt:startingBudget ?budget .
    ?ratingIndex * 0.25 = (w1) .
    ?tierIndex * 0.15 = (w2) .
    ?winRate * 0.10 = (w3) .
    ?difficultyIndex * 0.10 = (w4) .
    ?scheduleIndex * 0.05 = (w5) .
    ?availability * 0.10 = (w6) .
    ?depthIndex * 0.10 = (w7) .
    ?scarcityIndex * 0.15 = (w8) .
    ?w1 + ?w2 = (s1) .
    ?s1 + ?w3 = (s2) .
    ?s2 + ?w4 = (s3) .
    ?s3 + ?w5 = (s4) .
    ?s4 + ?w6 = (s5) .
    ?s5 + ?w7 = (s6) .
    ?s6 + ?w8 = (composite) .
    ?composite * ?budget = (cost) .
    ?cost * 10000 = (scaled) .
    ?scaled math:rounded ?stored .
  } ;
  r:assert { ?p r:composite ?composite ; r:cost ?cost ; r:costStored ?stored } .
```

An inverted sub-index subtracts inside the bounds rather than negating after:
`(tierCeiling - order) / (tierCeiling - tierFloor)`. The valuation carries no
check and reports no violation — a cost index derives, it does not validate —
and the derivation is pure, so the recompute job republishes the same stored
value from the same inputs and names the ruleset version of every published row
(docs/24-cost-index.md §6 and §7).

## 5. Auction rules (strict concurrency)

```n3
# INV-11: an offer wins only if it is the current highest and the window is open
r:bidValidity a r:Rule ;
  r:when {
    ?lot a tt:Lot ; tt:status tt:Open .
    ?bid a tt:Bid ; tt:lot ?lot ; tt:amount ?amount ;
         tt:placedAt ?at ; tt:manager ?m .
    { SELECT ?lot (MAX(?a) AS ?best) WHERE { ?b tt:lot ?lot ; tt:amount ?a } GROUP BY ?lot }
  } ;
  r:check  { ?amount = ?best } ;
  r:violation r:E_Outbid .

# INV-12: budget never exceeded
r:budgetCeiling a r:Rule ;
  r:when {
    ?m tt:inLeague ?league ; tt:budget ?b ; tt:committed ?c .
    ?bid tt:manager ?m ; tt:amount ?a .
  } ;
  r:check  { ?c + ?a <= ?b } ;
  r:violation r:E_BudgetExceeded .

# INV: exclusivity of the winner
r:exclusiveOwnershipBid a r:Rule ;
  r:when {
    ?league tt:ownershipMode tt:Exclusive .
    ?lot tt:inLeague ?league ; tt:player ?p .
    { SELECT ?league ?p (COUNT(?squad) AS ?n) WHERE {
        ?league tt:hasSquad ?squad . ?squad tt:hasSlot ?slot . ?slot tt:slotPlayer ?p .
      } GROUP BY ?league ?p }
  } ;
  r:check  { ?n = 0 } ;
  r:violation r:E_AlreadyOwned .
```

## 6. Proof certificates (auditability)

Critical decisions emit a proof that can be re-checked in a separate process,
which is what makes auction results defensible:

```
eyeron --check-proof rules/auction/1.4.0.n3 \
       --input data/league-7/bid-9931.n3 \
       --proof  out/bid-9931.proof
```

The certificate records every rule fired, the facts it read, and the resolution
step. To dispute a bid, an operator re-runs the check on the archived graph
snapshot; the verdict is `checked`, `checked with obligations`, or `invalid`.

```mermaid
sequenceDiagram
    participant API
    participant R as Reasoning
    participant P as Proof Store
    participant A as Auditor
    API->>R: evaluate(bid, snapshot, ruleset 1.4.0)
    R-->>API: verdict + proof
    API->>P: store proof (content-addressed)
    Note over A: days later, a manager disputes
    A->>P: fetch proof + snapshot
    A->>R: check-proof (fresh process)
    R-->>A: checked | invalid + named condition
```

## 7. Materialisation pipeline

Derived facts are written back into named graphs, one graph per derivation commit:

| Graph | Contents |
| --- | --- |
| `data:league/<id>/derived/<commitId>` | Slot eligibility, substitutions, scores |
| `data:matchday/<id>/derived/<commitId>` | Matchday completeness, team wins, doublets |
| `data:standings/<season>/<commitId>` | Month and season standings snapshots |

Rules are re-run head-to-head on snapshot isolation: a derivation commit reads one
snapshot and writes one graph. This makes recomputation deterministic and a rules
update a single traversal, not a migration.

## 8. Failure policy

| Failure | Behaviour |
| --- | --- |
| Roster invalid | 422 with rule traces: `[{rule, violation, players}]` |
| Bid invalid | 422 with rule trace; zero triples written |
| Ingest fact fails SHACL | Quarantined, reported to the admin; never silently accepted |
| Rule evaluation times out | Derivation aborts, previous graph remains authoritative, alert fires |
| Proof check fails | Decision reversed, incident opened, admin notified |

## 9. Rule test contract

For each rule: a **positive case**, a **negative case per violation**, and a
**boundary case**. Tests are golden-file: input graph, rule bundle, expected
derived graph, expected proof. This is the mechanism that guarantees the spec in
`05-scoring-spec.md` §8 stays true forever. A committed bundle carries one
golden case per entry point, and the engine decides every one of them.

The engine evaluates each golden case and `just rules` compares what it decided
against the case's documents, so an edited rule fails the gate instead of
quietly changing what a verdict means:

- `expected.ttl` holds the facts the case's derivation produces, compared as
  quad sets with numeric literals compared by value.
- `expected.proof` holds the verdict (`checked` or `invalid`), the rules that
  fired, and the violation codes a failing case reports. A rule fires when it
  took part in the evaluation: the bindings the bridge materialised for an
  aggregate rule, the facts a rule the program derived.
- the engine's certificate is re-checked, by eyeron's own checker, against the
  program that produced it, so a verdict without its proof fails the run.

The bodies an entry point authors split across the two engines that read them:
the pattern a rule reads (`when`) and the condition it must satisfy (`check`)
are SPARQL, evaluated by the embedded Oxigraph store, and the arithmetic a rule
derives (`assert`) is N3, evaluated by eyeron with the proof certificate
attached. An aggregate rule — one whose `when` body carries a `SELECT` — reads
its bindings as evidence facts the bridge materialises, one blank node per row
under the rule's own namespace, and its assertion holds for the bindings its
check passes. A pattern-shaped check is a closed-world question: the violation
fires when the entity the rule judges exists while the pattern does not hold for
it. Facts one rule derives are visible to the next rule's bridge, so a chained
aggregation — a matchday score into a month total into a season total — settles
in one evaluation. The engine hands the certificate back untouched so a
separate process can re-check it, and the verdict, the rules that fired, and the
violations travel with it as the rule traces §8 reports.

### 9.1 Scoring parity: the rules and the engine agree

An entry point that computes rather than validates is only trustworthy when a
second implementation decides the same values, so `scoring.matchday` is decided
against the Rust engine of `fantatt-scoring` on identical inputs
(docs/23-scoring-engine.md §Tests). The suite at
`crates/fantatt-scoring/tests/parity.rs` converts each case to the open-world
Turtle document the rules read, decides it through the entry point, re-checks the
certificate of each derivation, and asserts:

- every appearance's `r:pointsStored` equals the engine's stored points for the
  same appearance, exactly — one appearance is one arithmetic step, so the two
  hold the same value;
- the bonuses and the matchday's stored points equal the engine's, with a
  tolerance of one ten-thousandth on the summed total, because the rules sum
  appearance points as exact decimals while the engine accumulates f64: a
  matchday total landing exactly on a half-way ten-thousandth is the same real
  number accumulated in a different order, and a one-unit difference never
  moves a displayed tenth;
- the exclusion the rules derive equals the engine's week-one verdict, and the
  points a matchday contributes follow it.

The golden set covers every recorded boundary case and the generated set covers
the combinations a case does not name — unstated ratings, unstated genders, and
a matchday nothing was contested in.
