# SA-1 — Security audit 1

Status: closed | Refines: [18-execution-roadmap.md](../18-execution-roadmap.md) §5 | Audience: development agents, client

SA-1 reviews the ingest and API surfaces adversarially before any real user
data exists. The gate set of [10-security.md](../10-security.md) is the normative
reference; this report records what the review found, what it changed, and what
it leaves open.

## 1. Scope and method

Two passes, both run against `main` plus the `feat/sa.1-security-audit-1`
branch:

1. **Adversarial read** of the outbound fetch facade (`fantatt-ingest`:
   `client.rs`, `transport.rs`, `uri.rs`, `policy.rs`, `retry.rs`, `breaker.rs`,
   `throttle.rs`, `settings.rs`), the API shell (`fantatt-api`: `rate_limit.rs`,
   `body_limit.rs`, `csrf.rs`, `security_headers.rs`, `sessions.rs`,
   `session_lifetime.rs`, `idempotency.rs`, `authz.rs`, `routes/mod.rs`), and
   the quarantine path (`fantatt-reasoning/src/assert.rs`), checked line by line
   against the controls 10-security.md declares.
2. **Scanning** of the full dependency set and workspace: `cargo audit`,
   `trivy fs`, `semgrep` over the committed ruleset, and gitleaks over the full
   history.

Every route in the authorization matrix, every parsing error variant, the
session cookie flags, the CSP and HSTS headers, the body limit, the quarantine
transaction boundary, and the RBAC guard assertions are covered by committed
tests; the review therefore audited the controls the tests do not reach.

## 2. Scan results

| Scan | Command | Result |
| --- | --- | --- |
| Dependency advisories | `cargo audit` | exit 0. 5 informational warnings (unmaintained crates, one yanked transitive pin) |
| Filesystem vulnerabilities, secrets, misconfigurations | `trivy fs --scanners vuln,secret,misconfig --exit-code 1 --ignore-unfixed --skip-dirs target --skip-dirs .git .` | no findings at the configured severity; the one transitive `rsa` advisory is suppressed in `.trivyignore` under the same accepted risk `.cargo/audit.toml` records |
| SAST | `semgrep scan --config .semgrep.yml --error --metrics=off .` | no findings (3 rules, 168 files) |
| Secrets | `gitleaks git .` over full history (CI) and `gitleaks git --staged` (pre-commit) | no findings |

The ruleset `.semgrep.yml` forbids `unsafe` in workspace crates, TLS
verification bypasses on outbound builders (`danger_accept_invalid_certs`,
`danger_accept_invalid_hostnames`), and subprocess use in product code. SAST and
trivy run inside `just security`, so the CI `audit` job runs every scan this
report records.

## 3. Findings

Severity describes impact, not effort.

| ID | Finding | Severity | Disposition |
| --- | --- | --- | --- |
| F1 | Outbound fetches accept plain `http://` targets for any allow-listed host, so one misconfigured or spoofed allow-list entry downgrades requests to cleartext and opens a request-forgery surface on the internal network | High | Closed |
| F2 | The CSRF synchronizer token compares the supplied and expected HMAC tags with string equality, which returns on the first differing byte | Medium | Closed |
| F3 | Session-scoped rate rules skip anonymous callers entirely, so every unauthenticated request — including the public CSP report endpoint — carries no budget | Medium | Closed |
| F4 | `session_lifetime` enforces the 12-hour absolute session cap without unit tests of its own | Low | Closed |
| F5 | The CSP report endpoint answers 204 for a well-formed report without a test asserting its budget | Low | Closed |
| F6 | The scheme floor and the redirect policy hold unit coverage only; no end-to-end test proves a blocked request never opens a socket | Medium | Closed |
| F7 | `serde_json` 1.0.154 carries three advisories (RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0659), one of which overflows the stack while parsing untrusted `Value` input | High | Closed |
| F8 | `docs/11-repo-structure.md` declares `just security` as semgrep + trivy + git-secrets + cargo-audit, which the recipe does not run, and the dev shell carries neither semgrep nor trivy, so the declared gates exist nowhere | Medium | Closed |
| F9 | `docs/10-security.md` §3 attributes CSP nonce generation to the API proxy template; the Rust middleware generates it | Low | Closed |
| F10 | The rate limiter is per-instance in memory. `RateLimitStore::Redis` exists in configuration without a Redis-backed governor, so a second API instance enforces its own budgets | Medium | Filed as SA-1.1 |
| F11 | `Idempotency-Key` is validated and carried per request, but no mutating endpoint reads it back, so a replayed mutation re-executes | Medium | Filed as SA-1.2 |

## 4. What the review confirmed

Controls the adversarial read tested and found intact, with the tests that
hold them:

- **Allow-list and DNS.** `HostPolicy::check` runs at the top of every
  `FetchClient::fetch` before any socket, against a textual `host_str()`, so a
  host outside the list never resolves. Default settings allow exactly
  `portale.fitet.org`.
- **Redirect policy.** The custom reqwest policy re-checks the host allow-list
  on every hop, holds the origin (scheme, host, port) it started from, and caps
  the chain at five hops. No redirect leaves the origin or downgrades the
  scheme.
