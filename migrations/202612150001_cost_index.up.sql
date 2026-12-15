-- The published cost index (G2.3): one derived price per player per league,
-- each row naming the ruleset version and the derivation commit that produced
-- it (docs/24-cost-index.md §6 and §7).

CREATE TABLE fantatt.cost_index (
    cost_id           text PRIMARY KEY CHECK (fantatt.assert_prefixed_id('cst', cost_id)),
    player_id         text NOT NULL REFERENCES fantatt.players (player_id) ON DELETE CASCADE,
    league_id         text NOT NULL REFERENCES fantatt.leagues (league_id) ON DELETE CASCADE,
    cost_stored       bigint NOT NULL CHECK (cost_stored >= 0),
    ruleset_version   text NOT NULL,
    derivation_commit text NOT NULL,
    computed_at       timestamptz NOT NULL DEFAULT now()
);

-- One published price per player per league: a recompute replaces the row, so
-- republishing the same inputs writes the same row rather than forking history.
CREATE UNIQUE INDEX cost_index_player_league_key
    ON fantatt.cost_index (player_id, league_id);

CREATE INDEX cost_index_league_key ON fantatt.cost_index (league_id);