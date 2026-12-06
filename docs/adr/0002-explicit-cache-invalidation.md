# Cache invalidation deletes an explicit list of keys

Repositories cache reads in Redis, and a Task is copied into several cached keys at once: on its own, in the all-tasks list, and in the lists for its Column, Project and Assignee. A write has to remove every stale copy. We decided that each write works out the exact keys it makes stale and deletes them, with every key built by one module (`crates/repositories/src/cache_keys.rs`). It is the simplest approach that is precise, needs no extra infrastructure, and is easy to follow when reading a repository method. We accepted that every new cached list must be wired into invalidation by hand, and that the cache tests (`crates/api/tests/http_cache_test.rs`) are what catch a key we forgot.

## Considered Options

| Approach | How it works | Why not now |
|---|---|---|
| **Explicit key list (chosen)** | Each write works out the exact keys and deletes them. A Task's keys come from `TaskPlacement::keys()`, for both its old and new placement | — |
| **Tags** | Each cached entry is stored with tags (`task:{id}`, `column:{id}`), and a write invalidates everything with a tag. Examples: Laravel cache tags, Symfony's `TagAwareCache`, Next.js `revalidateTag` | Readers declare what they depend on, so writers don't need to know every list. But Redis has no built-in tags: we would keep a set of keys per tag ourselves and keep those sets clean, which is more code than the problem needs today |
| **Versioned keys** | Lists include a version counter in the key (`column:{id}:tasks:v{n}`), and a write just increments the counter. Rails `cache_key_with_version` and Russian-doll caching work like this | No list of keys to delete, and it fixes the stale-refill race (a slow read storing an old value after a write cleared it, see `docs/improvements.md`). Costs an extra Redis round trip per read to fetch the version, and old entries stay until their TTL expires. The first choice if cached Task lists keep growing |
| **Cache IDs, not copies** | Lists cache only Task ids, and each Task is cached once under its own key, like Apollo's normalized client cache | Updating a Task touches one key, but create, move and delete still clear lists, and every list read becomes a multi-key fetch |
| **Change data capture** | Invalidation is driven by Postgres's change stream (logical replication, Debezium) instead of application code | Catches every change, including rows changed by `ON DELETE SET NULL`. Far too much infrastructure for an optional 60-second cache |

## Consequences

- No repository builds a key string itself; reads and writes both call `keys::…`, so a reader and its invalidator can't spell a key differently without the compiler noticing.
- Deleting a Board, Column, Project or User sets foreign keys on Tasks to `NULL` without Postgres telling us which rows changed. Those deletes run in a transaction that locks the parent row, reads the affected Tasks' placements, deletes, and then invalidates.
- Adding a cached list of Tasks means adding its key to `TaskPlacement::keys()`; adding any cached read or write means adding a case to `http_cache_test.rs`.
- Revisit this decision if invalidation code keeps growing, or if the stale-refill race causes real problems. Versioned keys are the likely successor.