- **Politeness (risk R2).** Concurrency 4, per-host minimum interval 750 ms with
  250 ms jitter, up to 4 attempts with exponential backoff capped at 5 s, and a
  circuit breaker per host after 5 consecutive failures with a 30 s reset. The
  archive keeps every raw response, so an outage costs no page.
- **Quarantine boundary.** `assert_matchday` validates a document fully in
  memory — domain checks, canonical N-Triples, SHACL over the commit id — and
  only then writes. A violation returns `GraphError::Quarantined` with the
  document's content address and its violations while the graph stays exactly
  as it was. No silent repair exists on the path.
- **Parser drift (risk R1).** Every ingest parser error names the selector,
  row, cell, or link at fault, so a portal structure change surfaces as a
  precise, test-covered error rather than a silent misparse. The recorded
  fixture corpus and the cross-surface consistency suite keep a structural
  change visible in CI.
- **Authorization.** Default deny with a compile-time declared-route guard, an
  exhaustive role × route matrix, and object-scope checks on the reconciliation
  decision path. Anonymous and league-admin callers answer 403 problem+json.
- **Sessions.** `__Host-session` with HttpOnly, Secure, SameSite=Lax and Path=/,
  a 30-day idle window, a 12-hour absolute cap, and rotation on login.
- **Secrets and startup.** Secrets are referenced, never written, and the
  process fails fast when the CSRF secret or the database URL is missing.
- **Input limits.** A 1 MB body cap applied both as a content-length pre-check
  and as an extractor limit, plus SHACL on the graph path and parameterized SQL
  everywhere queries run.
- **No unsafe code** in workspace crates, enforced by attribute and by the SAST
  ruleset.

## 5. Changes this audit ships

- **F1** — `FetchSettings` gains `allow_insecure_http` (default `false`);
  `HostPolicy::new` admits https only and `HostPolicy::allowing_http` is the
  explicit opt-in. A plain http base URL fails settings validation, and an http
  URL aimed at an allow-listed host is refused before the socket opens. Both
  sides of the floor carry tests; only the loopback test mock opts in.
- **F2** — the HMAC tag compares as a raw 32-byte digest with a fixed-length
  accumulation, and the supplied token decodes from hex first, so a malformed
  token fails identically to a wrong one.
- **F3** — a session rule with no session id falls back to the caller's peer
  address, or a shared local bucket when the peer is unknown. A per-account rule
  keeps binding only the requests that carry an account, so `/auth/*` keeps the
  documented 10/min on its address budget instead of inheriting the tighter
  per-account one.
- **F4** — the absolute-cap arithmetic is one pure function with tests for
  inside the cap, on its boundary, past it, and a start time in the future.
- **F5** — a 300-request sequence against the public report endpoint asserts
  204 throughout and then 429 with a `Retry-After`.
- **F6** — the scheme floor gains two integration tests: a plain http base URL
  never builds a client, and a plain http URL aimed at an allow-listed host
  never reaches the transport.
- **F7** — `serde_json` 1.0.157 and `serde` 1.0.230 in the lockfile, with the
  watchdog rows refreshed. `cargo audit` exits 0.
- **F8** — `just security` runs cargo-audit, trivy, and semgrep; the dev shell
  carries trivy and semgrep; `.semgrep.yml` is committed; the repo-structure
  gates table matches what CI runs, and JS dependency audits are recorded as
  joining the gate set with the frontend (G3.1).
- **F9** — 10-security.md §3 names the Rust middleware as the nonce source.

## 6. Filed follow-up goals

| Goal | Outcome | Owner | Deadline |
| --- | --- | --- | --- |
| SA-1.1 | Rate budgets are shared across API instances: the governor reads and writes a Redis store, and the deployment owns the Redis dependency | Samuelef | 2027-02-28 |
| SA-1.2 | A replayed `Idempotency-Key` answers with the recorded response instead of re-executing the mutation | Samuelef | 2027-01-15 |

SA-1.2 matters before the auction phase: a bid replay that re-executes is a
fairness incident, and the settle-once database constraint already answers a
duplicate settle with 422, so the gap narrows to the in-flight race.
SA-1.1 matters before the first multi-instance deployment: a per-instance
governor silently multiplies every budget by the instance count.

## 7. Risk register mapping

- **R1 (portal structure change)** — the drift-alert paths hold: selector-level
  errors, the recorded corpus, and the cross-surface consistency suite. No
  change needed; re-checked at SA-2.
- **R2 (portal blocking)** — the politeness contract (concurrency, interval,
  jitter, backoff, breaker, archive) is asserted end to end against a loopback
  mock, so the mitigation degrades observably rather than silently. Re-checked
  at SA-2.

## 8. Reproducing this audit

Inside the dev shell, from the repository root:

```sh
just security                 # cargo audit + trivy fs + semgrep
gitleaks git . --no-banner    # full-history secret scan
just check                    # fmt, clippy, nextest, fixtures, rules, shapes, docs, watchdog
```

Every scan above exits 0 on a clean tree.