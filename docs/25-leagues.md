# Leagues, membership, and the lifecycle

Status: active | Implements: G2.4 of [18-execution-roadmap.md](18-execution-roadmap.md) | Audience: development agents, client

Leagues are the container every fantasy season runs in. An organizer creates
one, sets its rules, and invites managers; each mutation appends one entry to
an append-only, hash-chained audit log, so a league's whole history is
tamper-evident and can be verified again at any time.

## 1. Roadmap goal

Goal G2.4 of [18-execution-roadmap.md](18-execution-roadmap.md) covers:

- league create, update, and the lifecycle state machine
- settings: budget, resell day, roster lock, bench substitution, calendar
- membership and role assignment, restricted to permitted capabilities
- invitations by link, and join requests
- an audit entry for every mutation, chained and append-only

## 2. The league aggregate

A league carries its identity, its naming, its ownership mode, its starting
budget, the competitions it draws from, and its settings
([02-domain-model.md](02-domain-model.md) §2).

| Field | Meaning |
| --- | --- |
| `league_id` | `lg_` prefixed ULID |
| `name`, `slug` | naming; the slug derives from the name and stays unique |
| `owner_id` | the account that created it |
| `season_year` | the season it belongs to |
| `ownership_mode` | `EXCLUSIVE` (auction) or `SHARED` (free pick) |
| `starting_budget` | ISO 4217 currency plus integer minor units |
| `competitions` | the championships it counts |
| `settings` | the runtime configuration, §4 |
| `state` | `DRAFT`, `OPEN`, `AUCTION`, `ROSTERING`, `ACTIVE`, or `ARCHIVED` |

## 3. The lifecycle

A league moves forward only, and never skips the auction an exclusive league
runs:

| From | To | When |
| --- | --- | --- |
| `DRAFT` | `OPEN` | the organizer opens sign-up |
| `OPEN` | `AUCTION` | exclusive mode only |
| `OPEN` | `ROSTERING` | shared mode only |
| `AUCTION` | `ROSTERING` | the auction closes |
| `ROSTERING` | `ACTIVE` | the season starts |
| `ACTIVE` | `ARCHIVED` | the season ends |

A transition outside this table is refused with `409 Conflict` and the code
`E_IllegalTransition`. A league is hard-deleted only from `DRAFT`; a running
league is archived instead.

## 4. Settings

`PUT /leagues/{league_id}/settings` writes the runtime configuration:

| Field | Type | Rule |
| --- | --- | --- |
| `resellDayOfMonth` | integer | between 1 and 28, so every month carries one |
| `rosterLockMode` | `submit-or-deadline` or `deadline-only` | when a monthly roster locks |
| `lockDeadlineHour` | integer | between 0 and 23 |
| `allowWeekOne` | boolean | whether week 1 of the calendar year scores |
| `benchSubstitution` | `automatic` or `manual` | who picks the substitute |

An out-of-range value is refused with `422` and the code
`E_RequestInvalid`, and the league keeps its previous settings.

## 5. Membership

Every membership records the user, their role, their state, the budget left,
and when they joined. Roles follow the five-role capability model of
[21-authorization-matrix.md](21-authorization-matrix.md) §2, spelled as the
`fantatt.memberships.role` enumeration spells them.

The creating account holds `LEAGUE_ADMIN` and is never demoted or removed, so
a league always keeps the admin that manages it.

## 6. Invitations

`POST /leagues/{league_id}/invitations` offers one address a role, and answers
with the link its token carries:

```json
{
  "invitation_id": "01J...",
  "email": "bendoni.lorenzo@example.org",
  "role": "MANAGER",
  "inviteLink": "https://fantatt.org/join/<token>",
  "expiresAt": "2027-01-08T20:00:00Z"
}
```

The token carries 32 random bytes, and the database stores only its SHA-256
digest. A link stays open for 14 days.

`POST /leagues/{league_id}/invitations/{token}/accept` joins the league, but
only for the session whose address the link names — the acceptance of any
other account is refused with `409` and `E_InvitationClosed`. The address is
compared lowercased and trimmed, so an invitation refuses an address that
already holds an active membership.

Email delivery is deferred to G3.8; a caller reads the link from the
response.

## 7. Join requests

A manager who holds no invitation asks to enter a league:

`POST /leagues/{league_id}/join-requests` records one request with the role it
asks for, and an organizer answers it exactly once through
`POST /leagues/{league_id}/join-requests/{request_id}`. An approval grants the
role the request asked for; a rejection leaves the caller outside.

One pending request per manager per league: a second one is refused with `409`
and `E_JoinRequestPending`. A request to a `DRAFT` league is refused with `409`
and `E_NotOpen`.

## 8. The audit log

Every mutation appends one row to `fantatt.audit_log`
([19-database-schema.md](19-database-schema.md)). The log is append-only — no
`UPDATE`, `DELETE`, or `TRUNCATE` is permitted on it — and each row commits to
the hash of the row before it:

```
entry_hash = sha256_hex(
    prev_hash || '|' || actor_id || '|' || league_id || '|' || action
             || '|' || entity_type || '|' || entity_id || '|' || payload
)
```

`GET /leagues/{league_id}/audit-log` reads one league's entries, newest first,
paging before an entry id. Rewriting any row breaks the chain, which the
verification reports.

## 9. Routes

| Route | Method | Capability |
| --- | --- | --- |
| `/api/v1/leagues` | GET | `session` |
| `/api/v1/leagues` | POST | `session` |
| `/api/v1/leagues/{league_id}` | GET | `league:read` |
| `/api/v1/leagues/{league_id}` | PATCH, DELETE | `league:write` |
| `/api/v1/leagues/{league_id}/state` | POST | `league:write` |
| `/api/v1/leagues/{league_id}/members` | GET | `league:read` |
| `/api/v1/leagues/{league_id}/members/{user_id}` | PUT, DELETE | `league:write` |
| `/api/v1/leagues/{league_id}/invitations` | POST | `rosters:write` |
| `/api/v1/leagues/{league_id}/invitations` | GET | `league:read` |
| `/api/v1/leagues/{league_id}/invitations/{token}/accept` | POST | `session` |
| `/api/v1/leagues/{league_id}/invitations/{invitation_id}/revoke` | POST | `rosters:write` |
| `/api/v1/leagues/{league_id}/join-requests` | POST | `session` |
| `/api/v1/leagues/{league_id}/join-requests` | GET | `league:read` |
| `/api/v1/leagues/{league_id}/join-requests/{request_id}` | POST | `league:write` |
| `/api/v1/leagues/{league_id}/audit-log` | GET | `league:read` |

Invitation acceptance and join-request creation declare `session` against the
platform rather than the league, because a caller who is not a member yet is
exactly who uses them. A role held in one league never opens another: the
authorization matrix walks that object-level check.

## 10. Tests

Database-backed store tests: `crates/fantatt-jobs/tests/leagues.rs`.
Authorization matrix: `crates/fantatt-api/tests/authorization_matrix.rs`.
HTTP lifecycle: `crates/fantatt-api/tests/leagues_lifecycle.rs`.

## 11. Demo

`just league-demo` creates a league, invites a second account, accepts the
invitation through its link, moves the league through its lifecycle, and reads
the audit log.