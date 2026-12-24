mod common;

use models::project::{CreateProject, UpdateProject};
use models::task::CreateTask;
use repositories::project_repository::{
    DeleteProjectOutcome, ProjectRepository, UpdateProjectOutcome,
};
use repositories::task_repository::TaskRepository;
use uuid::Uuid;

async fn setup() -> ProjectRepository {
    let pool = common::setup_test_db().await;
    ProjectRepository::new(pool, None)
}

#[tokio::test]
async fn test_create_project() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "My Project".to_string(),
            description: Some("A project".to_string()),
        })
        .await
        .unwrap();

    assert_eq!(project.name, "My Project");
    assert_eq!(project.description, "A project");
}

#[tokio::test]
async fn test_create_project_default_description() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "No desc".to_string(),
            description: None,
        })
        .await
        .unwrap();

    assert_eq!(project.description, "");
}

#[tokio::test]
async fn test_find_all() {
    let repo = setup().await;

    let projects = repo.find_all().await.unwrap();
    assert!(projects.is_empty());

    for name in ["Project A", "Project B"] {
        repo.create(CreateProject {
            prefix: common::unique_prefix(),
            name: name.to_string(),
            description: None,
        })
        .await
        .unwrap();
    }

    let projects = repo.find_all().await.unwrap();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].name, "Project B");
    assert_eq!(projects[1].name, "Project A");
}

#[tokio::test]
async fn test_find_by_id() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "Find me".to_string(),
            description: None,
        })
        .await
        .unwrap();

    let found = repo.find_by_id(project.id).await.unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().name, "Find me");
}

#[tokio::test]
async fn test_find_by_id_not_found() {
    let repo = setup().await;

    let found = repo.find_by_id(Uuid::new_v4()).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn test_update_project() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "Original".to_string(),
            description: Some("Original desc".to_string()),
        })
        .await
        .unwrap();

    let updated = repo
        .update(
            project.id,
            UpdateProject {
                name: Some("Updated".to_string()),
                description: None,
                prefix: None,
            },
        )
        .await
        .unwrap();
    let UpdateProjectOutcome::Updated(updated) = updated else {
        panic!("expected Updated, got {updated:?}");
    };

    assert_eq!(updated.name, "Updated");
    assert_eq!(updated.description, "Original desc");
    assert!(updated.updated_at > project.updated_at);
}

#[tokio::test]
async fn test_update_project_not_found() {
    let repo = setup().await;

    let result = repo
        .update(
            Uuid::new_v4(),
            UpdateProject {
                name: Some("Nope".to_string()),
                description: None,
                prefix: None,
            },
        )
        .await
        .unwrap();

    assert!(matches!(result, UpdateProjectOutcome::NotFound));
}

#[tokio::test]
async fn test_delete_project() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "Delete me".to_string(),
            description: None,
        })
        .await
        .unwrap();

    let deleted = repo.delete(project.id).await.unwrap();
    assert_eq!(deleted, DeleteProjectOutcome::Deleted);

    let found = repo.find_by_id(project.id).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn test_delete_project_not_found() {
    let repo = setup().await;

    let deleted = repo.delete(Uuid::new_v4()).await.unwrap();
    assert_eq!(deleted, DeleteProjectOutcome::NotFound);
}

#[tokio::test]
async fn test_find_tasks() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_repo = ProjectRepository::new(pool.clone(), None);
    let task_repo = TaskRepository::new(pool, None);

    let project = project_repo
        .create(CreateProject {
            prefix: common::unique_prefix(),
            name: "Project with tasks".to_string(),
            description: None,
        })
        .await
        .unwrap();

    for title in ["Task 1", "Task 2"] {
        task_repo
            .create(
                author,
                CreateTask {
                    title: title.to_string(),
                    description: None,
                    project_id: project.id,
                    assigned_to: None,
                    estimate: None,
                    column_id: None,
                },
            )
            .await
            .unwrap()
            .unwrap();
    }

    let page = project_repo
        .find_tasks(project.id, models::task::ProjectTaskMatch::default(), 50, 0)
        .await
        .unwrap();
    assert_eq!(page.tasks.len(), 2);
    assert_eq!(page.total, 2);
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
async fn test_create_project_keeps_prefix() {
    let repo = setup().await;

    let project = repo
        .create(CreateProject {
            name: "Web".to_string(),
            prefix: "WEB".to_string(),
            description: None,
        })
        .await
        .unwrap();

    assert_eq!(project.prefix, "WEB");
}

