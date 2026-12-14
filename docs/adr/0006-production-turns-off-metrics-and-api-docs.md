---
status: accepted
---

# Production turns off `/metrics` and the API docs

`/metrics`, `/swagger-ui` and `/api-docs/openapi.json` are public routes, and on Railway anyone who finds the `*.up.railway.app` address can read them. Railway can't block a path: its domain forwards every request to the app. For now nothing uses them in production. No Prometheus scrapes production, and the web client downloads the OpenAPI spec from a local server (`pnpm api:spec`). So, for security, we decided the app leaves them out in production: `METRICS_ENABLED=false` and `API_DOCS_ENABLED=false` in Railway's variables (`api::ExposedEndpoints`, read in `crates/server/src/main.rs`). Both default to on, so local development, the local and homelab Prometheus, and `pnpm api:spec` work unchanged.

This is a stopgap that we expect to revisit, most likely once we want production metrics.

## Considered Options

| Approach | How it works | Why not now |
|---|---|---|
| **Turn them off with an env var (chosen)** | `build_app()` doesn't add the routes, so they answer like any unknown path | — |
| **Leave them public** | No change | `/metrics` shows every route with its traffic, error rate and response times; the spec lists every endpoint and payload. Neither exposes user data, but there's no reason to hand them out while nobody needs them |
| **Bearer token for `/metrics`** (`METRICS_TOKEN`) | `/metrics` answers only with `Authorization: Bearer <token>`; Prometheus and Grafana Alloy can send one when scraping | The right choice once something scrapes production. Nothing does yet, and it doesn't suit Swagger: a browser can't send a bearer header when you open a page |
| **HTTP Basic Auth for Swagger** | The browser asks for a username and password | Only worth it if someone needs the docs in production, e.g. a teammate without a local server |
| **Block at Cloudflare** | A WAF rule on `api.<domain>/metrics` | Needs a custom domain proxied through Cloudflare, which we don't have yet, and doesn't cover the `*.up.railway.app` address, which keeps working |

## Consequences

- A turned-off route answers exactly like a path the server doesn't have: `401` without a token (unknown paths fall through to the `require_auth` group) and `404` with one. `crates/api/tests/http_exposed_endpoints_test.rs` checks this.
- Production has no per-route request counts, error rates or response times, only what Railway's dashboard shows for the container (CPU, memory, network). `docs/deployment.md` planned to check the Amsterdam–London database latency with these metrics; that needs another way (or the token option) now.
- The defaults are on, so a production deploy that forgets the variables, or misspells one (the first deploy had `METRICS_ENABLE`), exposes the routes again. The startup log says which are on (`Public /metrics: off. API docs …: off.`), and an unset variable logs a warning. Local runs set both to `true` (`make run`, docker compose) so the warning only appears where nobody chose.
- **To collect production metrics:** add a `METRICS_TOKEN` check to `/metrics`, set the token in Railway and in the scraper, then set `METRICS_ENABLED=true`. **To use Swagger in production:** set `API_DOCS_ENABLED=true`, ideally behind Basic Auth. Update this ADR (status `superseded`) when either happens.
