//! Database-backed league lifecycle tests (goal G2.4): creation with its
//! settings, every lifecycle transition legal and illegal, membership role
//! assignment, invitation links, join requests, and the tamper-evidence of
//! the append-only audit chain every mutation writes to.

use fantatt_core::league::{BenchSubstitution, LeagueSettingsSpec, LeagueState, RosterLockMode};
use fantatt_core::money::Money;
use fantatt_jobs::ids::ulid;
use fantatt_jobs::leagues::{
    AuditQuery, ChainReport, InvitationAcceptance, InvitationGrant, InvitationRevocation,
    InvitationToken, JoinRequestGrant, JoinRequestRow, LeagueError, LeagueRow, LeagueStore,
    LeagueTransition, LeagueUpdate, MemberRow, MemberUpdate, NewLeague, OrganizerAnswer,
    RemovedMember,
};
use fantatt_test_support::TestDatabase;
use sqlx::PgPool;
use time::OffsetDateTime;

/// The settings every league these tests create carries.
fn settings() -> LeagueSettingsSpec {
    LeagueSettingsSpec {
        resell_day_of_month: 7,
        roster_lock_mode: RosterLockMode::SubmitOrDeadline,
        lock_deadline_hour: 20,
        allow_week_one: false,
        bench_substitution: BenchSubstitution::Automatic,
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

/// What a league offers one address.
#[derive(Clone, Copy)]
struct Offer<'a> {
    league_id: &'a str,
    email: &'a str,
    role: &'a str,
}

fn offer<'a>(league_id: &'a str, email: &'a str, role: &'a str) -> Offer<'a> {
    Offer {
        league_id,
        email,
        role,
    }
}

/// One role change an organizer asks for.
#[derive(Clone, Copy)]
struct Change<'a> {
    league_id: &'a str,
    user_id: &'a str,
    role: &'a str,
}

fn change<'a>(league_id: &'a str, user_id: &'a str, role: &'a str) -> Change<'a> {
    Change {
        league_id,
        user_id,
        role,
    }
}

/// The seeded database, the store every operation runs through, and the
/// seeded accounts and competitions it addresses.
struct Harness {
    database: TestDatabase,
    store: LeagueStore,
    owner: String,
    competitions: Vec<String>,
}

impl Harness {
    /// Boots a database, seeds one owner and one competition.
    async fn boot() -> Self {
        let database = TestDatabase::new().await.expect("an ephemeral database");
        let pool = PgPool::clone(database.pool());
        let owner = user(&database, "owner@example.com").await;
        let competitions = vec![competition(&database, "C2 Trentino").await];
        Self {
            database,
            store: LeagueStore::new(pool),
            owner,
            competitions,
        }
    }

    fn pool(&self) -> &PgPool {
        self.database.pool()
    }

    /// Creates one league whose calendar names no competition.
    async fn nowhere(&self) -> Result<String, LeagueError> {
        self.store
            .create_league(NewLeague {
                name: "Nowhere",
                slug: "nowhere",
                owner_id: &self.owner,
                season_year: 2026,
                ownership_mode: "SHARED",
                starting_budget: &Money::new("EUR", 1000).expect("money"),
                competitions: &[format!("cmp_{}", ulid())],
                settings: &settings(),
            })
            .await
    }

    /// Reads one league by id.
    async fn row(&self, league_id: &str) -> Result<LeagueRow, LeagueError> {
        let read = self.store.league(league_id).await?;
        read.ok_or(LeagueError::LeagueNotFound)
    }

    /// Deletes one league.
    async fn deletes(&self, league_id: &str) -> Result<(), LeagueError> {
        self.store.delete_league(league_id, &self.owner).await
    }

    /// Rewrites one league's naming, calendar and settings.
    async fn rewrites(&self, league_id: &str) -> Result<LeagueRow, LeagueError> {
        let update = LeagueUpdate {
            actor_id: &self.owner,
            name: "Trentino Masters",
            slug: "trentino-masters",
            season_year: 2027,
            competitions: &self.competitions,
            settings: &settings(),
        };
        self.store.update_league(league_id, &update).await
    }

