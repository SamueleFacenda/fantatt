-- Revert the nullable gender. why: the revert is lossy — a player whose
-- gender no recorded surface stated is written MALE so the NOT NULL column can
-- be restored; the seed that produced such a row re-records the absence on the
-- next run.

UPDATE fantatt.players SET gender = 'MALE' WHERE gender IS NULL;

ALTER TABLE fantatt.players
    DROP CONSTRAINT players_gender_check;

ALTER TABLE fantatt.players
    ADD CONSTRAINT players_gender_check
    CHECK (gender IN ('MALE', 'FEMALE'));

ALTER TABLE fantatt.players
    ALTER COLUMN gender SET NOT NULL;