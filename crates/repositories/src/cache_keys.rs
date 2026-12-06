//! Every Redis cache key, built in one place so a read and the writes that
//! invalidate it can't spell the key differently. Repositories use this module
//! as `keys::…` and never build key strings themselves.
//!
//! A task is cached on its own (`task:{id}`) and inside every list that
//! contains it (`tasks:all` and its column, project and assignee lists). Any
//! write that changes a task, including a foreign key being set to `NULL` by a
//! parent's `ON DELETE SET NULL`, must delete all of those keys, for both the
//! task's old and new placement. See docs/redis-caching.md and
//! docs/adr/0002-explicit-cache-invalidation.md.

use sqlx::FromRow;
use uuid::Uuid;

use models::task::Task;

pub(crate) const BOARDS_ALL: &str = "boards:all";
pub(crate) const PROJECTS_ALL: &str = "projects:all";
pub(crate) const TASKS_ALL: &str = "tasks:all";
pub(crate) const USERS_ALL: &str = "users:all";
pub(crate) const LABELS_ALL: &str = "labels:all";

pub(crate) fn board(id: Uuid) -> String {
    format!("board:{id}")
}

/// A board's columns.
pub(crate) fn board_columns(board_id: Uuid) -> String {
    format!("board:{board_id}:columns")
}

pub(crate) fn column(id: Uuid) -> String {
    format!("column:{id}")
}

/// Tasks in a column.
pub(crate) fn column_tasks(column_id: Uuid) -> String {
    format!("column:{column_id}:tasks")
}

pub(crate) fn project(id: Uuid) -> String {
    format!("project:{id}")
}

/// A project's tasks.
pub(crate) fn project_tasks(project_id: Uuid) -> String {
    format!("project:{project_id}:tasks")
}

pub(crate) fn task(id: Uuid) -> String {
    format!("task:{id}")
}

pub(crate) fn user(id: Uuid) -> String {
    format!("user:{id}")
}

/// Tasks assigned to a user.
pub(crate) fn user_tasks(user_id: Uuid) -> String {
    format!("user:{user_id}:tasks")
}

pub(crate) fn label(id: Uuid) -> String {
    format!("label:{id}")
}

pub(crate) fn saved_view(id: Uuid) -> String {
    format!("saved_view:{id}")
}

/// A user's saved views.
pub(crate) fn owner_saved_views(owner_id: Uuid) -> String {
    format!("saved_views:owner:{owner_id}")
}

/// The fields of a task that decide which cache keys hold a copy of it.
#[derive(Debug, Clone, Copy, FromRow)]
pub(crate) struct TaskPlacement {
    pub id: Uuid,
    pub column_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub assigned_to: Option<Uuid>,
}

impl From<&Task> for TaskPlacement {
    fn from(task: &Task) -> Self {
        Self {
            id: task.id,
            column_id: task.column_id,
            project_id: task.project_id,
            assigned_to: task.assigned_to,
        }
    }
}

impl TaskPlacement {
    /// Every key that may hold a copy of this task, `tasks:all` included.
    pub fn keys(&self) -> Vec<String> {
        let mut keys = vec![task(self.id), TASKS_ALL.to_string()];
        keys.extend(self.column_id.map(column_tasks));
        keys.extend(self.project_id.map(project_tasks));
        keys.extend(self.assigned_to.map(user_tasks));
        keys
    }
}

/// The keys of every task in `placements`, without duplicates.
pub(crate) fn task_keys<'a>(
    placements: impl IntoIterator<Item = &'a TaskPlacement>,
) -> Vec<String> {
    let mut keys: Vec<String> = placements
        .into_iter()
        .flat_map(TaskPlacement::keys)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Columns of `tasks` selected to build a [`TaskPlacement`].
pub(crate) const TASK_PLACEMENT_COLUMNS: &str = "id, column_id, project_id, assigned_to";
