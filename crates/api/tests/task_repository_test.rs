mod common;

use models::task::{CreateTask, UpdateTask};
use models::update_field::UpdateField;
use repositories::task_repository::TaskRepository;
use uuid::Uuid;

async fn setup() -> (TaskRepository, Uuid, Uuid) {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project = common::make_project(&pool).await;
    (TaskRepository::new(pool, None), author, project)
}

fn new_task(title: &str, project_id: Uuid) -> CreateTask {
    CreateTask {
        title: title.to_string(),
        description: None,
        project_id,
        assigned_to: None,
        estimate: None,
        column_id: None,
    }
}

#[tokio::test]
async fn test_create_task() {
    let (repo, author, project) = setup().await;

    let input = CreateTask {
        title: "Test task".to_string(),
        description: Some("A description".to_string()),
        project_id: project,
        assigned_to: None,
        estimate: None,
        column_id: None,
    };

    let task = repo.create(author, input).await.unwrap().unwrap();

    assert_eq!(task.title, "Test task");
    assert_eq!(task.description, "A description");
    assert_eq!(task.project_id, Some(project));
    assert!(task.assigned_to.is_none());
    assert!(task.column_id.is_none());
}

#[tokio::test]
async fn test_create_task_with_default_description() {
    let (repo, author, project) = setup().await;

    let input = CreateTask {
        title: "No desc task".to_string(),
        description: None,
        project_id: project,
        assigned_to: None,
        estimate: None,
        column_id: None,
    };

    let task = repo.create(author, input).await.unwrap().unwrap();

    assert_eq!(task.title, "No desc task");
    assert_eq!(task.description, "");
}

