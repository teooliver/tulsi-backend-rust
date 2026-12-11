# Task References use the Project prefix of the Task's creation

People need a short way to name a Task ("look at WEB-42"), and a UUID is not one (TUL-003). We decided every Project has a prefix (`WEB`), every Task has a Project, and a Task's Task Reference is its Project's prefix plus the next number of a counter kept per prefix. The prefix and number are copied onto the Task when it is created (`tasks.reference_prefix`, `tasks.reference_number`, and the generated `tasks.reference`) and never change, even when the Task changes Project or moves to another Board.

Consequences:

- `POST /tasks` requires `project_id`. A Project that still has Tasks can't be deleted (`409`); its Deleted Tasks lose their `project_id` when it goes (the only Tasks allowed to have none, enforced by `tasks_project_required`), but keep their Task Reference.
- A Project's prefix is unique, and can be changed only while the Project has no Tasks (Deleted ones included); after that, `PUT /projects/{id}` refuses a new prefix with `409`. So a prefix never names two live Projects, and a Task's Reference matches its Project's prefix unless the Task changed Project. Changing the prefix of a Project with Tasks, and what that would mean for their References, is TUL-013.
- Numbers come from `task_reference_counters`, one row per prefix, incremented in the same statement that inserts the Task (`INSERT … ON CONFLICT DO UPDATE … RETURNING`). The row lock makes concurrent creates get distinct numbers. Rows are never deleted, so a number is never reused, not even after a Project is deleted and a new one takes its prefix.
- `TUL` is reserved: it prefixes Tickets.

## Considered Options

- **One prefix and one sequence for the whole instance.** Simplest and lock-free, and Projects could stay optional. Rejected in favour of references that say which Project a Task started in.
- **Prefix per Project with one global sequence** (`WEB-17`, `API-18`). Lock-free, but numbers within a Project skip.
- **Prefix taken from the Task's current Project or Board.** Rejected: both can change, and a Task Reference must not.
