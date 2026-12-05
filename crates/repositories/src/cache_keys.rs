//! Cache keys shared across repositories.
//!
//! A task is cached on its own (`task:{id}`) and inside every list that
//! contains it (`tasks:all` and its column, project and assignee lists). Any
//! write that changes a task, including a foreign key being set to `NULL` by a
//! parent's `ON DELETE SET NULL`, must delete all of those keys, for both the
//! task's old and new placement. See docs/redis-caching.md.

use sqlx::FromRow;
use uuid::Uuid;

use models::task::Task;

pub(crate) const TASKS_ALL: &str = "tasks:all";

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
        let mut keys = vec![format!("task:{}", self.id), TASKS_ALL.to_string()];
        if let Some(column_id) = self.column_id {
            keys.push(format!("column:{column_id}:tasks"));
        }
        if let Some(project_id) = self.project_id {
            keys.push(format!("project:{project_id}:tasks"));
        }
        if let Some(assigned_to) = self.assigned_to {
            keys.push(format!("user:{assigned_to}:tasks"));
        }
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
