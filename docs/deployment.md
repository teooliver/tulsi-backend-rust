# Deployment Plan: Fly.io + Neon

Status: **planned, not yet done.** These notes cover deploying the server to
[Fly.io](https://fly.io) with Postgres hosted on [Neon](https://neon.com).

The app is mostly ready for this already. It reads `PORT` and `DATABASE_URL`
from the environment, shuts down cleanly on SIGTERM, runs without Redis, and
has a multi-stage `Dockerfile` that Fly can build.

## Before deploying

### Blocker: Postgres needs TLS

Neon only accepts TLS connections. The `sqlx` dependency in the root
`Cargo.toml` has no TLS feature, so connecting with `?sslmode=require` fails at
startup. Add `tls-rustls`:

```toml
sqlx = { version = "0.8", features = ["runtime-tokio", "tls-rustls", "postgres", "uuid", "chrono", "json", "migrate"] }
```

### Neon setup

- **Use Neon's direct connection URL, not the pooled (`-pooler`) one.** The
  pooled URL goes through PgBouncer in transaction mode, which breaks the
  session-level advisory lock that `sqlx::migrate!` takes at startup. With at
  most 5 connections per instance (`crates/server/src/main.rs`), you don't need
  the pooler. If you ever switch the app to it, keep the direct URL for
  migrations.
- **Put Fly and Neon in the same region**, e.g. Neon `aws-eu-central-1` with Fly
  `fra`, or Neon `aws-us-east-1` with Fly `iad`. Most handlers run several
  queries per request, so the distance between them adds up quickly.
- **Scale-to-zero:** Neon suspends idle compute to save money. The first request
  after it wakes takes a few hundred ms extra.
- **Neon branches** are useful for preview environments, or for testing a
  migration against a copy of production data before you run it for real.

### Fly setup

- **Health check:** `/health` pings the database. A Fly health check calling it
  every 15s would keep Neon awake all the time (and you'd pay for those compute
  hours). Either check a path that doesn't touch the database, check less often,
  or accept that cost.
- **Migrations** run on startup. That is safe with several instances when using
  Neon's direct URL, because the migration lock stops two instances from
  migrating at once. Fly's `release_command` is a cleaner option for later.
- **Secrets** (`fly secrets set ...`):
  - `DATABASE_URL`: Neon direct URL with `?sslmode=require`
  - `JWT_SECRET`: without it the server falls back to the public dev secret
  - `CORS_ALLOWED_ORIGINS`: see [Domains and cookies](#domains-and-cookies)
  - Leave `COOKIE_SECURE` unset; it defaults to `true`, which is correct because
    Fly serves HTTPS.
- **`/metrics` is public.** Once deployed, anyone can read it. Block it at the
  edge or put it behind auth.

## Redis: not needed at launch

Redis is optional and only holds the task cache. Refresh tokens and everything
else about auth live in Postgres. With `REDIS_URL` unset, the server reads
everything from Postgres, so the only difference is speed.

If Fly and Neon are in the same region, each Postgres query takes about
1–2 ms, so a cache gains little. Launch without it, and add it only if the
metrics show slow reads. If Redis goes down, the app falls back to Postgres
quickly, so the worst case is slower responses.

If you add Redis later, there are two ways:

1. **Upstash through Fly** (`fly redis create`). It's managed, there's a free
   tier, and the instance is reachable over Fly's private network. Upstash bills
   per command, and each task write deletes several keys (see
   `docs/redis-caching.md`), so writes cost several commands each.
2. **Self-host on a Fly Machine** using the `redis:7` image. If you only use it
   as a cache you can skip the volume, since losing it just means cache misses.
   It's cheap, but you maintain it yourself.

**TLS caveat:** the `redis` crate is built with only `tokio-comp` and
`connection-manager`, so it has no TLS. A `rediss://` URL, which public Upstash
endpoints use, won't connect. Fly's private-network Upstash URL is probably
plain `redis://`, but that isn't confirmed. If you need TLS, add the
`tokio-rustls-comp` feature to the `redis` dependency.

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
| `tulsi.vercel.app` | `tulsi-api.fly.dev` | ❌ | ❌ cookie **not** sent |
| `a.fly.dev` | `b.fly.dev` | ❌ | ❌ also not sent |

The last row surprises people. `fly.dev` and `vercel.app` are on the Public
Suffix List, so each subdomain counts as its own site, just like two unrelated
domains.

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
   for `fly.dev` used from a page on `vercel.app` is a third-party cookie, so
   refresh would still break for many users however the server is configured.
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

1. **Buy the domain.** Any registrar works. Cloudflare Registrar and Porkbun
   sell at cost with no markup and include free DNS. A `.com` costs about
   $10/year.
2. **Point `api.example.com` at Fly.**
   ```sh
   fly certs add api.example.com
   ```
   Fly then tells you which DNS records to create: usually a CNAME `api` →
   `<your-app>.fly.dev`, or A/AAAA records with the IPs from `fly ips list`.
   After adding them, run `fly certs check api.example.com` until it shows the
   certificate as issued (Let's Encrypt, usually within a few minutes).
   If the DNS is on Cloudflare, set the record to **"DNS only" (grey cloud)**.
   Cloudflare's proxy can block Fly from issuing the certificate.
3. **Point `app.example.com` at the frontend host.** In the host's dashboard
   (Vercel, Netlify, Cloudflare Pages, etc.), add it as a custom domain and
   create the DNS record it shows you. The bare domain `example.com` works too;
   either is the same site as `api.example.com`.
4. **Configure the backend.**
   ```sh
   fly secrets set CORS_ALLOWED_ORIGINS=https://app.example.com
   ```
   To keep local development working against the deployed API, list both
   origins: `https://app.example.com,http://localhost:5173`.
5. **Configure the frontend.**
   - Set the API base URL to `https://api.example.com`. Don't use the `fly.dev`
     address, or you're cross-site again.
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
