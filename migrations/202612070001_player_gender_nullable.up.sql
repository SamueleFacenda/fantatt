-- The FITET surfaces state a player's gender only where a ranking section or
-- an athlete sheet states it: a matchday referto alone does not. The identity
-- reconciliation path (G1.6) creates players from classification entries that
-- always carry SESSO, so production rows keep the value; the fixture seed that
-- parses only referti and calendars carries the absence rather than a guessed
-- value. A stated value stays MALE or FEMALE; the scoring engine owns how an
-- unstated gender enters the opponent adjustment (G2.1).

ALTER TABLE fantatt.players
    ALTER COLUMN gender DROP NOT NULL;

ALTER TABLE fantatt.players
    DROP CONSTRAINT players_gender_check;

ALTER TABLE fantatt.players
    ADD CONSTRAINT players_gender_check
    CHECK (gender IS NULL OR gender IN ('MALE', 'FEMALE'));