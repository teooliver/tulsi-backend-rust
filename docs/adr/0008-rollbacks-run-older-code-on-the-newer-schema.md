---
status: accepted
---

# Rollbacks run older code on the newer schema

When a release goes wrong, we want to go back to the previous one within minutes. The code can go back, but the database can't: every migration that ran stays applied. We decided to have no "down" migrations. They lose data (undoing a new column throws away what Users wrote into it), and they would run for the first time in the middle of an incident.

So a rollback means **older code on the newer schema**, and two things have to hold:

1. **The older server starts.** `api::run_migrations` ignores migrations in the database that it has no file for (`set_ignore_missing(true)`); sqlx refuses to start by default. A migration whose file was changed after it ran is still an error. `crates/api/tests/migrations_test.rs` checks both.
2. **Every migration keeps the previous release working.** The old version also runs on the new schema for a moment in every deploy, between the migration and the switch.

This covers going back **one release**. To go back further, check every migration in between.

## Rules for a migration

Make room for the new shape first, and remove the old one in a later release (expand, then contract).

| Change | Do | Why |
|---|---|---|
| Add a column | Make it nullable or give it a `DEFAULT` | The previous release inserts rows without it |
| Rename a column or table | Add the new one and write both; read from the new one; drop the old one in a later release | The previous release still uses the old name |
| Drop a column or table | Only in the release **after** the one whose code stopped using it | Same |
| Change a column's type | Treat it as a rename, unless the previous release can read and write the new type | It may fail to decode the value |
| Add a constraint (`NOT NULL`, `CHECK`, `UNIQUE`, foreign key) | Only once the previous release already writes rows that satisfy it | Its writes would start failing |
| Loosen a constraint | First release code that can read what it lets in | The previous release may not decode the new values |
| Add an enum value | Release code that can **read** it first; start **writing** it in the next release | sqlx fails on an unknown value. One History Event with a new `task_event_type` makes `GET /tasks/{id}/history` fail for that Task in the previous release |

If a change can't follow these rules, say so in the migration's comment and in the pull request: that release can only be fixed by a newer one.

## Considered Options

| Approach | Why not |
|---|---|
| **Older code on the newer schema (chosen)** | — |
| **Down migrations** | Lose data, and are rarely tested |
| **Restore the database with the code** | Loses everything Users wrote since the release. Kept for damaged data only (`docs/deployment.md`, "Rollback") |
| **Only ever fix with a newer release** | Fine for small bugs, too slow when Tulsi is down |

## Consequences

- Releases from before this change can't be rolled back to across a migration: they still refuse to start on a newer database.
- Some changes take two releases instead of one.
- **Known gap: a running server fails on a table whose columns change.** Many queries use `SELECT *`, and Postgres refuses to run an already prepared one after a column is added ("cached plan must not change result type"). Those requests answer `500` until the server's connections are replaced. A deploy replaces them within seconds, and a rolled-back server starts with new ones. But if the new version migrates and then fails its health check, the old one keeps serving with these errors: **restart it**. Seen in a test on 2026-12-26; TUL-056 is about fixing it.
