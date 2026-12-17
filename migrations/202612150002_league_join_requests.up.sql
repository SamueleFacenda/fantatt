-- League join requests (G2.4).
--
-- A manager without an invitation asks to enter a league; an organizer answers
-- exactly once, and the answer is audited in the append-only log. The requested
-- role carries the same spellings fantatt.invitations grants.

CREATE TABLE fantatt.join_requests (
    request_id      text PRIMARY KEY CHECK (fantatt.assert_ulid(request_id)),
    league_id       text NOT NULL REFERENCES fantatt.leagues (league_id) ON DELETE CASCADE,
    user_id         text NOT NULL REFERENCES fantatt.users (user_id) ON DELETE CASCADE,
    message         text,
    requested_role  text NOT NULL DEFAULT 'MANAGER'
                    CHECK (requested_role IN ('LEAGUE_ADMIN', 'COLLABORATOR', 'MANAGER', 'MEMBER')),
    state           text NOT NULL DEFAULT 'PENDING'
                    CHECK (state IN ('PENDING', 'APPROVED', 'REJECTED')),
    decided_by      text REFERENCES fantatt.users (user_id),
    created_at      timestamptz NOT NULL DEFAULT now(),
    responded_at    timestamptz
);

CREATE INDEX join_requests_league_key
    ON fantatt.join_requests (league_id, created_at DESC);

-- One open request per manager per league.
CREATE UNIQUE INDEX join_requests_league_user_pending_key
    ON fantatt.join_requests (league_id, user_id) WHERE state = 'PENDING';