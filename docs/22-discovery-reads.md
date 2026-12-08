# Discovery read APIs

Status: active | Implements: G1.12 of [18-execution-roadmap.md](18-execution-roadmap.md) | Audience: development agents, client

The discovery surface is the first read API: competitions, matchdays, and
players as the `/api/v1` clients browse them. It reads the read tables the
seed fills from the recorded fixtures, so a client walks a real matchday —
societies, ties, players, and the scoring inputs — with no portal access.

## 1. Endpoints

`GET /api/v1` (every one declares the `public` capability, so anonymous
callers browse; the rate limiter budgets `players?search=` at 60/min and the
other reads at 300/min):

| Endpoint | Notes |
| --- | --- |
| `/api/v1/competitions` | Filters: `region`, `division_tier`, `season_year`, `gender_band`, `kind`; `?limit=&cursor=`, `Link` header |
| `/api/v1/competitions/{id}` | The competition and every matchday it holds |
| `/api/v1/competitions/{id}/matchdays` | The matchdays, in calendar order, paginated |
| `/api/v1/matchdays/{id}` | The matchday, its ties, and the appearances each tie holds |
| `/api/v1/players` | Case-insensitive name search (`?search=`), paginated |
| `/api/v1/players/{id}` | The player, the rating a classification stated, and the recent appearances |
| `/api/v1/players/{id}/appearances` | Every appearance the player holds, most recent first, paginated |

The response shapes are the OpenAPI components served at `/openapi.json`;
the snapshot under `crates/fantatt-api/openapi.json` is the checked-in
contract — a response-shape change without a version bump fails the snapshot
test.

## 2. Pagination

`?limit=` is an integer 1..=100 (the default is 50). `?cursor=` is the opaque
value `next_cursor` answers with: the last row's sort keys, base64url-encoded
JSON, validated before a query runs. Each list keeps a stable ordering with a
unique tiebreaker (competitions by season, name, id; matchdays by number;
players by full name; appearances by creation time, then id), so a walk
serves every row once and loses none. A limit or cursor outside the grammar
answers 400 problem+json with `E_LimitInvalid` or `E_CursorInvalid`; a filter
value outside the declared set answers `E_FilterInvalid` naming the column.
The `Link` header of a non-final page carries the same path and filters with
the next cursor, so a followed link keeps the caller's own search.

An unknown competition, matchday, or player answers 404 problem+json with
`resource-not-found`.

## 3. The seed

`fantatt-jobs::discovery::seed` writes one derived matchday into the read
tables in one transaction: the competition, its two societies, the players its
ties name, the matchday, its ties, and one appearance per player per side.
Every row is addressed by a deterministic id derived from the content it
names, so re-recording a page upserts one row set instead of forking its
history. The examples in `crates/fantatt-jobs/examples/seed_discovery.rs` run
the recorded fixture tree into the database named by `DATABASE_URL`; `just
discovery-demo` seeds and walks the surface against a running API.

### Derivations, and the absences the seed carries

The seed derives only what the recorded surfaces state; nothing is invented.
Where a schema column cannot stay empty and no surface states the value, the
seed carries a documented default:

- `competitions.region` is `FITET` where no recorded regional menu names the
  championship (the recorded set opens CAM=201 and CAM=202 through their
  referti only); `division_tier` is `C1` and `gender_band` is `MIXED` for the
  same reason. The assert path fills these from the championship surfaces
  when it writes the ledger (G2.x).
- `ties.format` is `SWAYTHLING`, the format the recorded referti print.
- `players.gender` is the value a recorded ranking section or athlete sheet
  states; a player no recorded surface states a gender for carries `NULL`
  (migration 202612070001_player_gender_nullable), never a guess.
- `appearances.opponent_rating` is `NULL` — no recorded referto states the
  opposing player's rating.
- `appearances.is_decider` fires for the referto's last tie when the calendar
  states a one-set team score over exactly the ties the referto kept;
  `is_comeback` for a tie won after its opening set was lost; `is_away` for
  the visiting society; `is_team_win` for the side the calendar's team score
  gives the match. A leg the calendar does not score claims no team win and
  no decider.
- `matchdays.status` reads as `SCHEDULED` when the referto kept no tie,
  `COMPLETE` when the calendar scores it, `PARTIAL` otherwise.

Player identities follow `fantatt-core`'s name normalisation and the FITET
person id where a surface names one; a player only a referto names is
addressed by the normalised name, where homonyms merge into one identity until
the reconciliation engine (G1.6) resolves them.

## 4. The scoring breakdown

Every appearance the reads serve carries the inputs the scoring engine
consumes — `kind`, `sets`, `sets_won`/`sets_lost`, `outcome`, `is_away`, the
five flags, and `opponent_rating` (null where the source is silent) — plus a
rule citation naming the spec step (`docs/05-scoring-spec.md` §8) and the
content address (`rulesetVersion`) of the `fantatt-core` bundle that decides
them, read once per process from the committed rules directory.

`score` answers `null`. The engine (G2.1) computes the points; until it runs,
the read surface serves the inputs and the citation rather than a number
nothing derived. The engine's materialised facts land in the same appearance
shape, so the field's arrival is additive to the contract.

## 5. Deferred with the goal

- The generated TypeScript client: `web/` is an empty scaffold whose
  toolchain lands with G3.1, so this goal ships the server-side gates — the
  checked-in OpenAPI snapshot and the contract tests — and the client
  generation follows the scaffold.
- The cost index, form, and tier filters the full §4 table names: no read
  table carries them until the scoring engine and the cost index (G2.1–G2.3)
  exist. The response shapes gain them additively then.
- `players?search` matches on full name only; region, tier, and availability
  filters arrive with the columns that can answer them.