    /// Rewrites one league with settings the domain refuses.
    async fn rewrites_with(
        &self,
        league_id: &str,
        invalid: &LeagueSettingsSpec,
    ) -> Result<LeagueRow, LeagueError> {
        let update = LeagueUpdate {
            actor_id: &self.owner,
            name: "Trentino Masters",
            slug: "trentino-masters",
            season_year: 2027,
            competitions: &self.competitions,
            settings: invalid,
        };
        self.store.update_league(league_id, &update).await
    }

    /// Creates one league named after the tag, in one ownership mode.
    async fn league_in(&self, tag: &str, mode: &str) -> Result<String, LeagueError> {
        self.store
            .create_league(NewLeague {
                name: &format!("League {tag}"),
                slug: &format!("league-{tag}"),
                owner_id: &self.owner,
                season_year: 2026,
                ownership_mode: mode,
                starting_budget: &Money::new("EUR", 1000).expect("money"),
                competitions: &self.competitions,
                settings: &settings(),
            })
            .await
    }

    /// Creates one shared-mode league.
    async fn league(&self, tag: &str) -> Result<String, LeagueError> {
        self.league_in(tag, "SHARED").await
    }

    /// Moves one league through its lifecycle.
    async fn step(&self, league_id: &str, to: &str) -> Result<LeagueRow, LeagueError> {
        let transition = LeagueTransition {
            league_id,
            actor_id: &self.owner,
            to,
        };
        self.store.change_league_state(&transition).await
    }

    /// Opens one league, so it takes join requests.
    async fn opened(&self, tag: &str) -> Result<String, LeagueError> {
        let league_id = self.league(tag).await?;
        self.step(&league_id, "OPEN").await?;
        Ok(league_id)
    }

    /// Seeds one account.
    async fn user(&self, email: &str) -> String {
        user(&self.database, email).await
    }

    /// Offers one address a role, and hands back the invitation row.
    async fn invite(&self, offer: Offer<'_>) -> Result<InvitationToken, LeagueError> {
        let grant = InvitationGrant {
            league_id: offer.league_id,
            email: offer.email,
            role: offer.role,
            invited_by: &self.owner,
        };
        self.store.invite(&grant).await
    }

    /// One account that joined a league through an invitation, beside the
    /// token its link carries.
    async fn joined(&self, offer: Offer<'_>) -> (String, String) {
        let granted = self.invite(offer).await.expect("invitation offered");
        let account = self.user(offer.email).await;
        let acceptance = InvitationAcceptance {
            token: &granted.token,
            user_id: &account,
            accepted_at: now(),
        };
        self.store
            .accept_invitation(&acceptance)
            .await
            .expect("invitation accepted");
        (account, granted.token)
    }

    /// Assigns one member a new role.
    async fn assign(&self, change: Change<'_>) -> Result<MemberRow, LeagueError> {
        let update = MemberUpdate {
            league_id: change.league_id,
            user_id: change.user_id,
            role: change.role,
            actor_id: &self.owner,
        };
        self.store.assign_role(&update).await
    }

    /// Takes one member out of the league.
    async fn remove(&self, league_id: &str, user_id: &str) -> Result<(), LeagueError> {
        let removal = RemovedMember {
            league_id,
            user_id,
            actor_id: &self.owner,
        };
        self.store.remove_member(&removal).await
    }

    /// Records one request to join a league.
    async fn asks(&self, league_id: &str, user_id: &str) -> Result<String, LeagueError> {
        let grant = JoinRequestGrant {
            league_id,
            user_id,
            requested_role: "MANAGER",
            message: None,
        };
        self.store.request_to_join(&grant).await
    }

    /// Reads the audit chain report.
    async fn chain_report(&self) -> Result<ChainReport, LeagueError> {
        self.store.verify_audit_chain().await
    }

    /// Rewrites one entry through a plain statement, which the append-only
    /// guard refuses.
    async fn tampers_with_the_log(&self) -> String {
        let refused = sqlx::query("UPDATE fantatt.audit_log SET action = 'x' WHERE entry_id = 1")
            .execute(self.pool())
            .await
            .expect_err("the log is append-only");
        refused.to_string()
    }

    /// Stores one invitation whose deadline already passed.
    async fn expires_now(&self, league_id: &str) -> String {
        let invitation_id = ulid();
        sqlx::query("INSERT INTO fantatt.invitations (invitation_id, league_id, email, role, token_hash, invited_by, state, expires_at) VALUES ($1, $2, 'late@example.org', 'MANAGER', encode(fantatt.digest('late-link', 'sha256'), 'hex'), $3, 'PENDING', now() - interval '1 day')")
            .bind(&invitation_id)
            .bind(league_id)
            .bind(&self.owner)
            .execute(self.pool())
            .await
            .expect("invitation row");
        invitation_id
    }

