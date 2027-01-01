use argon2::{
    Argon2,
    password_hash::{PasswordHasher, SaltString, rand_core::OsRng},
};
use fake::Fake;
use fake::faker::company::en::{BsAdj, BsNoun, CatchPhrase, CompanyName};
use fake::faker::lorem::en::{Paragraph, Sentence};
use rand::prelude::IndexedRandom;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

const SEED_EMAIL: &str = "seed@example.com";
const SEED_PASSWORD: &str = "password123";

// The seed user is the Author of every seeded task. Reused across runs because
// emails are unique. Its password is reset on every run so you can always log
// in as it.
async fn create_seed_user(pool: &sqlx::PgPool) -> Uuid {
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(SEED_PASSWORD.as_bytes(), &salt)
        .expect("Failed to hash seed password")
        .to_string();

    let row: (Uuid,) = sqlx::query_as(
        "INSERT INTO users (name, email, password_hash) VALUES ('Seed User', $1, $2)
         ON CONFLICT (email) DO UPDATE
             SET name = EXCLUDED.name, password_hash = EXCLUDED.password_hash
         RETURNING id",
    )
    .bind(SEED_EMAIL)
    .bind(&password_hash)
    .fetch_one(pool)
    .await
    .expect("Failed to create seed user");

    println!("Using seed user: {SEED_EMAIL} ({})", row.0);
    row.0
}

async fn create_board(pool: &sqlx::PgPool) -> Uuid {
    let name: String = CompanyName().fake();
    let description: String = CatchPhrase().fake();

    let row: (Uuid,) =
        sqlx::query_as("INSERT INTO boards (name, description) VALUES ($1, $2) RETURNING id")
            .bind(&name)
            .bind(&description)
            .fetch_one(pool)
            .await
            .expect("Failed to create board");

    println!("Created board: {} ({})", name, row.0);
    row.0
}

async fn create_column(pool: &sqlx::PgPool, board_id: Uuid, name: &str, position: i32) -> Uuid {
    let row: (Uuid,) = sqlx::query_as(
        "INSERT INTO columns (name, position, board_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(name)
    .bind(position)
    .bind(board_id)
    .fetch_one(pool)
    .await
    .expect("Failed to create column");

    // The first Column of a Board is its Default Column, as in the API.
    sqlx::query(
        "UPDATE boards SET default_column_id = $1 WHERE id = $2 AND default_column_id IS NULL",
    )
    .bind(row.0)
    .bind(board_id)
    .execute(pool)
    .await
    .expect("Failed to set the Default Column");

    println!("  Created column: {} ({})", name, row.0);
    row.0
}

fn fake_project_name() -> String {
    let adj: String = BsAdj().fake();
    let noun: String = BsNoun().fake();
    format!("{adj} {noun}")
}

async fn create_project(pool: &sqlx::PgPool, name: &str) -> Uuid {
    let description: String = Sentence(3..6).fake();

    // Prefix from the initials ("Robust Synergy" -> RS), with a number added
    // until one is free: the seed can run again against existing data.
    let initials: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .take(3)
        .collect();
    let base = if initials.len() < 2 || initials == "TUL" {
        "PRJ".to_string()
    } else {
        initials
    };

    let mut attempt = 1;
    let row: (Uuid, String) = loop {
        let prefix = if attempt == 1 {
            base.clone()
        } else {
            format!("{base}{attempt}")
        };
        let inserted: Option<(Uuid, String)> = sqlx::query_as(
            "INSERT INTO projects (name, prefix, description) VALUES ($1, $2, $3)
             ON CONFLICT (prefix) DO NOTHING RETURNING id, prefix",
        )
        .bind(name)
        .bind(&prefix)
        .bind(&description)
        .fetch_optional(pool)
        .await
        .expect("Failed to create project");
        if let Some(row) = inserted {
            break row;
        }
        attempt += 1;
    };

    println!("  Created project: {} [{}] ({})", name, row.1, row.0);
    row.0
}

/// Without a `column_id` the Task is in no Column, so it has no Position either.
async fn create_task(pool: &sqlx::PgPool, author: Uuid, project_id: Uuid, column_id: Option<Uuid>) {
    let title: String = Sentence(2..5).fake();
    let description: String = Paragraph(1..3).fake();

    // Same Task Reference allocation as TaskRepository::create. The seed runs
    // alone, so it skips the Column lock and just appends at the bottom.
    sqlx::query(
        "WITH project AS (
            SELECT prefix FROM projects WHERE id = $4 FOR KEY SHARE
        ), counter AS (
            INSERT INTO task_reference_counters (prefix, last_number)
            SELECT prefix, 1 FROM project
            ON CONFLICT (prefix) DO UPDATE
                SET last_number = task_reference_counters.last_number + 1
            RETURNING prefix, last_number
        )
        INSERT INTO tasks (title, description, author, project_id, column_id, position,
                           reference_prefix, reference_number)
        SELECT $1, $2, $3, $4, $5,
               CASE WHEN $5::uuid IS NOT NULL THEN
                   (SELECT COALESCE(MAX(position) + 1, 0) FROM tasks
                    WHERE column_id = $5 AND deleted_at IS NULL)
               END,
               counter.prefix, counter.last_number
        FROM counter",
    )
    .bind(&title)
    .bind(&description)
    .bind(author)
    .bind(project_id)
    .bind(column_id)
    .execute(pool)
    .await
    .expect("Failed to create task");

    println!("    Created task: {}", title);
}

