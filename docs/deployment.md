# Deployment Plan: Railway + Neon

Status: **planned, not yet done.** These notes cover deploying the server to
[Railway](https://railway.com) with Postgres hosted on [Neon](https://neon.com)
and the domain on Cloudflare. Why Railway and not Fly.io or the others:
[`hosting-options.md`](hosting-options.md). In short, Railway can **cap the
monthly bill and shut the service down** at the cap; Fly.io can't.

The app is mostly ready for this already. It reads `PORT` and `DATABASE_URL`
from the environment, shuts down cleanly on SIGTERM, runs without Redis, and
has a multi-stage `Dockerfile` that Railway builds as is.

Prices and Railway behaviour below were checked on 2026-12-06.

## Before deploying

### Postgres over TLS

Neon only accepts TLS connections. `sqlx` is built with the `tls-rustls`
feature (root `Cargo.toml`) for that: rustls, with the trusted certificate
authorities compiled into the binary, so the Docker image needs no OpenSSL.
`crates/api/tests/db_tls_test.rs` fails if the feature is ever removed, since
without it the server works locally but can't start against Neon.

Use **`?sslmode=verify-full`** in the Neon URL, not `require`. In sqlx,
`require` encrypts the connection but doesn't check the server's certificate,
so anyone in between could pose as the database and receive its password.
`verify-full` also checks that the certificate is signed by a trusted authority
and issued for the Neon hostname. Tested against Neon on 2026-12-11: the
server connects with `verify-full` and no `sslrootcert`, since Neon's
certificate is signed by a public authority that rustls already trusts.

Neon's own URLs carry `sslmode=require` and `channel_binding=require`. sqlx doesn't
know `channel_binding`; it ignores it and logs a warning, so drop it.

Local development works the same way. Both docker compose Postgres containers
require TLS and refuse plain connections, and the local URLs use
`sslmode=verify-full` with `sslrootcert` pointing at a local-only CA. The
one-off `certs` service creates that CA and the server certificate in the
git-ignored `.dev-certs/` on the first `docker compose up`
(`dev/postgres/make-certs.sh`). `crates/api/tests/db_tls_test.rs` checks both
halves: a verified TLS connection works, and a plain one is refused.

### Pick the region pair

Railway and Neon have to sit close together. Most handlers run several queries
per request, so the distance is paid several times per request.

| Where you are | Railway region | Neon region | Notes |
|---|---|---|---|
| US | US East (Virginia) | `aws-us-east-1` (N. Virginia) | Same metro. |
| Europe | EU West (Amsterdam) | `aws-eu-central-1` (Frankfurt) or `aws-eu-west-2` (London) | Different cities, so each query takes a few ms more. Accepted trade-off for the spending cap. |

([Railway regions](https://docs.railway.com/reference/deployment-regions),
[Neon regions](https://neon.com/docs/introduction/regions))

Latency between Amsterdam and Frankfurt/London was not measured. Check it after
the first deploy. Production turns `/metrics` off (ADR 0006), so its request
duration metrics aren't available there; time requests from outside, or turn
`/metrics` back on behind a token.

## Cost and the spending cap

The requirement: a mistake must never cost more than a fixed amount. The
service should go offline instead.

**Railway Hobby** costs $5/month and includes $5 of resource usage. Usage above
$5 is billed on top. Rates: RAM $10/GB/month, CPU $20/vCPU/month, egress
$0.05/GB, billed per second on what is actually used, not what is reserved.
Builds are free. ([pricing](https://railway.com/pricing),
[plans](https://docs.railway.com/reference/pricing/plans)) An idle Rust binary
uses little of either, so this app should stay within the included $5.

**Set a hard limit** under Workspace Usage → *Set Usage Limits*
(railway.com/workspace/usage), for **Compute Usage**:

- **Hard limit: $10** (the minimum allowed). When usage reaches it, "all your
  workloads will be taken offline". Railway emails reminders at 75%, 90% and
  100% first.
- **Custom email alert: $5**, so you hear about it as soon as usage goes past
  the included amount. Alerts don't affect the service.

To bring the service back, raise or remove the limit and Railway redeploys it;
otherwise it tries to restart it at the next billing cycle.
([cost control](https://docs.railway.com/reference/usage-limits))

The docs don't say whether the $5 plan fee counts toward the limit. So the worst
case is **$10–15 a month**. Check the usage page after the first invoice to see
which.

**Neon** stays on the Free plan. It can't bill you: when the monthly compute
hours run out, compute is suspended until the next month and the API returns
errors until then. ([plans](https://neon.com/docs/introduction/plans)) That is
also why nothing should call `/health` every few minutes (use `/livez`) (see
[Health check](#health-check)).

## Neon setup

- **Use Neon's direct connection URL, not the pooled (`-pooler`) one.** The
  pooled URL goes through PgBouncer in transaction mode, which breaks the
  session-level advisory lock that `sqlx::migrate!` takes at startup. With at
  most 5 connections per instance (`crates/server/src/main.rs`), you don't need
  the pooler. If you ever switch the app to it, keep the direct URL for
  migrations.
- **Scale-to-zero:** Neon suspends idle compute after 5 minutes. The first
  request after it wakes takes a few hundred ms extra.
- **Neon branches** are useful for preview environments, or for testing a
  migration against a copy of production data before you run it for real.

### Local development against the `dev` branch

The repo is linked to the Neon project with the `neon` CLI (`neon init`). The
link lives in the git-ignored `.neon`; `neon checkout <branch>` switches it and
writes that branch's connection strings into the git-ignored `.env.local`. The
production branch's URL belongs only in Railway's variables, never in a file.

The server doesn't read `.env.local`, so the URL has to be passed in as
`DATABASE_URL`. `dev/neon-database-url.sh` prints it: the direct URL, switched
to `verify-full` and without `channel_binding`. The Makefile wraps it:

```sh
neon checkout dev   # once; refreshes .env.local
make run-neon       # server against Neon
make seed-neon      # fake data into the Neon dev branch
```

Without `DATABASE_URL` the server still uses the local docker compose `db`.
The startup log says which one it got, for example
`Connected to Postgres at localhost:5432/tulsi_test_db` or
`Connected to Postgres at ep-….eu-west-2.aws.neon.tech:5432/neondb` (host,
port and database only, never the user or password).
Tests always use the local `db-test`: each test truncates every table, so never
point `TEST_DATABASE_URL` at Neon.

## Railway setup

Configure the service in the Railway dashboard. Railway's `railway.toml` /
`railway.json` files are deprecated (legacy services keep working until
2027-01-01) and their replacement is a TypeScript file, `.railway/railway.ts`,
so the repo keeps no Railway config for now.
([config as code](https://docs.railway.com/reference/config-as-code))

1. **Create the project** from the GitHub repo. Railway finds the `Dockerfile`
   and builds it. Pick the region from the table above. Connect the repo
   through Railway's GitHub App (install it on your account with access to the
   repo), not by pasting the repo URL. The repo is public, so a pasted URL
   builds fine, but Railway then gets no push notifications: the service's
   Source settings show "Auto deploy unavailable" and "Could not load
   branches", and new commits only deploy through **Check for updates**
   (seen on the first deploy, 2026-12-13).
2. **Deploys:** GitHub Actions deploys, not Railway. Keep the service's branch
   **disconnected** (Settings → Source) in every environment, or Railway also
   deploys each push to `main` by itself, without waiting for the tests.
   - **Staging:** `.github/workflows/deploy-staging.yml` runs on every push to
     `main`: first `ci.yml` (formatting, clippy, every test), then
     `railway up`, which uploads that commit for Railway to build.
   - **Production:** `.github/workflows/release.yml` runs when a `v*` tag is
     pushed. See [Releasing](#releasing).
   - **Tokens:** the GitHub environments `staging` and `production` each have a
     `RAILWAY_TOKEN` secret, a Railway project token (Project Settings →
     Tokens) that works for one Railway environment only. `production` also has
     `NEON_API_KEY`, and the variable `NEON_PROJECT_ID`. To replace a token,
     create a new one, update the secret, then delete the old one. The token
     alone decides where a deploy goes, so both workflows first ask Railway
     which environment it is for, and stop if it is the wrong one.

   ([deploying with the CLI](https://docs.railway.com/cli/deploying))
3. **Variables** (service → Variables):
   - `DATABASE_URL`: Neon direct URL with `?sslmode=verify-full`. Required:
     the server refuses to start without it.
   - `JWT_SECRET`: a private random value, different in each environment.
     Required: the server refuses to start without it, or with the public dev
     secret.
   - `CORS_ALLOWED_ORIGINS`: every address the web client is served from, see
     [Domains and cookies](#domains-and-cookies). Production is
     `https://app.tulsi.work,https://www.tulsi.work,http://localhost:5173`.
   - `PORT=8080`: set it explicitly. Railway's docs don't say whether it
     injects `PORT`, so don't rely on it, and point the domain at port 8080.
   - `METRICS_ENABLED=false` and `API_DOCS_ENABLED=false`: see
     [`/metrics` and the API docs are off](#metrics-and-the-api-docs-are-off)
   - Leave `COOKIE_SECURE` unset; it defaults to `true`, which is correct
     because Railway serves HTTPS.
   - Leave `REGISTRATION_ENABLED` unset to keep registration closed: nobody
     can create an account, and existing Users still log in. Set it to `true`
     (Railway redeploys) to let someone register, then remove it again.
4. **Keep it always on.** Don't enable *Serverless* (app sleeping). It also
   wouldn't work well here: Railway decides a service is idle by watching its
   outbound traffic, including database connections, which the sqlx pool
   keeps open. ([app sleeping](https://docs.railway.com/reference/app-sleeping))
5. **Spending cap:** set it as described in
   [Cost and the spending cap](#cost-and-the-spending-cap) before the first
   deploy.

### Migrations

Migrations run on startup, which is fine. Railway's `preDeployCommand` would be
the cleaner place, but it needs a binary mode that only migrates and exits,
which the server doesn't have yet.
([pre-deploy](https://docs.railway.com/deployments/pre-deploy-command))

### Releasing

1. Try the change on staging. If the release has a migration that changes,
   deletes or restricts existing data, then also try it on current data: reset
   the `staging` Neon branch, which deletes everything on staging. A migration
   that only adds something doesn't need this.

   ```sh
   neon branches reset staging --parent
   ```

   Then re-run the latest `deploy-staging` workflow in GitHub, which runs the
   migrations again, and check in Railway that the new deployment is active.
2. Tag the commit on `main` and push the tag, or create a GitHub Release with a
   new tag. Tags are dates; add `.2` for a second release on the same day.

   ```sh
   git switch main && git pull
   git tag v2026.12.27 && git push origin v2026.12.27
   ```

3. The `release` workflow refuses a tag that isn't on `main`, runs every check,
   then waits. Approve it in GitHub under Actions.
4. It creates a restore point, the Neon branch `pre-<tag>-<time>`, deploys the
   commit to Railway, and waits until production runs it. See
   [Which version is running](#which-version-is-running).

Restore points delete themselves after 7 days, because Neon Free allows 10
branches in all. If a release fails because there are too many, delete the
oldest `pre-*` branches (`neon branches list`, `neon branches delete <name>`).
Neon Free only goes back 6 hours on its own, so after that a restore point is
the only copy.

### Rollback

A rollback brings back older code. The database keeps its newer schema, which
is safe as long as every migration follows
[ADR 0008](adr/0008-rollbacks-run-older-code-on-the-newer-schema.md).

1. **Small bug, Tulsi still works:** don't roll back. Fix it and release again.
2. **Tulsi is broken:** go back to the last good release, in one of two ways.
   Then fix the problem and release again.
   - **Fastest:** in Railway, open the `production` environment, find the last
     good deployment under Deployments, and choose **Rollback** in its
     three-dot menu. It reuses that deployment's image and variables, so there
     is no build or test run to wait for. Railway only offers it while it still
     keeps the image.
     ([deployment actions](https://docs.railway.com/deployments/deployment-actions))
     Check [which version is running](#which-version-is-running) afterwards.
   - **Otherwise:** in GitHub, Actions → `release` → Run workflow, and choose the
     older tag under "Use workflow from". It runs the checks, waits for
     approval and builds the code again.
3. **Data was damaged:** roll back the code first, so it stops. Then restore the
   data from Neon, from the `pre-<tag>-<time>` branch made before the release,
   or from a point in the last 6 hours. **This loses everything Users wrote
   after that point**, so if only some rows are damaged, copy those from the
   restored branch instead.

- Go back one release at a time. Across several, check each migration between
  them against the ADR.
- Deployments from before ADR 0008 can't start on a database with newer
  migrations, so they are only safe if no migration ran since.

### Which version is running

`GET /version` answers with the release (the tag) and the Git commit the server
was built from. It needs no Session and doesn't touch the database:

```sh
curl https://api.tulsi.work/version
# {"commit":"<the full commit hash>","release":"v2027.01.02"}
```

`release` is `null` on staging, which deploys every merge to `main` before it has
a tag.

`/health` doesn't show this. If a deploy fails to start or goes to the wrong
environment, the old version keeps running and answers `/health` with `200 ok`.
That hid a wrong Railway token from 2026-12-26 to 2027-01-01 (TUL-058).

After each deploy, both workflows ask `/version` for up to 7 minutes and fail
unless it answers with the deployed commit, and in production also the release.
Then they check `/health`. So a green run means that this version answers at that
address and reaches its database, with two exceptions:

- **Deploying the version that is already running**, such as re-running
  `deploy-staging` after a reset, or the same tag's release: the old deployment
  passes the check too. Look in Railway for the new one.
- **Releasing a tag from before this check**, to roll back: GitHub runs the
  workflow as it was in that tag, so nothing checks the version, and the run
  doesn't say so. Versions before `v2027.01.01.2` have no `/version` and answer
  `401` there. Look in Railway's `production` environment for the new deployment.

`v2027.01.01.2` itself answers with only the commit, as plain text. A `commit`
of `null` means the image wasn't built by these workflows.

### Health check

Railway runs the health check only while a deploy goes live, not afterwards, so
setting the health check path to `/health` is safe: it confirms the new
version can reach Neon before traffic switches to it, and doesn't keep Neon
awake. ([healthchecks](https://docs.railway.com/deployments/healthchecks))

External uptime monitors are different: one calling `/health` every few minutes
keeps Neon awake all month and uses up the Free plan's compute hours. Point
them at **`/livez`**, which returns `200 ok` without touching the database.
[`OBSERVABILITY.md`](../OBSERVABILITY.md#livez-and-health) explains when to
use which.

### `/metrics` and the API docs are off

Both are public routes, so on Railway anyone could read them. Railway can't
block a path; its domain forwards every request to the app. So the app leaves
them out when `METRICS_ENABLED=false` and `API_DOCS_ENABLED=false`, and they
answer like any unknown path.

- **`/metrics`:** nothing scrapes production yet. To collect production
  metrics later, protect it instead of turning it off (for example a
  `METRICS_TOKEN` the scraper sends as a bearer token), since a Cloudflare rule
  wouldn't cover the `*.up.railway.app` address.
- **`/swagger-ui` and `/api-docs/openapi.json`:** the web client downloads the
  spec from a local server (`pnpm api:spec`), so production doesn't need them.

Why, the alternatives, and how to turn them back on:
[ADR 0006](adr/0006-production-turns-off-metrics-and-api-docs.md).

## Redis: not needed at launch

Redis is optional and only holds the task cache. Refresh tokens and everything
else about auth live in Postgres. With `REDIS_URL` unset, the server reads
everything from Postgres, so the only difference is speed. Launch without it,
and add it only if the metrics show slow reads. If Redis goes down, the app
falls back to Postgres quickly, so the worst case is slower responses.

If you add it later, use Railway's Redis template in the same project. It is
reachable over the project's private network, and it's billed for RAM like any
service, so it counts toward the spending cap.
([Redis](https://docs.railway.com/databases/redis))

**TLS caveat:** the `redis` crate is built with only `tokio-comp` and
`connection-manager`, so it has no TLS. A `rediss://` URL won't connect.
Railway's private Redis URL is probably plain `redis://`, but that isn't
confirmed. If you need TLS, add the `tokio-rustls-comp` feature to the `redis`
dependency.

## Domains and cookies

### The problem

Two separate browser rules are involved, and the server only controls one of
them.

- **CORS** decides whether the frontend's JavaScript may call the API and read
  the response. The server controls it fully through `CORS_ALLOWED_ORIGINS`,
  and credentialed requests are already allowed. This part works with any
  domains.
- **SameSite** is a rule on the cookie. It decides whether the browser attaches
  the cookie to a request at all, and the browser checks it before CORS is
  involved. The refresh cookie is `SameSite=Strict`
  (`crates/api/src/refresh_cookie.rs`), so it is only sent when the page and the
  API are on the same **site**.

"Site" is broader than "origin". It means the registrable domain:

| Frontend | API | Same origin? | Same site? |
|---|---|---|---|
| `app.example.com` | `api.example.com` | ❌ | ✅ cookie sent |
| `tulsi.vercel.app` | `tulsi-api.up.railway.app` | ❌ | ❌ cookie **not** sent |
| `a.up.railway.app` | `b.up.railway.app` | ❌ | ❌ also not sent |

The last row surprises people. Hosting domains like `vercel.app` are on the
Public Suffix List, so each subdomain counts as its own site, just like two
unrelated domains. Whether `up.railway.app` is on the list wasn't checked, but
the cookie rule needs one domain you own either way.

**What you'd see:** login works, because the access token travels in the
`Authorization` header and isn't a cookie. Then after 15 minutes, or on a page
reload if the token is kept in memory, `/auth/refresh` gets no cookie, returns
401, and the user is logged out. Nothing shows up as a CORS error, which makes
it hard to debug.

### Why the server can't fix it

The server could change the cookie to `SameSite=None; Secure`, which tells the
browser to send it cross-site. That has two problems:

1. **Browsers block third-party cookies anyway.** Safari blocks them by default,
   Firefox isolates them per site, and Chrome lets users block them. A cookie
   for the API's host used from a page on `vercel.app` is a third-party cookie,
   so refresh would still break for many users however the server is
   configured.
2. **It weakens CSRF protection.** Right now `Strict` is what stops other sites
   from triggering `/auth/refresh` or `/auth/logout`. With `None` you'd need
   separate CSRF protection.

The other option is proxying `/api/*` through the frontend host so the browser
sees a single origin. It works, but the browser would request
`/api/auth/refresh`, which doesn't match the cookie's `Path=/auth`, so the
cookie wouldn't be sent. You'd have to change the cookie path or have the proxy
keep the paths unchanged.

### The chosen fix: one domain you own

Serve the frontend at `app.example.com` and the API at `api.example.com`. They
are the same site, so the `Strict` cookie is sent, and the existing CORS config
covers the different origins.

No backend code changes are needed: the refresh cookie has no `Domain`
attribute, so it belongs to `api.example.com` only, which is what you want.

Steps (swap in the real domain for `example.com`):

1. **Buy the domain** on Cloudflare Registrar, which sells at cost and includes
   DNS. A `.com` costs about $10/year.
2. **Point `api.example.com` at Railway.** In the service's Settings →
   Networking, add `api.example.com` as a custom domain with target port 8080.
   Railway shows a **CNAME** and a **TXT** record; create both in Cloudflare
   DNS (both are required). Railway then issues the certificate.
   - Simplest: set the CNAME to **DNS only (grey cloud)**.
   - If you want the orange cloud (for example to block `/metrics` at the
     edge), set Cloudflare's SSL/TLS mode to **Full**. "Full (Strict)" doesn't
     work with Railway, and "Flexible" causes redirect loops.
   ([working with domains](https://docs.railway.com/networking/domains/working-with-domains),
   [SSL troubleshooting](https://docs.railway.com/networking/troubleshooting/ssl))
3. **Point `app.example.com` at the frontend host.** In the host's dashboard
   (Vercel, Netlify, Cloudflare Pages, etc.), add it as a custom domain and
   create the DNS record it shows you. The bare domain `example.com` works too;
   either is the same site as `api.example.com`.
4. **Configure the backend.** Set the Railway variable
   `CORS_ALLOWED_ORIGINS=https://app.example.com`. To keep local development
   working against the deployed API, list both origins:
   `https://app.example.com,http://localhost:5173`. If the frontend is served
   from more than one address (say `www.example.com` as well), list each one:
   an origin is the full address, so allowing `app` doesn't allow `www`.
5. **Configure the frontend.**
   - Set the API base URL to `https://api.example.com`. Don't use the
     `up.railway.app` address, or you're cross-site again.
   - Requests that should carry the cookie need `credentials: "include"`. That's
     at least `/auth/login`, `/auth/register`, `/auth/refresh` and
     `/auth/logout`. Setting it on all requests is simplest.
6. **Check it works.** In the browser's DevTools, after logging in on
   `https://app.example.com`:
   1. **Application → Cookies → `https://api.example.com`** should show
      `refresh_token` with `HttpOnly`, `Secure`, `SameSite=Strict` and
      `Path=/auth`.
   2. **Network tab:** the `/auth/refresh` request should include the `Cookie`
      header and get a 200.
   3. Reload the page. You should stay logged in.

**Use `app.example.com` everywhere.** If someone opens the frontend at its
default host URL (e.g. `tulsi.vercel.app`), the cookie isn't sent and they're
back to the original problem. Most hosts can redirect their default URL to the
custom domain; turn that on.

Neon isn't affected by any of this. The server connects to it directly, and the
browser never sees that connection.