#[tokio::test]
async fn test_find_all() {
    let (repo, author, project) = setup().await;

    // Start empty
    let tasks = repo.find_all().await.unwrap();
    assert!(tasks.is_empty());

    // Create two tasks
    for title in ["First", "Second"] {
        repo.create(
            author,
            CreateTask {
                title: title.to_string(),
                description: None,
                project_id: project,
                assigned_to: None,
                estimate: None,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
    }

    let tasks = repo.find_all().await.unwrap();
    assert_eq!(tasks.len(), 2);
    // Ordered by created_at DESC, so "Second" should be first
    assert_eq!(tasks[0].title, "Second");
    assert_eq!(tasks[1].title, "First");
}

#[tokio::test]
async fn test_find_by_id() {
    let (repo, author, project) = setup().await;

    let task = repo
        .create(
            author,
            CreateTask {
                title: "Find me".to_string(),
                description: None,
                project_id: project,
                assigned_to: None,
                estimate: None,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    let found = repo.find_by_id(task.id).await.unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().title, "Find me");
}

#[tokio::test]
async fn test_find_by_id_not_found() {
    let (repo, _, _) = setup().await;

    let found = repo.find_by_id(Uuid::new_v4()).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn test_update_task() {
    let (repo, author, project) = setup().await;

    let task = repo
        .create(
            author,
            CreateTask {
                title: "Original".to_string(),
                description: Some("Original desc".to_string()),
                project_id: project,
                assigned_to: None,
                estimate: None,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    let updated = repo
        .update(
            task.id,
            UpdateTask {
                title: Some("Updated".to_string()),
                description: None,
                project_id: None,
                assigned_to: UpdateField::Keep,
                estimate: UpdateField::Keep,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    assert_eq!(updated.title, "Updated");
    assert_eq!(updated.description, "Original desc"); // unchanged
    assert!(updated.updated_at > task.updated_at);
}

#[tokio::test]
async fn test_update_task_not_found() {
    let (repo, _, _) = setup().await;

    let result = repo
        .update(
            Uuid::new_v4(),
            UpdateTask {
                title: Some("Nope".to_string()),
                description: None,
                project_id: None,
                assigned_to: UpdateField::Keep,
                estimate: UpdateField::Keep,
                column_id: None,
            },
        )
        .await
        .unwrap();

    assert!(result.is_none());
}

#[tokio::test]
async fn test_delete_task() {
    let (repo, author, project) = setup().await;

    let task = repo
        .create(
            author,
            CreateTask {
                title: "Delete me".to_string(),
                description: None,
                project_id: project,
                assigned_to: None,
                estimate: None,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    let deleted = repo.delete(task.id).await.unwrap();
    assert_eq!(deleted.map(|t| t.id), Some(task.id));

    // Verify it's gone
    let found = repo.find_by_id(task.id).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn test_delete_task_not_found() {
    let (repo, _, _) = setup().await;

    let deleted = repo.delete(Uuid::new_v4()).await.unwrap();
    assert!(deleted.is_none());
}

#[tokio::test]
async fn test_update_partial_fields() {
    let (repo, author, project) = setup().await;

    let task = repo
        .create(
            author,
            CreateTask {
                title: "Original title".to_string(),
                description: Some("Original desc".to_string()),
                project_id: project,
                assigned_to: None,
                estimate: None,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    // Update only description
    let updated = repo
        .update(
            task.id,
            UpdateTask {
                title: None,
                description: Some("New desc".to_string()),
                project_id: None,
                assigned_to: UpdateField::Keep,
                estimate: UpdateField::Keep,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    assert_eq!(updated.title, "Original title"); // unchanged
    assert_eq!(updated.description, "New desc");
}

async fn project_with_prefix(pool: &sqlx::PgPool, prefix: &str) -> Uuid {
    let row: (Uuid,) =
        sqlx::query_as("INSERT INTO projects (name, prefix) VALUES ('P', $1) RETURNING id")
            .bind(prefix)
            .fetch_one(pool)
            .await
            .unwrap();
    row.0
}

#[tokio::test]
async fn test_create_numbers_tasks_per_prefix() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let web = project_with_prefix(&pool, "WEB").await;
    let api = project_with_prefix(&pool, "API").await;
    let repo = TaskRepository::new(pool, None);

    let mut references = Vec::new();
    for project in [web, web, api, web] {
        let task = repo
            .create(author, new_task("T", project))
            .await
            .unwrap()
            .unwrap();
        references.push((task.reference, task.reference_number));
    }

    assert_eq!(
        references,
        [
            ("WEB-1".into(), 1),
            ("WEB-2".into(), 2),
            ("API-1".into(), 1),
            ("WEB-3".into(), 3)
        ]
    );
}

#[tokio::test]
async fn test_create_with_unknown_project_returns_none() {
    let (repo, author, _) = setup().await;

    let task = repo
        .create(author, new_task("T", Uuid::new_v4()))
        .await
        .unwrap();

    assert!(task.is_none());
}

#[tokio::test]
async fn test_concurrent_creates_get_distinct_numbers() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project = project_with_prefix(&pool, "RACE").await;

    // The test pool has one connection; creates need their own to overlap.
    let wide_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .connect(&common::test_database_url())
        .await
        .unwrap();
    let repo = std::sync::Arc::new(TaskRepository::new(wide_pool, None));

    let mut creates = tokio::task::JoinSet::new();
    for i in 0..20 {
        let repo = repo.clone();
        creates.spawn(async move {
            repo.create(author, new_task(&format!("T{i}"), project))
                .await
                .unwrap()
                .unwrap()
        });
    }
    let mut numbers: Vec<i32> = creates
        .join_all()
        .await
        .iter()
        .map(|t| t.reference_number)
        .collect();
    numbers.sort_unstable();

    assert_eq!(numbers, (1..=20).collect::<Vec<_>>());
}

#[tokio::test]
async fn test_deleted_task_number_is_not_reused() {
    let (repo, author, project) = setup().await;

    let first = repo
        .create(author, new_task("First", project))
        .await
        .unwrap()
        .unwrap();
    repo.delete(first.id).await.unwrap().unwrap();
    let second = repo
        .create(author, new_task("Second", project))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(first.reference_number, 1);
    assert_eq!(second.reference_number, 2);
}

#[tokio::test]
async fn test_reference_survives_project_change() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let web = project_with_prefix(&pool, "WEB").await;
    let api = project_with_prefix(&pool, "API").await;
    let repo = TaskRepository::new(pool, None);

    let task = repo
        .create(author, new_task("T", web))
        .await
        .unwrap()
        .unwrap();
    let moved = repo
        .update(
            task.id,
            UpdateTask {
                title: None,
                description: None,
                project_id: Some(api),
                assigned_to: UpdateField::Keep,
                estimate: UpdateField::Keep,
                column_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();

    assert_eq!(moved.project_id, Some(api));
    assert_eq!(moved.reference, "WEB-1");
    // The new Project's counter is untouched.
    let next = repo
        .create(author, new_task("U", api))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.reference, "API-1");
}

#[tokio::test]
async fn test_find_by_reference() {
    let (repo, author, project) = setup().await;

    let task = repo
        .create(author, new_task("Find me", project))
        .await
        .unwrap()
        .unwrap();

    let found = repo.find_by_reference(&task.reference).await.unwrap();
    assert_eq!(found.map(|t| t.id), Some(task.id));

    assert!(repo.find_by_reference("NOPE-1").await.unwrap().is_none());

    repo.delete(task.id).await.unwrap();
    assert!(
        repo.find_by_reference(&task.reference)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn the_database_refuses_an_invalid_estimate() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_id = common::make_project(&pool).await;
    let repo = TaskRepository::new(pool.clone(), None);
    let task = repo
        .create(author, new_task("T", project_id))
        .await
        .unwrap()
        .unwrap();

    for points in [-0.1, f64::INFINITY, f64::NAN] {
        let result = sqlx::query("UPDATE tasks SET estimate = $2 WHERE id = $1")
            .bind(task.id)
            .bind(points)
            .execute(&pool)
            .await;

        let error = result.unwrap_err();
        let constraint = error.as_database_error().and_then(|e| e.constraint());
        assert_eq!(constraint, Some("tasks_estimate_not_negative"), "{points}");
    }
}