/// A Project with enough Tasks to fill several pages of its Tasks table
/// (TUL-039). They are in no Column, so they don't flood a Board.
const PAGED_PROJECT_NAME: &str = "Paging demo";
const PAGED_PROJECT_TASKS: usize = 120;

const DEFAULT_COLUMNS: &[&str] = &["To Do", "In Progress", "Review", "Done"];

#[tokio::main]
async fn main() {
    // Same local default as the server: TLS verified against .dev-certs/ca.crt.
    let database_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
        concat!(
            "postgres://db_user_test:12345@localhost:5432/tulsi_test_db",
            "?sslmode=verify-full&sslrootcert=",
            env!("CARGO_MANIFEST_DIR"),
            "/../../.dev-certs/ca.crt"
        )
        .to_string()
    });

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("Failed to connect to Postgres");

    println!("Connected to database. Seeding data...\n");

    let mut rng = rand::rng();

    let author = create_seed_user(&pool).await;

    // Create 2 boards with columns
    let board_1 = create_board(&pool).await;
    let board_2 = create_board(&pool).await;

    println!("\nColumns for Board 1:");
    let mut columns_1 = Vec::new();
    for (i, name) in DEFAULT_COLUMNS.iter().enumerate() {
        let col_id = create_column(&pool, board_1, name, i as i32).await;
        columns_1.push(col_id);
    }

    println!("\nColumns for Board 2:");
    let mut columns_2 = Vec::new();
    for (i, name) in DEFAULT_COLUMNS.iter().enumerate() {
        let col_id = create_column(&pool, board_2, name, i as i32).await;
        columns_2.push(col_id);
    }

    // Create 6 projects: tasks of the first 4 go on board_1's columns, the last 2 on board_2's
    let mut projects_1 = Vec::new();
    let mut projects_2 = Vec::new();

    println!("\nProjects with tasks on Board 1:");
    for _ in 0..4 {
        let project_id = create_project(&pool, &fake_project_name()).await;
        projects_1.push(project_id);
    }

    println!("\nProjects with tasks on Board 2:");
    for _ in 0..2 {
        let project_id = create_project(&pool, &fake_project_name()).await;
        projects_2.push(project_id);
    }

    // Create 10 tasks per project, assigned to random columns of their board
    println!("\nCreating tasks...");
    for project_id in &projects_1 {
        for _ in 0..10 {
            let column_id = *columns_1.choose(&mut rng).unwrap();
            create_task(&pool, author, *project_id, Some(column_id)).await;
        }
    }
    for project_id in &projects_2 {
        for _ in 0..10 {
            let column_id = *columns_2.choose(&mut rng).unwrap();
            create_task(&pool, author, *project_id, Some(column_id)).await;
        }
    }

    println!("\nProject with several pages of tasks, on no board:");
    let paged_project = create_project(&pool, PAGED_PROJECT_NAME).await;
    for _ in 0..PAGED_PROJECT_TASKS {
        create_task(&pool, author, paged_project, None).await;
    }

    println!("\nSeeding complete!");
    println!("  Boards:   2");
    println!("  Columns:  8 (4 per board)");
    println!("  Projects: 7 (4 + 2 + \"{PAGED_PROJECT_NAME}\")");
    println!(
        "  Tasks:    {} (10 per project, {PAGED_PROJECT_TASKS} in \"{PAGED_PROJECT_NAME}\")",
        60 + PAGED_PROJECT_TASKS
    );
    println!("\nLog in with: {SEED_EMAIL} / {SEED_PASSWORD}");
}
