use crate::estimate::Estimate;
use crate::update_field::{UpdateField, reject_null};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Task {
    pub id: Uuid,
    /// The Task Reference, e.g. `WEB-42`: the prefix of the Project the Task
    /// was created in plus `reference_number`. Never changes, even if the
    /// Task changes Project, and is never reused.
    #[schema(example = "WEB-42")]
    pub reference: String,
    /// The number part of `reference`, counting up per prefix.
    #[schema(example = 42)]
    pub reference_number: i32,
    pub title: String,
    pub description: String,
    pub project_id: Option<Uuid>,
    pub author: Option<Uuid>,
    pub assigned_to: Option<Uuid>,
    pub column_id: Option<Uuid>,
    /// How big the Task is, in story points; `null` when it has no estimate.
    pub estimate: Option<Estimate>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A Task as listed on its Project (`GET /projects/{id}/tasks`): every Task
/// field, plus the name of the Column it is in and the id and name of that
/// Column's Board, so a client can show where the Task stands, and link to its
/// Board, without fetching every Board.
#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct ProjectTask {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub task: Task,
    /// `null` when the Task is in no Column.
    #[schema(example = "In progress")]
    pub column_name: Option<String>,
    /// The id of the Column's Board; `null` when the Task is in no Column.
    pub board_id: Option<Uuid>,
    /// The name of the Column's Board; `null` when the Task is in no Column.
    #[schema(example = "Roadmap")]
    pub board_name: Option<String>,
}

/// One page of a Project's Tasks (`GET /projects/{id}/tasks`).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ProjectTaskPage {
    /// The Tasks on this page, newest first; empty when `offset` is past the
    /// end.
    pub tasks: Vec<ProjectTask>,
    /// How many Tasks there are across all pages, without Deleted Tasks: all of
    /// the Project's, or only those matching `q`, `board_id` and `column_id`.
    #[schema(example = 120)]
    pub total: i64,
}

/// Which of a Project's Tasks to return.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProjectTasksQueryParams {
    /// How many Tasks to return at most. Defaults to 20; more than 100 counts
    /// as 100.
    #[param(minimum = 1)]
    pub limit: Option<i64>,
    /// How many Tasks to skip. Defaults to 0.
    #[param(minimum = 0)]
    pub offset: Option<i64>,
    /// Only Tasks whose title or Task Reference contains this text, ignoring
    /// case and surrounding spaces. Blank is the same as leaving it out.
    #[param(example = "WEB-42")]
    pub q: Option<String>,
    /// Only Tasks in any Column of this Board. Combines with the other
    /// parameters: a Task must match all that are given.
    pub board_id: Option<Uuid>,
    /// Only Tasks in this Column. With `board_id` too, a Column that isn't on
    /// that Board matches no Tasks.
    pub column_id: Option<Uuid>,
}

/// What a Project's Tasks must match to be listed. A Task must match every
/// field that is set; with none set, every Task matches.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProjectTaskMatch<'a> {
    /// Text the title or Task Reference contains, ignoring case.
    pub search: Option<&'a str>,
    pub board_id: Option<Uuid>,
    pub column_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTask {
    pub title: String,
    pub description: Option<String>,
    /// Required. Its prefix starts the new Task's Task Reference.
    pub project_id: Uuid,
    pub assigned_to: Option<Uuid>,
    pub column_id: Option<Uuid>,
    /// Left out or `null` for no estimate.
    pub estimate: Option<Estimate>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTask {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub project_id: Option<Uuid>,
    /// A User id sets the Assignee, `null` removes it, left out keeps it.
    #[serde(default)]
    #[schema(value_type = Option<Uuid>)]
    pub assigned_to: UpdateField<Uuid>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub column_id: Option<Uuid>,
    /// An estimate sets it, `null` clears it, left out keeps it.
    #[serde(default)]
    #[schema(value_type = Option<Estimate>)]
    pub estimate: UpdateField<Estimate>,
}
