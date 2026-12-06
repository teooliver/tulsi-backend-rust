# Hosting Options for the API

Status: **decided: Railway** (2026-12-06). The deployment steps are in
[`deployment.md`](deployment.md). Prices and plans were checked on
**2026-12-06** against the providers' own pricing pages and docs. They change
often, so re-check before relying on them.

## Decision

**Railway Hobby**, with a $10 hard usage limit.

The deciding requirement came after the comparison below was written: **a
mistake must never cost more than a set amount; the service should shut down
instead.** Of the platforms here, only Railway lets you set a hard limit that
takes the workloads offline when reached
([cost control](https://docs.railway.com/reference/usage-limits)). Fly.io,
the original top pick, has no cap: "On Pay As You Go, there's no cap", spend
alerts "don't stop anything", and going over the Free plan's $5 moves the org
to Pay As You Go "so nothing stops"
([cost management](https://docs.fly.io/about/cost-management),
[free plan](https://docs.fly.io/about/free-plan)). Render documents a spend
limit only for build minutes ([FAQ](https://render.com/docs/faq)).

Accepted trade-off: Railway has no EU region next to Neon (Amsterdam vs
Frankfurt/London), so in Europe each query is a few ms slower than it would be
on Fly. In the US, Railway's Virginia region matches Neon `aws-us-east-1`.

Railway's `railway.toml`/`railway.json` are deprecated in favour of a
TypeScript file (`.railway/railway.ts`), so the service is configured in the
dashboard for now ([config as code](https://docs.railway.com/reference/config-as-code)).

The rest of this document is the original comparison, kept for reference.

Fixed inputs: Postgres on Neon, domain and DNS on Cloudflare, frontend at
`app.<domain>` and API at `api.<domain>` (see [`deployment.md`](deployment.md)
for why). Hobby traffic, and cost matters most.

## Original recommendation (before the spending-cap requirement)

**Top pick: Fly.io**, in `iad` (next to Neon `aws-us-east-1`) or `fra` (next to
Neon `aws-eu-central-1`).

- Fly launched a new Free plan on 2026-11-23: with a card on file you get $5 of
  usage every month, and that covers an always-on `shared-cpu-1x` Machine.
  A 256 MB Machine is $2.19/month and 512 MB is $3.69/month in `iad`, so this
  app should cost **$0** as long as you stay under $5.
- It is also what `deployment.md` already plans for. The plan still applies,
  so no extra work.
- You control the health check fully, so you can keep it from waking Neon.

The catch: if usage goes over $5, **the whole month is billed from the first
cent**, not just the part above $5. Upstash Redis and dedicated IPv4 are not
part of the Free plan.

**Runner-up: Railway Hobby** ($5/month, which includes $5 of usage), in its
Virginia region.

- It bills for RAM and CPU actually used, not what you reserve, so an idle Rust
  binary costs little and $5 is the realistic total.
- It has a pre-deploy command for migrations, and its health check runs only at
  deploy time, so it never keeps Neon awake.
- Redis is a one-click service on the same private network.
- Fewer regions than Fly, and no EU region next to Neon (Railway's EU region is
  Amsterdam, Neon's are Frankfurt and London).

**Why not the others, in one line each:**

- **Render**: best region match with Neon, but $7/month for the smallest always-on
  instance, and its health checks run every few seconds (they would keep Neon
  awake unless you add a path that doesn't touch the DB). The free tier sleeps
  after 15 minutes and takes about a minute to wake.
- **Google Cloud Run**: probably free if you scale to zero, but custom domains
  are awkward. The built-in domain mapping is Preview, "not production-ready",
  and missing from Frankfurt. The recommended route is a load balancer, which
  costs extra.
- **Koyeb**: new users must take the $29/month Pro plan since the Mistral
  acquisition.
- **Northflank**: comparable price ($2.70/month for 256 MB) but a free Sandbox
  that "should not be used for production", and less clear region list.
- **Hetzner VPS**: cheap in Germany/Finland, but its US servers now cost
  €17.99/month after the 2026 price rises, the cheapest EU line is sold out, and
  you take on OS patching and TLS yourself.
- **Cloudflare Containers**: $5/month minimum, no way to pin the container near
  Neon, no always-on mode, 1–3 s cold starts, and you'd have to write a Worker
  in front of the Rust binary.
- **AWS App Runner**: closed to new customers since 2026-04-30.

## Comparison

Prices are per month for one small always-on instance unless noted. "Neon
match" means a region in the same city or metro as a Neon AWS region, based on
the city names the providers publish (latency was not measured).

| Platform | Cost, ~256–512 MB always-on | Free / scale-to-zero | Dockerfile | Neon match | Redis on platform | Cloudflare DNS | Migrations hook | Ops |
|---|---|---|---|---|---|---|---|---|
| **Fly.io** | $2.19 (256 MB) / $3.69 (512 MB), `iad` price; covered by Free plan's $5 credit | Free plan $5/mo with card; autostop, ~2 s cold start | Yes | `iad`, `fra`, `lhr`, `sin`, `syd`, `gru` | Upstash via `fly redis` (paid extension), or self-host | Grey cloud simplest; orange works with TXT + Full/Strict | `release_command` | Low |
| **Railway** | $5 plan fee, includes $5 usage; billed on actual use | Free plan sleeps after 5–10 min idle, no custom domains | Yes (auto-detected) | Virginia, Singapore | Redis template, private network | Orange OK in **Full** mode, not Full (Strict) | `preDeployCommand` | Low |
| **Render** | $7 (0.5 CPU / 512 MB) | Free 512 MB, sleeps after 15 min, ~1 min wake | Yes | Virginia, Ohio, Oregon, Frankfurt, Singapore | Key Value: free 25 MB, $10 for 256 MB | Grey until cert issued, then orange OK in Full | Pre-deploy (paid only) | Low |
| **Koyeb** | $29 Pro plan fee (includes $10 compute) for new users | Free instance exists, but new sign-ups need a paid plan | Yes (not re-checked) | `WAS` / `aws-us-east-1`, `FRA`, `SIN` | Not on pricing page | Not checked | Not checked | Low |
| **Cloud Run** | ~$10 with 1 min instance (idle rates); ~$0 scale-to-zero within free tier | Yes, scale-to-zero is the default | Yes (any container image) | `us-east4`, `us-west1`, `europe-west3`, `europe-west2`, `asia-southeast1`, … | Memorystore (not checked) | Domain mapping is Preview and not in Frankfurt; else load balancer | No native hook; Cloud Run job | Medium |
| **Northflank** | $2.70 (`nf-compute-10`, 0.1 vCPU / 256 MB), $5.40 (512 MB) | Sandbox: 2 services, "not for production", card required | Yes | `europe-west-frankfurt`, `us-east-ohio` | Redis addon (price not listed) | Grey until verified; Full (Strict) recommended | Release flow job | Low–medium |
| **Hetzner VPS** | €5.49–6.49 (CPX02, 1 vCPU / 1 GB, Finland/Germany); €17.99 (CPX11, Ashburn) | No | Docker on the box (Kamal / Coolify) | `ash` (Ashburn), `hil` (Oregon), `sin` | Self-host `redis:7` on the same box | Anything; you run TLS | Whatever you script | **High** (you patch the OS) |
| **Cloudflare Containers** | $5 Workers Paid + usage | No free tier; sleeps on inactivity, 1–3 s cold start | Yes | **No region pinning** (only broad areas like ENAM) | Not on platform | Native | Not checked | Medium (needs a Worker) |
| **DigitalOcean App Platform** | $5 (1 shared vCPU / 512 MiB) | Free tier is static sites only | Yes (not re-checked) | `FRA`, `LON`, `SGP`, `SYD`; US East is NYC/RIC/ATL, not Virginia | Not checked | Not checked | `PRE_DEPLOY` job | Low |

## Fly.io (baseline)

**Pricing.** Started Machines in `iad`/`ewr`: `shared-cpu-1x` 256 MB $2.19,
512 MB $3.69, 1 GB $6.70 per month. "Other regions vary"; the `fra` price was
not checked. Stopped Machines cost $0.15/GB/month of rootfs. Egress is
$0.02/GB in North America and Europe; inbound is free. Shared IPv4 is free,
dedicated IPv4 is $2/month. First 10 certificates are free. No platform fee.
([pricing](https://docs.fly.io/about/pricing))

**Free plan** (announced 2026-11-23,
[changelog](https://fly.io/changelog/introducing-the-free-plan/)): without a
card, a one-time $1 credit that expires after 7 days. With a card, $5 of usage
every month. Limits: up to 3 Machines, no performance Machines, no dedicated
IPv4, no static egress IPs, no extensions (Upstash is an extension). If you go
over, "the whole month's usage is billed at standard rates from the first cent,
not just the usage above $5", and the org moves to Pay As You Go.
([free plan](https://docs.fly.io/about/free-plan))

So one 256 MB or 512 MB Machine plus a few GB of egress fits under $5. Two
512 MB Machines ($7.38) would not, and would make the whole month billable.

**Docker.** Builds from the existing `Dockerfile`. Build limits were not checked.

**Regions.** `iad` (Ashburn), `fra` (Frankfurt), `lhr` (London), `sin`,
`syd`, `gru` share a city with Neon's `aws-us-east-1`, `aws-eu-central-1`,
`aws-eu-west-2`, `aws-ap-southeast-1`, `aws-ap-southeast-2` and
`aws-sa-east-1`. Neon's Ohio (`aws-us-east-2`) and Oregon (`aws-us-west-2`)
have no Fly region in the same city.
([Fly regions](https://docs.fly.io/reference/regions),
[Neon regions](https://neon.com/docs/introduction/regions))

**Redis.** Upstash via `fly redis create`: pay-as-you-go at $0.20 per 100k
requests, or fixed plans from $10/month. The docs show a `redis://` private URL
on a private IPv6 address, which suggests no TLS is needed, but the page doesn't
say so outright. ([Upstash on Fly](https://docs.fly.io/upstash/redis/)) Not
available on the Free plan. Self-hosting `redis:7` on a second Machine is the
free-plan option (it counts toward the 3-Machine limit).

**Custom domain with Cloudflare.** `fly certs add api.<domain>`, then a CNAME to
`<app>.fly.dev` (or A/AAAA). With the orange cloud on, add the `_fly-ownership`
TXT record and set SSL mode to Full or Full (Strict); Flexible causes redirect
loops. ([custom domains](https://docs.fly.io/networking/custom-domain/)) DNS
only (grey cloud) is the simplest and is what `deployment.md` already says.

**Always-on / cold start.** `auto_stop_machines` defaults to `"off"`. If you turn
on `"stop"`, a cold start "takes about 2 seconds or more"; `"suspend"` resumes
in "a few hundred milliseconds".
([autostop](https://docs.fly.io/launch/autostop-autostart/)) For $2–4/month it
is simpler to keep one Machine running.

**Networking.** Outbound connections to Neon over the internet work as normal;
static egress IPs are not on the Free plan, but Neon doesn't need them.

**Ops.** `fly deploy`, `fly logs`, `fly secrets set`. Deploy strategies:
`rolling` (default), `bluegreen`, `canary`, `immediate`. `release_command` runs
a one-off command in a temporary Machine from the new image before the deploy,
and a non-zero exit fails the deploy.
([fly.toml reference](https://docs.fly.io/reference/configuration/)) This app's
binary always starts the server after migrating, so it can't be used as a
release command yet. Running migrations on startup is fine (see
`deployment.md`).

## Railway

**Pricing.** Hobby is $5/month and includes $5 of usage. Memory is ~$10/GB-month,
CPU ~$20/vCPU-month, egress $0.05/GB, billed per second.
([pricing](https://railway.com/pricing)) Billing is on actual use: "You are only
charged for the resources you actually use".
([plans](https://docs.railway.com/pricing/plans)) An idle Rust server using
tens of MB should stay inside the $5, but that footprint was not measured.

**Free plan.** No card, $5 usage/month, 1 project, up to 3 services of 1 vCPU /
0.5 GB. No custom domains, no region choice, and services sleep after 5–10
minutes without outbound traffic. ([free plan](https://docs.railway.com/pricing/free-plan))
Not usable here because of the custom-domain requirement.

**Docker.** "Railway always builds with a Dockerfile if it finds one".
([config as code](https://docs.railway.com/reference/config-as-code)) "Service
builds are free" ([plans](https://docs.railway.com/pricing/plans)); build
timeouts were not found.

**Regions.** US West (California), US East (Virginia), EU West (Amsterdam),
Southeast Asia (Singapore).
([regions](https://docs.railway.com/reference/deployment-regions)) Virginia
matches Neon `aws-us-east-1`, Singapore matches `aws-ap-southeast-1`. There is
no Frankfurt or London region.

**Redis.** One-click Redis template, private by default on the project's private
network. Exposing it publicly goes through a TCP proxy billed as egress.
([Redis](https://docs.railway.com/databases/redis)) Whether the private
`REDIS_URL` is plain `redis://` was not confirmed. Railway's private network
was IPv6-only in environments created before 2025-10-16; newer ones are dual
stack. ([library configuration](https://docs.railway.com/networking/private-networking/library-configuration))

**Custom domain with Cloudflare.** Add the CNAME and the TXT record Railway
gives you (both required). With the orange cloud, SSL/TLS must be **Full**:
"Full (Strict) will not work as intended". Flexible loops.
([working with domains](https://docs.railway.com/networking/domains/working-with-domains),
[SSL troubleshooting](https://docs.railway.com/networking/troubleshooting/ssl))

**Always-on.** Hobby services are always on. Serverless sleep is opt-in; it
watches *outbound* packets, including database connections, and the first
request after sleep may return a 502.
([app sleeping](https://docs.railway.com/reference/app-sleeping))

**Ops.** Git or CLI deploys, logs and metrics in the dashboard, variables as
secrets. `preDeployCommand` runs in a separate container with the service's
variables and private network; if it fails, the deploy stops.
([pre-deploy](https://docs.railway.com/deployments/pre-deploy-command)) The
health check runs only at deploy time, not afterwards.
([healthchecks](https://docs.railway.com/deployments/healthchecks)) Railway
publishes no uptime SLA. ([Redis HA](https://docs.railway.com/databases/redis-ha))

## Render

**Pricing.** Hobby workspace is $0 + compute. Smallest paid web service: $7/month
for 0.5 CPU / 512 MB. Hobby includes 5 GB bandwidth, then $0.15/GB, and 500
build minutes, then $5 per 1,000. ([pricing](https://render.com/pricing))

**Free tier.** 512 MB free web service. It spins down after 15 minutes with no
inbound traffic and takes "about one minute" to come back; 750 free instance
hours per month; Render "might restart a Free web service at any time".
([free](https://render.com/docs/free)) Pre-deploy commands are for paid services
only. ([deploys](https://render.com/docs/deploys))

**Docker.** Builds from the `Dockerfile` with BuildKit and caches layers.
([docker](https://render.com/docs/docker)) A cold Rust release build of this
workspace uses many build minutes; 500/month may be tight if you deploy often
(not measured).

**Regions.** Oregon, Ohio, Virginia, Frankfurt, Singapore; a service's region
can't be changed later. ([regions](https://render.com/docs/regions)) Every one
of these matches a Neon AWS region, which is the best fit of all platforms here.

**Redis.** Render Key Value: free 25 MB (in-memory only, lost on restart),
$10/month for 256 MB. ([pricing](https://render.com/pricing),
[free](https://render.com/docs/free)) TLS requirement for internal connections
was not checked.

**Custom domain with Cloudflare.** CNAME to the `onrender.com` host, remove AAAA
records ("Render does not yet support IPv6 addresses"), start with DNS only, and
switch to proxied after the certificate is issued if you want. SSL mode Full.
([Cloudflare DNS](https://render.com/docs/configure-cloudflare-dns))

**Health checks.** Render checks "every few seconds" while running.
([health checks](https://render.com/docs/health-checks)) Pointed at `/health`,
that would keep Neon awake permanently (see below).

**Ops.** Zero-downtime deploys, pre-deploy command on a separate instance (deploy
fails if it fails), keeps the last good deploy running on failure.
([deploys](https://render.com/docs/deploys))

## Koyeb

Mistral AI is acquiring Koyeb (announced 2026-02-17). Koyeb's own post: "The
Starter plan will soon be removed and new users will instead need to subscribe
to the Pro, Scale, or Enterprise plan."
([Koyeb blog](https://www.koyeb.com/blog/koyeb-is-joining-mistral-ai-to-build-the-future-of-ai-infrastructure))
The pricing page now lists Pro at $29/month + compute (includes $10 of compute)
and no cheaper plan. ([pricing](https://www.koyeb.com/pricing))

The instance prices themselves are low (eco-nano 256 MB $1.61, nano 256 MB
$2.68), and there is still a free instance (512 MB, Frankfurt or Washington,
scales to zero after 1 hour without traffic).
([instances](https://www.koyeb.com/docs/reference/instances)) Regions include
`FRA`, `WAS`, `SIN`, and `aws-us-east-1`.
([regions](https://www.koyeb.com/docs/reference/regions)) None of that helps a
new account, which needs the $29 plan. Docker, domains and migration hooks were
not researched further.

## Google Cloud Run

**Pricing** (Tier 1 regions, request-based billing, the default): active CPU
$0.000024/vCPU-s, memory $0.0000025/GiB-s, $0.40 per million requests. A
minimum instance that sits idle costs $0.0000025/vCPU-s and $0.0000025/GiB-s.
Free tier: 180,000 vCPU-s, 360,000 GiB-s and 2 million requests per month,
applied as a discount at Tier 1 prices. Instance-based billing is
$0.000018/vCPU-s and $0.000002/GiB-s with a larger free tier.
`europe-west3` (Frankfurt) and `europe-west2` (London) are **Tier 2** (more
expensive); `us-east4` (N. Virginia) is Tier 1. Internet egress has 1 GiB free
in North America per month. ([pricing](https://cloud.google.com/run/pricing))

Rough numbers (my arithmetic from the rates above, Tier 1):

- **Scale to zero:** a hobby API's active time likely stays inside the free tier,
  so ~$0.
- **One warm instance, 1 vCPU / 512 MiB, idle most of the month:**
  2.59M s × ($0.0000025 + 0.5 × $0.0000025) ≈ **$9.70**, before the free tier.
- **Instance-based, always on, 1 vCPU / 512 MiB:** ≈ $49 − $5 free ≈ **$44**.

**Docker.** Deploys any container image. Build service (Cloud Build) limits and
Artifact Registry storage costs were not checked.

**Regions.** `us-east4` (N. Virginia), `us-west1` (Oregon), `us-east5` (Columbus),
`europe-west3` (Frankfurt), `europe-west2` (London), `asia-southeast1`,
`australia-southeast1`, `southamerica-east1` line up with Neon's AWS regions by
city. The connection is cross-cloud (Google → AWS), so expect more latency than
same-provider; not measured.

**Custom domain.** Three options: a global external Application Load Balancer
(recommended), Firebase Hosting, or Cloud Run domain mapping. Domain mapping is
Preview: "Due to latency issues, they are not production-ready". It is only
available in `asia-east1`, `asia-northeast1`, `asia-southeast1`, `europe-north1`,
`europe-west1`, `europe-west4`, `us-central1`, `us-east1`, `us-east4`, `us-west1`.
([custom domains](https://docs.cloud.google.com/run/docs/mapping-custom-domains))
So Frankfurt needs the load balancer (its price was not checked) or Firebase
Hosting. Cloudflare proxy behaviour was not checked.

**Cold start.** Scale-to-zero means cold starts; requests wait "for up to 3.5
times average startup time". Startup CPU boost helps.
([tips](https://docs.cloud.google.com/run/docs/tips/general)) A small Rust
binary starts fast, but here the first request also pays for the TCP + TLS
connection to Neon, running migrations at startup, and possibly a Neon wake-up.

**Health checks.** Default is a TCP startup probe on the port; HTTP probes and
liveness probes are optional. ([probes](https://docs.cloud.google.com/run/docs/configuring/healthchecks))
The default won't touch the database.

**Ops.** IAM, projects and billing accounts are more setup than the others.
No pre-deploy hook; you'd run migrations on startup (as now) or as a Cloud Run
job.

**Redis.** Memorystore would need VPC access; not researched (it's not worth it
for an optional cache).

## Northflank

**Pricing.** `nf-compute-10` (0.1 vCPU / 256 MiB) $2.70/month, `nf-compute-20`
(0.2 vCPU / 512 MiB) $5.40/month (figures from Northflank's instance pages;
the main pricing page only shows from `nf-compute-50`, 0.5 vCPU / 1 GB, $12).
Egress $0.06/GB. Static egress IP gateway $15/month.
([pricing](https://northflank.com/pricing),
[plans](https://northflank.com/docs/v1/application/billing/resource-plans-and-quotas),
[nf-compute-10](https://northflank.com/cloud/northflank/instances/nf-compute-10))

**Free.** Developer Sandbox: 2 services, 2 jobs, 1 addon, up to $20/month of
resources; "A valid payment method is required"; the docs say "it should not be
used for production applications".
([pricing on Northflank](https://northflank.com/docs/v1/application/billing/pricing-on-northflank))

**Regions.** 17, including `europe-west-frankfurt` (matches Neon Frankfurt) and
`us-east-ohio` (matches Neon Ohio). `us-east1` is not tied to a city on the
page, so a Virginia match is unconfirmed.
([managed cloud](https://northflank.com/cloud/northflank))

**Custom domain with Cloudflare.** Proxy must be off while Northflank verifies
the subdomain; turn it on afterwards. Full (Strict) recommended. Cloudflare bot
protection can block certificate renewal unless you add a rule.
([Cloudflare guide](https://northflank.com/docs/v1/application/domains/domain-registrar-guides/add-a-cloudflare-domain-to-northflank))

**Ops.** Builds from Dockerfile, Redis as an addon (price not listed), release
flows can run a migration job before deploy.
([run migrations](https://northflank.com/docs/v1/application/release/run-migrations))
More knobs than Fly or Railway.

## Hetzner Cloud VPS (with Kamal or Coolify)

**Pricing.** Hetzner raised prices twice in 2026: from 2026-04-01 for everyone,
and again from 2026-06-15 for new orders and rescales.
([2026-06 notice](https://www.hetzner.com/pressroom/standardization-and-price-adjustment-of-our-server-products/))
Current Regular Performance prices (incl. IPv4, excl. VAT): CPX02 (1 vCPU AMD,
1 GB, 20 GB disk, 20 TB traffic) €6.49 in Germany, €5.49 in Helsinki.
In the US the smallest is CPX11 (2 vCPU, 2 GB, 1 TB traffic) at **€17.99** in
Ashburn or Hillsboro. ([regular performance](https://www.hetzner.com/cloud/regular-performance/))
The cheaper Cost-Optimized line (CX23 €5.99, CAX11 €6.49) shows "This product
is currently unavailable" for every plan.
([cost-optimized](https://www.hetzner.com/cloud/cost-optimized/)) Primary IPv4
€0.50/month, IPv6 free; you can create servers without IPv4.
([IP pricing](https://docs.hetzner.com/general/infrastructure-and-availability/ipv4-pricing/))

**Regions.** `fsn1`, `nbg1` (Germany), `hel1` (Finland), `ash` (Ashburn),
`hil` (Hillsboro, OR), `sin`. ([locations](https://docs.hetzner.com/cloud/general/locations/))
`ash` matches Neon `aws-us-east-1`, `hil` matches `aws-us-west-2`, `sin`
matches `aws-ap-southeast-1`. The German sites are near Frankfurt but not in
it; Helsinki is not near any Neon region.

**Deploy tooling.**
- **Kamal**: deploys Docker images over SSH to plain Ubuntu servers and installs
  Docker itself. ([Kamal](https://kamal-deploy.org/)) kamal-proxy gets Let's
  Encrypt certificates on a single server with port 443 open; its health check
  polls only during deploys. ([proxy](https://kamal-deploy.org/docs/configuration/proxy/))
- **Coolify**: self-hosted is "Free forever"; Coolify Cloud is $5/month for 2
  servers. ([Coolify pricing](https://coolify.io/pricing/))

**Redis.** Run `redis:7` on the same box (Kamal accessory, Coolify service, or
compose). Plain `redis://` on localhost or a Docker network, so no TLS needed.

**Cloudflare.** You own TLS on the box, so orange or grey cloud both work.
Cloudflare-specific notes weren't checked for Kamal.

**Ops burden: high.** OS updates, SSH hardening, firewall, Docker upgrades,
backups of the box and log shipping are all yours. Fine if you enjoy it; not the
cheapest option for a US deployment any more.

## Cloudflare Containers

GA since 2026-04-13 on the Workers Paid plan.
([changelog](https://developers.cloudflare.com/changelog/post/2026-04-13-containers-sandbox-ga/))

**Pricing.** Workers Paid $5/month includes 25 GiB-hours memory, 375 vCPU-minutes
and 200 GB-hours disk; then $0.0000025/GiB-s memory, $0.000020/vCPU-s CPU.
Smallest instance `lite`: 1/16 vCPU, 256 MiB. Egress $0.025/GB in NA/EU after
1 TB. No free tier. ([pricing](https://developers.cloudflare.com/containers/pricing/))
A `lite` instance kept awake all month uses ~182 GiB-hours, so roughly $5 +
$1.40 + CPU (my arithmetic).

**Why it's a poor fit here.**
- **No region pinning.** Requests go Worker → Durable Object → container, and
  Cloudflare picks the location. You can restrict to broad areas such as `ENAM`
  or `WEUR`, not to a city or AWS region.
  ([placement](https://developers.cloudflare.com/containers/concepts/placement/),
  [architecture](https://developers.cloudflare.com/containers/platform-details/architecture/))
  With several queries per request, distance to Neon matters.
- **No always-on mode.** Containers stop on an inactivity timeout or platform
  events, and "Cloudflare does not guarantee that any container instance will
  run for a set period". Cold starts are "often in the 1-3 second range".
  ([FAQ](https://developers.cloudflare.com/containers/faq/))
- **Extra code.** You need a Worker (JS/TS) and a Durable Object class in front
  of the binary, plus Wrangler config.
- **Outbound TCP** to Neon on 5432 should work when `enableInternet` is on, but
  the docs disagree on the default.
  ([outbound traffic](https://developers.cloudflare.com/containers/platform-details/outbound-traffic/))

The upside is native Cloudflare DNS and TLS, but that's a small win given the
above.

## Others considered

- **AWS App Runner**: "no longer accept new customers starting on April 30,
  2026"; AWS points new users to ECS Express Mode.
  ([App Runner](https://aws.amazon.com/apprunner/)) Out.
- **AWS Lightsail**: container service Nano $7/month (0.25 vCPU, 512 MB); an
  IPv6-only instance $3.50/month (512 MB). ([pricing](https://aws.amazon.com/lightsail/pricing/))
  Runs in AWS regions, so it could share a region with Neon, but an instance
  is a VPS with the same ops burden as Hetzner. Not researched further.
- **DigitalOcean App Platform**: $5/month for 1 shared vCPU / 512 MiB with 50 GiB
  transfer, $0.02/GiB after. ([pricing](https://www.digitalocean.com/pricing/app-platform))
  Has `PRE_DEPLOY` jobs that block the deploy on failure.
  ([migrate from Heroku](https://docs.digitalocean.com/products/app-platform/getting-started/migrate-from-heroku/))
  Regions include FRA, LON, SGP, SYD. In the US East there's NYC, ATL and RIC
  (probably Richmond, Virginia), but nothing listed in Ashburn, where Neon's
  `aws-us-east-1` is. The regions page gives only codes and was last updated
  in 2023.
  ([availability](https://docs.digitalocean.com/products/app-platform/details/availability/))
  A reasonable alternative in Frankfurt, but costs more than Fly's free plan and
  is no better than Railway.

## Health checks and Neon wake-ups

This matters on every platform. `/health` runs a DB query, and Neon's Free plan:

- suspends compute after 5 minutes of inactivity, and on Free this can't be
  changed ([scale to zero](https://neon.com/docs/introduction/scale-to-zero));
- includes 100 CU-hours per project per month, and compute **pauses** when
  they run out ([pricing](https://neon.com/pricing)).

If something calls `/health` more often than every 5 minutes, Neon never
sleeps. At a 0.25 CU compute (assumed to be the smallest size), 24/7 is about
0.25 × 730 ≈ 182 CU-hours, well over 100. **The database would stop partway
through the month.**

Per platform:

- **Fly**: don't point `http_service.checks` at `/health`. Use a TCP check, or
  no check, or add a DB-free route.
- **Render**: checks every few seconds, so leave the health check path unset or
  add a DB-free route.
- **Railway, Kamal**: checks only at deploy time, so `/health` is fine.
- **Cloud Run**: the default TCP startup probe is fine; don't add an HTTP
  liveness probe on `/health`.
- **External uptime monitors** (UptimeRobot etc.) on `/health` have the same
  effect. Point them at a DB-free path or poll rarely.

A DB-free route such as `/livez` that returns 200 would make this simple on any
platform. That's a small code change in `crates/observability` and
`crates/api/src/lib.rs`, not made here.

## What changes in this repo per option

Needed for **every** option: the `tls-rustls` feature on `sqlx`
(now added; see `deployment.md`), and the secrets `DATABASE_URL` (Neon direct URL with
`?sslmode=verify-full`), `JWT_SECRET`, `CORS_ALLOWED_ORIGINS`. All platforms here
set `PORT` or let you set it; the app already reads it.

| Option | Files to add | Notes |
|---|---|---|
| Fly.io | `fly.toml` | `primary_region`, `[http_service] internal_port = 8080`, `force_https`, `auto_stop_machines = "off"`, `min_machines_running = 1`, a check that doesn't hit `/health`. `release_command` only once the binary has a migrate-only mode. |
| Railway (chosen) | nothing; configure in the dashboard (`railway.json`/`railway.toml` are deprecated) | Dockerfile is auto-detected. Health check path `/health` is fine (deploy-time only). `preDeployCommand` needs a migrate-only mode too; until then keep migrating on startup. Set `PORT=8080` explicitly. |
| Render | nothing required (dashboard), optionally a Blueprint file | Don't set the health check path to `/health` without a DB-free route. |
| Cloud Run | nothing; maybe a CI workflow to build and `gcloud run deploy` | Pick a domain-mapping region or plan for a load balancer / Firebase Hosting. |
| Northflank | nothing required | Release flow configured in the UI. |
| Hetzner + Kamal | `config/deploy.yml`, `.kamal/secrets` (kept out of git) | Plus server setup outside the repo. With Coolify, nothing in the repo. |
| Cloudflare Containers | `wrangler.jsonc`, a Worker + Durable Object (TS) | New language and toolchain in the repo. |

Redis stays optional everywhere. If you add it, check whether the URL is
`rediss://`; the `redis` crate here has no TLS feature (see `deployment.md`).

## Not verified

- Fly `fra` Machine prices (only `iad`/`ewr` are listed) and Fly build limits.
- Whether the Upstash URL on Fly's private network needs TLS.
- Whether Railway's private `REDIS_URL` is plain `redis://`, and Railway build
  timeouts.
- Render Key Value TLS on the private network; Render Blueprint details.
- Koyeb Docker/domain/migration features (skipped because of the $29 minimum).
- Cloud Run load balancer price, Cloud Build / Artifact Registry costs, and
  Cloudflare proxy behaviour in front of Cloud Run.
- Northflank `us-east1` location and Redis addon price.
- Kamal or Coolify behaviour behind the Cloudflare proxy.
- Whether Cloudflare Containers allow outbound internet by default (docs
  disagree).
- Neon's smallest compute size on Free, and whether idle open connections (sqlx
  keeps some in its pool) count as activity for scale-to-zero. Neon's page
  doesn't define "inactivity".
- Actual latency between any platform region and its Neon region, and this
  app's real memory use and build time. Measure after the first deploy.