    /// Closes one invitation the league no longer offers.
    async fn withdraws(&self, league_id: &str, invitation_id: &str) -> Result<(), LeagueError> {
        let closed = InvitationRevocation {
            league_id,
            invitation_id,
            actor_id: &self.owner,
        };
        self.store.revoke_invitation(&closed).await
    }

    /// Answers one invitation link.
    async fn answers_link(&self, token: &str, user_id: &str) -> Result<String, LeagueError> {
        let answer = InvitationAcceptance {
            token,
            user_id,
            accepted_at: now(),
        };
        self.store.accept_invitation(&answer).await
    }

    /// Answers one join request.
    async fn answers(
        &self,
        request_id: &str,
        approved: bool,
    ) -> Result<JoinRequestRow, LeagueError> {
        let answer = OrganizerAnswer {
            request_id,
            approved,
            organizer_id: &self.owner,
            answered_at: now(),
        };
        self.store.answer_join_request(&answer).await
    }

    /// The audit actions this league carries, oldest first.
    async fn actions(&self, league_id: &str) -> Vec<String> {
        actions_of(self.pool(), league_id).await
    }

    /// One stored membership row.
    async fn membership(&self, league_id: &str, user_id: &str) -> Option<(String, String)> {
        let row = sqlx::query(
            "SELECT role, state FROM fantatt.memberships WHERE league_id = $1 AND user_id = $2",
        )
        .bind(league_id)
        .bind(user_id)
        .fetch_optional(self.pool())
        .await
        .expect("membership read")?;
        use sqlx::Row;
        Some((row.get("role"), row.get("state")))
    }
}

/// Seeds one account.
async fn user(database: &TestDatabase, email: &str) -> String {
    let id = format!("usr_{}", ulid());
    sqlx::query("INSERT INTO fantatt.users (user_id, email, display_name) VALUES ($1, $2, $3)")
        .bind(&id)
        .bind(email)
        .bind(email.split('@').next().unwrap_or("manager"))
        .execute(database.pool())
        .await
        .expect("user insert");
    id
}

/// Seeds one competition the league may draw from.
async fn competition(database: &TestDatabase, name: &str) -> String {
    let id = format!("cmp_{}", ulid());
    sqlx::query("INSERT INTO fantatt.competitions (competition_id, kind, region, season_year, division_tier, name, gender_band, source_uri) VALUES ($1, 'CHAMPIONSHIP', 'FITET', 2026, 'C1', $2, 'MIXED', NULL)")
        .bind(&id)
        .bind(name)
        .execute(database.pool())
        .await
        .expect("competition insert");
    id
}

/// The state one league carries in the database.
async fn state_of(pool: &PgPool, league_id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM fantatt.leagues WHERE league_id = $1")
        .bind(league_id)
        .fetch_one(pool)
        .await
        .expect("league state")
}

/// The state one invitation carries in the database.
async fn invitation_state_of(pool: &PgPool, invitation_id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM fantatt.invitations WHERE invitation_id = $1")
        .bind(invitation_id)
        .fetch_one(pool)
        .await
        .expect("invitation state")
}

/// The audit actions one league carries, oldest first.
async fn actions_of(pool: &PgPool, league_id: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT action FROM fantatt.audit_log WHERE league_id = $1 ORDER BY entry_id",
    )
    .bind(league_id)
    .fetch_all(pool)
    .await
    .expect("audit actions")
}

#[tokio::test]
async fn a_league_is_created_with_its_owner_and_its_calendar() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let league = harness.row(&league_id).await.expect("row");
    assert_eq!(league.state(), LeagueState::Draft);
    assert_eq!(league.owner_id, harness.owner);
    assert_eq!(league.name, "League trentino");
    assert_eq!(league.slug, "league-trentino");
    assert_eq!(league.competitions, harness.competitions);
    let owner = harness
        .membership(&league_id, &harness.owner)
        .await
        .expect("the owner holds a membership");
    assert_eq!(owner, ("LEAGUE_ADMIN".to_owned(), "ACTIVE".to_owned()));
}

