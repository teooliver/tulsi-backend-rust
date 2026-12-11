# Task Positions are contiguous integers

Users order the Tasks within a Column (TUL-002), so each Task in a Column needs a stored Position. We store it as `tasks.position`, an integer 0, 1, 2… with no gaps, and change it by shifting the neighbouring Tasks by one. A writer locks the Column rows it changes (in id order) before any Task row, and a `UNIQUE (column_id, position) DEFERRABLE INITIALLY DEFERRED` constraint rejects any transaction that would leave two Tasks in the same Position. The API never takes a raw number: `PUT /tasks/{id}/move` takes an optional `before_task_id` and answers `409` when that Task is no longer in the Column, so a client acting on an out-of-date list doesn't put the Task in the wrong spot.

A Position is not part of the Task JSON; the order of `GET /boards/{board_id}/columns/{column_id}/tasks` is the only way to see it. Otherwise every reorder would change the cached copy of each shifted Task (ADR 0002). Changing a Position within a Column is not a Move: it adds no History Event and leaves `updated_at` alone.

How the code works, with examples, is in [`docs/task-positions.md`](../task-positions.md).

## Considered Options

- **Contiguous integers, shifted on each change (chosen).** Easy to read and check (the Positions in a Column are always exactly `0..n`). A reorder updates only the Tasks between the old and new Position, in one statement. That is a few dozen small rows at most at Kanban sizes, but every reorder of a Column waits for the one before it.
- **Gaps (10, 20, 30…) or fractional Positions.** Most reorders update only the moved Task, but it needs a renumbering fallback when the gaps run out and has more edge cases. Worth revisiting only if Columns grow to thousands of Tasks with constant reordering.
