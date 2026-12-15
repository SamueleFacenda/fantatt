-- The competitions a league draws its calendar from (G2.4).
--
-- A league selects the championships it counts (docs/02-domain-model.md §1);
-- the selection is a set, so it lives in one array column beside the league.

ALTER TABLE fantatt.leagues
    ADD COLUMN competitions text[] NOT NULL DEFAULT '{}';