#[tokio::test]
async fn a_league_carries_its_documented_settings() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let league = harness.row(&league_id).await.expect("row");
    assert_eq!(league.settings["rosterLockMode"], "submit-or-deadline");
    assert_eq!(league.settings["lockDeadlineHour"], 20);
    assert_eq!(league.settings["allowWeekOne"], false);
    assert_eq!(league.settings["benchSubstitution"], "automatic");
    assert_eq!(league.season_year, 2026);
    assert_eq!(league.budget_minor, 1000);
    assert_eq!(harness.actions(&league_id).await, ["league.created"]);
}

#[tokio::test]
async fn a_duplicate_slug_is_refused() {
    let harness = Harness::boot().await;
    harness.league("trentino").await.expect("first league");
    let refused = harness
        .league("trentino")
        .await
        .expect_err("the slug is taken");
    assert!(
        matches!(refused, LeagueError::SlugTaken { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn an_unknown_competition_is_refused() {
    let harness = Harness::boot().await;
    let refused = harness.nowhere().await.expect_err("never ingested");
    assert!(
        matches!(refused, LeagueError::UnknownCompetition { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn an_update_rejects_a_resell_day_outside_the_month() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let mut invalid = settings();
    invalid.resell_day_of_month = 31;
    let refused = harness
        .rewrites_with(&league_id, &invalid)
        .await
        .expect_err("day 31 leaves the month");
    assert!(matches!(refused, LeagueError::Domain(_)), "{refused:?}");
    let league = harness.row(&league_id).await.expect("row");
    assert_eq!(league.slug, "league-trentino");
    assert_eq!(league.season_year, 2026);
}

#[tokio::test]
async fn an_update_rewrites_the_league_and_audits_itself() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let league = harness.rewrites(&league_id).await.expect("league updated");
    assert_eq!(league.name, "Trentino Masters");
    assert_eq!(league.season_year, 2027);
    assert_eq!(
        harness.actions(&league_id).await,
        ["league.created", "league.updated"]
    );
}

#[tokio::test]
async fn the_lifecycle_runs_forward_and_refuses_backwards() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    for state in ["OPEN", "ROSTERING", "ACTIVE", "ARCHIVED"] {
        harness.step(&league_id, state).await.expect(state);
    }
    let refused = harness
        .step(&league_id, "OPEN")
        .await
        .expect_err("an archived league never reopens");
    assert!(
        matches!(refused, LeagueError::IllegalTransition { .. }),
        "{refused:?}"
    );
    assert_eq!(state_of(harness.pool(), &league_id).await, "ARCHIVED");
    assert_eq!(
        harness.actions(&league_id).await.last().map(String::as_str),
        Some("league.state_changed")
    );
}

#[tokio::test]
async fn an_exclusive_league_cannot_roster_before_its_auction() {
    let harness = Harness::boot().await;
    let league_id = harness
        .league_in("trentino", "EXCLUSIVE")
        .await
        .expect("league created");
    harness.step(&league_id, "OPEN").await.expect("open");
    let refused = harness
        .step(&league_id, "ROSTERING")
        .await
        .expect_err("the auction comes first");
    assert!(
        matches!(refused, LeagueError::IllegalTransition { .. }),
        "{refused:?}"
    );
    let auctioned = harness.step(&league_id, "AUCTION").await.expect("auction");
    assert_eq!(auctioned.state(), LeagueState::Auction);
}

#[tokio::test]
async fn a_league_is_deleted_only_from_draft_and_keeps_its_history() {
    let harness = Harness::boot().await;
    let deleted = harness.league("trentino").await.expect("league created");
    harness.deletes(&deleted).await.expect("deleted from draft");
    let gone = harness.store.league(&deleted).await.expect("read");
    assert!(gone.is_none(), "the row is gone");
    assert_eq!(
        harness.actions(&deleted).await,
        ["league.created", "league.deleted"]
    );
    let running = harness.opened("second").await.expect("second league");
    let refused = harness.deletes(&running).await.expect_err("still running");
    assert!(
        matches!(refused, LeagueError::NotDeletable { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_role_change_is_audited_and_refuses_an_ungrantable_role() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let offer = offer(&league_id, "manager@example.org", "MANAGER");
    let (manager, _) = harness.joined(offer).await;
    let promoted = harness
        .assign(change(&league_id, &manager, "COLLABORATOR"))
        .await
        .expect("role assigned");
    assert_eq!(promoted.role, "COLLABORATOR");
    let actions = harness.actions(&league_id).await;
    assert!(actions.contains(&"member.role_assigned".to_owned()));
    let elevated = change(&league_id, &manager, "SUPERADMIN");
    let refused = harness.assign(elevated).await.expect_err("ungrantable");
    assert!(
        matches!(refused, LeagueError::RoleNotGrantable { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_league_keeps_its_owner_as_its_admin() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let protected = harness
        .assign(change(&league_id, &harness.owner, "MANAGER"))
        .await
        .expect_err("the owner keeps their role");
    assert!(
        matches!(protected, LeagueError::OwnerProtected),
        "{protected:?}"
    );
    let kept = harness
        .remove(&league_id, &harness.owner)
        .await
        .expect_err("the owner stays");
    assert!(matches!(kept, LeagueError::OwnerProtected), "{kept:?}");
}

#[tokio::test]
async fn a_member_leaves_the_league_and_the_log_says_who() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let offer = offer(&league_id, "manager@example.org", "MANAGER");
    let (manager, _) = harness.joined(offer).await;
    harness
        .remove(&league_id, &manager)
        .await
        .expect("member removed");
    assert_eq!(
        harness.membership(&league_id, &manager).await,
        Some(("MANAGER".to_owned(), "REMOVED".to_owned()))
    );
    let actions = harness.actions(&league_id).await;
    assert!(actions.contains(&"member.removed".to_owned()));
}

#[tokio::test]
async fn an_invitation_joins_the_address_that_carries_it() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let offer = offer(&league_id, "manager@example.org", "MANAGER");
    let (manager, token) = harness.joined(offer).await;
    assert_eq!(
        harness.membership(&league_id, &manager).await,
        Some(("MANAGER".to_owned(), "ACTIVE".to_owned()))
    );
    let again = harness
        .answers_link(&token, &manager)
        .await
        .expect_err("once");
    assert!(
        matches!(again, LeagueError::InvitationClosed { .. }),
        "{again:?}"
    );
}

#[tokio::test]
async fn an_invitation_accepts_no_other_address() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let stranger = harness.user("stranger@example.org").await;
    let offered = offer(&league_id, "other@example.org", "MEMBER");
    let granted = harness.invite(offered).await.expect("offered");
    let refused = harness
        .answers_link(&granted.token, &stranger)
        .await
        .expect_err("other");
    assert!(
        matches!(refused, LeagueError::InvitationClosed { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn an_invitation_refuses_an_address_that_already_plays() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let offer = Offer {
        league_id: &league_id,
        email: "Manager@example.org",
        role: "MANAGER",
    };
    harness.joined(offer).await;
    let repeat = Offer {
        league_id: &league_id,
        email: "manager@example.org",
        role: "MEMBER",
    };
    let refused = harness
        .invite(repeat)
        .await
        .expect_err("the member already plays");
    assert!(matches!(refused, LeagueError::AlreadyMember), "{refused:?}");
}

#[tokio::test]
async fn an_expired_invitation_accepts_nothing() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let invitation_id = harness.expires_now(&league_id).await;
    let account = harness.user("late@example.org").await;
    let refused = harness
        .answers_link("late-link", &account)
        .await
        .expect_err("the link expired");
    assert!(
        matches!(refused, LeagueError::InvitationClosed { .. }),
        "{refused:?}"
    );
    assert_eq!(
        invitation_state_of(harness.pool(), &invitation_id).await,
        "EXPIRED"
    );
    assert!(harness.membership(&league_id, &account).await.is_none());
}

#[tokio::test]
async fn a_revoked_invitation_accepts_nothing() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let offered = offer(&league_id, "withdrawn@example.org", "MEMBER");
    let granted = harness.invite(offered).await.expect("offered");
    harness
        .withdraws(&league_id, &granted.invitation_id)
        .await
        .expect("invitation revoked");
    let account = harness.user("withdrawn@example.org").await;
    let refused = harness
        .answers_link(&granted.token, &account)
        .await
        .expect_err("the league withdrew the offer");
    assert!(
        matches!(refused, LeagueError::InvitationClosed { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_join_request_is_answered_once() {
    let harness = Harness::boot().await;
    let league_id = harness.opened("trentino").await.expect("league opened");
    let stranger = harness.user("stranger@example.com").await;
    let request_id = harness.asks(&league_id, &stranger).await.expect("asked");
    let repeated = harness
        .asks(&league_id, &stranger)
        .await
        .expect_err("twice");
    assert!(
        matches!(repeated, LeagueError::JoinRequestPending),
        "{repeated:?}"
    );
    harness.answers(&request_id, true).await.expect("approved");
    let final_answer = harness.answers(&request_id, true).await.expect_err("final");
    assert!(
        matches!(final_answer, LeagueError::JoinRequestClosed { .. }),
        "{final_answer:?}"
    );
}

#[tokio::test]
async fn an_approved_request_grants_the_role_it_asked_for() {
    let harness = Harness::boot().await;
    let league_id = harness.opened("trentino").await.expect("league opened");
    let stranger = harness.user("stranger@example.com").await;
    let request_id = harness.asks(&league_id, &stranger).await.expect("asked");
    harness.answers(&request_id, true).await.expect("approved");
    let granted = harness
        .membership(&league_id, &stranger)
        .await
        .expect("a membership");
    assert_eq!(granted, ("MANAGER".to_owned(), "ACTIVE".to_owned()));
}

#[tokio::test]
async fn a_rejected_request_leaves_the_caller_outside() {
    let harness = Harness::boot().await;
    let league_id = harness.opened("trentino").await.expect("league opened");
    let stranger = harness.user("stranger@example.com").await;
    let request_id = harness
        .asks(&league_id, &stranger)
        .await
        .expect("request created");
    let rejected = harness
        .answers(&request_id, false)
        .await
        .expect("request rejected");
    assert_eq!(rejected.state, "REJECTED");
    assert!(harness.membership(&league_id, &stranger).await.is_none());
}

#[tokio::test]
async fn a_draft_league_takes_no_join_requests() {
    let harness = Harness::boot().await;
    let league_id = harness.league("trentino").await.expect("league created");
    let stranger = harness.user("stranger@example.com").await;
    let refused = harness
        .asks(&league_id, &stranger)
        .await
        .expect_err("the league is still in draft");
    assert!(
        matches!(refused, LeagueError::NotOpen { .. }),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_member_cannot_ask_to_join_its_own_league() {
    let harness = Harness::boot().await;
    let league_id = harness.opened("trentino").await.expect("league opened");
    let owner = harness.owner.clone();
    let refused = harness
        .asks(&league_id, &owner)
        .await
        .expect_err("the owner already plays");
    assert!(matches!(refused, LeagueError::AlreadyMember), "{refused:?}");
}

#[tokio::test]
async fn the_audit_chain_verifies_and_a_tampered_row_breaks_it() {
    let harness = Harness::boot().await;
    harness.opened("trentino").await.expect("league opened");
    let verified = harness.chain_report().await.expect("chain verified");
    assert!(verified.broken.is_none(), "{verified:?}");
    let mutation = harness.tampers_with_the_log().await;
    assert!(mutation.contains("append-only"), "{mutation}");
    rewrite_one_entry(harness.pool()).await;
    let broken = harness
        .store
        .verify_audit_chain()
        .await
        .expect("chain read");
    assert_eq!(broken.broken.map(|breakage| breakage.entry_id), Some(1));
}

/// Rewrites one entry with the append-only guard lifted, the way a database
/// operator with elevated rights would.
async fn rewrite_one_entry(pool: &PgPool) {
    for statement in [
        "ALTER TABLE fantatt.audit_log DISABLE TRIGGER audit_log_append_only",
        "UPDATE fantatt.audit_log SET action = 'tampered' WHERE entry_id = 1",
        "ALTER TABLE fantatt.audit_log ENABLE TRIGGER audit_log_append_only",
    ] {
        sqlx::query(statement)
            .execute(pool)
            .await
            .expect("the statement runs");
    }
}

#[tokio::test]
async fn the_audit_log_reads_back_one_league_newest_first() {
    let harness = Harness::boot().await;
    let league_id = harness.opened("trentino").await.expect("league opened");
    let query = AuditQuery {
        limit: 10,
        before: None,
    };
    let page = harness
        .store
        .audit_entries(&league_id, query)
        .await
        .expect("audit read");
    let actions: Vec<&str> = page.items.iter().map(|row| row.action.as_str()).collect();
    assert_eq!(actions, ["league.state_changed", "league.created"]);
    assert!(page.next_cursor.is_none());
}
