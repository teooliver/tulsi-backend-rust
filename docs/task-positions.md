# Task Positions

How the backend stores and changes a Task's **Position**, its place in the top-to-bottom order of its Column (TUL-002). The decision itself, and the alternatives we turned down, are in [ADR 0005](adr/0005-task-positions-are-contiguous-integers.md). This doc explains how the code works.

Code: `crates/repositories/src/task_positions.rs` (shared building blocks), `ColumnRepository::move_task` (reorder and Move), `TaskRepository::{create, update, delete}`, `ColumnRepository::delete`. Schema: `migrations/019_add_task_positions.sql`.

## 1. The data

`tasks.position` is an integer. Within a Column, the Positions are always exactly `0, 1, 2, …, n-1`, with no gaps and no duplicates:

```
column "To Do"
 position │ task
 ─────────┼─────
    0     │  A     ← top
    1     │  B
    2     │  C
    3     │  D     ← bottom
```

Three constraints protect this:

| Constraint | What it guarantees |
|---|---|
| `tasks_position_unique`: `UNIQUE (column_id, position)`, deferred | No two Tasks share a Position in a Column (see [section 3](#3-why-the-unique-constraint-is-deferred)) |
| `tasks_position_not_negative`: `CHECK (position >= 0)` | No negative Positions |
| `tasks_position_in_column` | A live Task in a Column always has a Position |

Deleted Tasks and Tasks outside a Column have `position = NULL`. In SQL, `NULL` never equals anything, so these rows never collide under the UNIQUE constraint.

When a Board is deleted, its Columns cascade away and `ON DELETE SET NULL` clears their Tasks' `column_id`, but it leaves `position` as it was. That stale value is harmless: with `column_id = NULL` it can't collide with anything, and it's overwritten when the Task enters a Column again. (`ColumnRepository::delete` clears both fields explicitly.)

The migration gives existing Tasks Positions in their old order, oldest first (`created_at`, then `id`).

## 2. The four operations

Every change is built from small functions in `task_positions.rs`. The examples use the Column above.

### Add at the bottom: `bottom()`

```sql
SELECT COALESCE(MAX(position) + 1, 0) FROM tasks WHERE column_id = $1 AND deleted_at IS NULL
```

MAX is 3, so the new Task gets 4. In an empty Column, MAX is NULL, so `COALESCE` turns it into 0. Used when a Task is created in a Column, when `PUT /tasks/{id}` changes its Column, and when a Move has no `before_task_id`.

### Remove: `close_gap()`

Deleting B (Position 1) moves everything below it up by one:

```sql
UPDATE tasks SET position = position - 1 WHERE column_id = $1 AND position > 1 AND deleted_at IS NULL
```

```
before: A0 B1 C2 D3   →   after: A0 C1 D2
```

Without this step a gap would be left at 1. The order would still look right, but the reorder arithmetic below assumes there are no gaps. Used on delete and when a Task leaves its Column.

### Insert at a Position: `open_gap()`

The reverse: everything at or below the target moves down one to make room. A Move to another Column uses `close_gap` in the old Column, then `open_gap` in the new one, then sets the Task's `column_id` and `position`.

### Reorder within a Column: `reorder()`

One `UPDATE`:

```sql
UPDATE tasks SET position = CASE
        WHEN id = $task THEN $to           -- the moved Task jumps to its new Position
        WHEN $to < $from THEN position + 1 -- moving up: the others shift down
        ELSE position - 1                  -- moving down: the others shift up
    END
WHERE column_id = $col AND deleted_at IS NULL
  AND position BETWEEN LEAST($from, $to) AND GREATEST($from, $to)
```

**Example 1, moving D up above A** (`before_task_id = A`): from = 3, to = 0.

```
rows in range 0..3:  A0→1  B1→2  C2→3  D3→0
result:              D0 A1 B2 C3
```

**Example 2, moving A down above C** (`before_task_id = C`): C is at 2, but `to` comes out as **1**, not 2. `move_task` works it out like this:

```rust
let to = match before {
    Some(b) if b < from => b,   // target is above us: take its Position
    Some(b) => b - 1,           // target is below us: subtract one
    None => bottom - 1,         // to the bottom
};
```

The reason is that when A leaves Position 0, everything below it moves up one, so C really ends up at 1. "Above C" therefore means Position 1:

```
rows in range 0..1:  A0→1  B1→0
result:              B0 A1 C2 D3     ✓ A is directly above C
```

The `BETWEEN` clause limits the update to the rows between the two Positions, so Tasks above and below that range aren't written. At Kanban sizes (tens of Tasks per Column) that's a few small rows found through the `(column_id, position)` index, well under a millisecond.

## 3. Why the UNIQUE constraint is deferred

By default Postgres checks a unique constraint **row by row, while the UPDATE runs**. In Example 1, if Postgres happens to update A (0→1) before B has moved off 1, A and B are both at Position 1 for a moment, and the whole statement fails. It depends on the physical order of the rows on disk, so it would fail only some of the time.

`DEFERRABLE INITIALLY DEFERRED` tells Postgres to check the constraint **at COMMIT**. Duplicates in the middle of the transaction are fine; only the final state has to be valid. The constraint also serves as a safety net: if a bug ever left two Tasks at the same Position, the transaction would fail at COMMIT instead of saving bad data. A COMMIT error mentioning `tasks_position_unique` usually means some write path forgot `close_gap` or `open_gap`.

## 4. Locking

Every write that changes the Positions in a Column runs in a transaction and follows one rule:

> Lock the Column rows first, in id order, then the Task rows.

Three problems explain why.

### Problem 1: two Tasks added to the bottom at the same time

```
Tx1: SELECT MAX+1 → 4            Tx2: SELECT MAX+1 → 4
Tx1: INSERT position 4           Tx2: INSERT position 4   💥
```

Locking Task rows can't prevent this, because the new rows don't exist yet. Instead, both transactions lock **the Column row** first (`SELECT … FROM columns … FOR UPDATE`, in `lock_columns`). Tx2 waits until Tx1 commits, then runs its `MAX+1` and gets 5.

The lock and the `MAX` query must be **separate statements**. In Postgres's default mode (Read Committed), each statement sees the database as it was when *that statement* started. If the lock and the `MAX` were in one statement, the `MAX` could still see the data from before Tx1 committed. That's why `TaskRepository::create` is a transaction (lock, then insert) rather than the single statement it used to be.

### Problem 2: deadlocks

Suppose deleting a Task locked the Task first and then the Column:

```
Tx1 (reorder in C): locks Column C → its UPDATE needs Task T ... waits for Tx2
Tx2 (delete T):     locks Task T   → needs Column C ........... waits for Tx1
```

Each transaction waits for the other forever. Postgres notices after about a second (`deadlock_timeout`) and aborts one of them with `deadlock detected`. Always locking Columns before Tasks rules this out. Locking Columns **in id order** matters when a Move locks two Columns: without it, "X from A to B" and "Y from B to A" could each hold one Column and wait for the other. `lock_columns` sorts the ids and uses `ORDER BY id … FOR UPDATE`. Postgres locks the rows after sorting them, so they're locked in that order.

### Problem 3: you need the Task's Column to lock it

To lock a Task's Column first, you have to know which Column it's in, but you're reading that before holding any lock. `lock_task` handles this with a check-and-retry loop:

```
1. read the Task's column_id (no lock)           → say, Column C
2. lock Column C (plus the target Column, if any)
3. lock the Task row and read column_id again
4. still C? done.  Moved in between? lock its new Column and repeat from 3
```

In practice the loop almost never runs a second time. Extra Column locks from a retry are simply released when the transaction ends.

## 5. Design choices

- **The API takes `before_task_id`, not a number.** `PUT /tasks/{id}/move` with `{"column_id": …, "before_task_id": …}` puts the Task directly above that Task; without `before_task_id` it goes to the bottom. Suppose a client sent "index 2" instead, but someone else had just reordered the Column. Index 2 would now point at a different spot, and the Task would land in the wrong place without any error. "Above Task C" either still makes sense, or C has left the Column and the server answers `409`, so the client reloads. `before_task_id` equal to the moved Task is `422`. An unknown Column is `404`.
- **Position isn't in the Task JSON.** The order of `GET /boards/{board_id}/columns/{column_id}/tasks` is the only way to see it. One reorder can shift 20 Tasks. If `position` were in their JSON, every cached copy of them (`task:{id}`, project and assignee lists, …) would become stale (see `docs/redis-caching.md`). Because it isn't, only the Column's list changes.
- **A reorder isn't a Move.** Changing a Task's Position within its own Column adds no History Event and leaves `updated_at` alone, because the Task itself hasn't changed (see `GLOSSARY.md`). A Move to another Column, with or without a Position, still records `column_changed`.

## Adding a new write path

If you add code that puts a Task into a Column, takes one out (deleting included) or reorders one:

1. Open a transaction.
2. Lock with `lock_task(…, target)` (existing Task) or `lock_columns(…)` (new Task) before reading or writing any Position.
3. Use `bottom` / `close_gap` / `open_gap` / `reorder`, and set the Task's own `position` (or `NULL` when it leaves a Column or is deleted).
4. Add a case to `crates/api/tests/http_task_position_test.rs`, and to `http_cache_test.rs` if it changes a cached list.

## Exercises

1. **See the deadlock.** In `lock_task`, lock the Task row *before* calling `lock_columns`, then run `cargo test -p api --test column_repository_test concurrent`. You should see `deadlock detected`, or Positions going wrong. Revert afterwards.
2. **See why the constraint is deferred.** In `psql` against the test DB, start a transaction (`BEGIN`), run `SET CONSTRAINTS tasks_position_unique IMMEDIATE;`, then run a reorder `UPDATE` on a Column with a few Tasks. It may fail with a unique violation. End with `ROLLBACK`.
3. **Write a test.** Write a test where one request creates a Task in a Column while another moves a Task to the bottom of the same Column at the same time. Predict the final Positions before you run it.