#[tokio::test]
async fn test_create_project_duplicate_prefix_is_unique_violation() {
    let repo = setup().await;
    let input = || CreateProject {
        name: "Web".to_string(),
        prefix: "WEB".to_string(),
        description: None,
    };
    repo.create(input()).await.unwrap();

    let err = repo.create(input()).await.unwrap_err();

    assert!(matches!(&err, sqlx::Error::Database(db) if db.is_unique_violation()));
}

#[tokio::test]
async fn test_delete_project_with_tasks_is_refused() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_repo = ProjectRepository::new(pool.clone(), None);
    let task_repo = TaskRepository::new(pool, None);
    let project = project_repo
        .create(CreateProject {
            name: "P".to_string(),
            prefix: common::unique_prefix(),
            description: None,
        })
        .await
        .unwrap();
    task_repo
        .create(author, new_task("Live", project.id))
        .await
        .unwrap()
        .unwrap();

    let deleted = project_repo.delete(project.id).await.unwrap();

    assert_eq!(deleted, DeleteProjectOutcome::HasTasks);
    assert!(project_repo.find_by_id(project.id).await.unwrap().is_some());
}

#[tokio::test]
async fn test_delete_project_with_only_deleted_tasks_keeps_their_references() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_repo = ProjectRepository::new(pool.clone(), None);
    let task_repo = TaskRepository::new(pool.clone(), None);
    let project = project_repo
        .create(CreateProject {
            name: "Old".to_string(),
            prefix: "OLD".to_string(),
            description: None,
        })
        .await
        .unwrap();
    let task = task_repo
        .create(author, new_task("Gone", project.id))
        .await
        .unwrap()
        .unwrap();
    task_repo.delete(task.id).await.unwrap();

    assert_eq!(
        project_repo.delete(project.id).await.unwrap(),
        DeleteProjectOutcome::Deleted
    );

    let (project_id, reference): (Option<Uuid>, String) =
        sqlx::query_as("SELECT project_id, reference FROM tasks WHERE id = $1")
            .bind(task.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(project_id, None);
    assert_eq!(reference, "OLD-1");

    // A new Project taking the freed prefix continues its count.
    let reborn = project_repo
        .create(CreateProject {
            name: "New".to_string(),
            prefix: "OLD".to_string(),
            description: None,
        })
        .await
        .unwrap();
    let next = task_repo
        .create(author, new_task("New", reborn.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.reference, "OLD-2");
}

fn new_prefix(prefix: &str) -> UpdateProject {
    UpdateProject {
        name: None,
        description: None,
        prefix: Some(prefix.to_string()),
    }
}

#[tokio::test]
async fn test_update_prefix_while_project_has_no_tasks() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_repo = ProjectRepository::new(pool.clone(), None);
    let task_repo = TaskRepository::new(pool, None);
    let project = project_repo
        .create(CreateProject {
            name: "Website".to_string(),
            prefix: "WEBS".to_string(),
            description: None,
        })
        .await
        .unwrap();

    let updated = project_repo
        .update(project.id, new_prefix("WEB"))
        .await
        .unwrap();
    let UpdateProjectOutcome::Updated(updated) = updated else {
        panic!("expected Updated, got {updated:?}");
    };
    assert_eq!(updated.prefix, "WEB");

    // The next Task uses the new prefix.
    let task = task_repo
        .create(author, new_task("First", project.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(task.reference, "WEB-1");
}

#[tokio::test]
async fn test_update_prefix_refused_once_project_has_tasks() {
    let pool = common::setup_test_db().await;
    let author = common::make_user(&pool).await;
    let project_repo = ProjectRepository::new(pool.clone(), None);
    let task_repo = TaskRepository::new(pool, None);
    let project = project_repo
        .create(CreateProject {
            name: "Website".to_string(),
            prefix: "WEB".to_string(),
            description: None,
        })
        .await
        .unwrap();
    let task = task_repo
        .create(author, new_task("First", project.id))
        .await
        .unwrap()
        .unwrap();

    let outcome = project_repo
        .update(project.id, new_prefix("SITE"))
        .await
        .unwrap();
    assert!(matches!(outcome, UpdateProjectOutcome::HasTasks));

    // Deleted Tasks count too: their References use the prefix.
    task_repo.delete(task.id).await.unwrap();
    let outcome = project_repo
        .update(project.id, new_prefix("SITE"))
        .await
        .unwrap();
    assert!(matches!(outcome, UpdateProjectOutcome::HasTasks));

    // Sending the current prefix again is not a change.
    let outcome = project_repo
        .update(project.id, new_prefix("WEB"))
        .await
        .unwrap();
    assert!(matches!(outcome, UpdateProjectOutcome::Updated(_)));
}
