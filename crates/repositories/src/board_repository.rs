use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::board::{Board, CreateBoard, UpdateBoard};

use crate::cache_keys::{self as keys, TASK_PLACEMENT_COLUMNS, TaskPlacement, task_keys};
use crate::default_column;
use crate::row_columns::BOARD_COLUMNS;

pub struct BoardRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl BoardRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Board>, sqlx::Error> {
        if let Some(cache) = &self.cache
            && let Some(boards) = cache.get::<Vec<Board>>(keys::BOARDS_ALL).await
        {
            return Ok(boards);
        }

        let boards = sqlx::query_as::<_, Board>(&format!(
            "SELECT {BOARD_COLUMNS} FROM boards ORDER BY created_at DESC"
        ))
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::BOARDS_ALL, &boards).await;
        }

        Ok(boards)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Board>, sqlx::Error> {
        let key = keys::board(id);

        if let Some(cache) = &self.cache
            && let Some(board) = cache.get::<Board>(&key).await
        {
            return Ok(Some(board));
        }

        let board = sqlx::query_as::<_, Board>(&format!(
            "SELECT {BOARD_COLUMNS} FROM boards WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(board)) = (&self.cache, &board) {
            cache.set(&key, board).await;
        }

        Ok(board)
    }

    pub async fn create(&self, input: CreateBoard) -> Result<Board, sqlx::Error> {
        let board = sqlx::query_as::<_, Board>(&format!(
            "INSERT INTO boards (name, description) VALUES ($1, $2) RETURNING {BOARD_COLUMNS}"
        ))
        .bind(&input.name)
        .bind(input.description.unwrap_or_default())
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&[keys::BOARDS_ALL]).await;
        }

        Ok(board)
    }

    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateBoard,
    ) -> Result<UpdateBoardOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        if !default_column::lock_board(&mut tx, id).await? {
            return Ok(UpdateBoardOutcome::BoardNotFound);
        }
        if let Some(column_id) = input.default_column_id {
            let on_board: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM columns WHERE id = $1 AND board_id = $2)",
            )
            .bind(column_id)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if !on_board {
                return Ok(UpdateBoardOutcome::ColumnNotOnBoard);
            }
        }

        let board = sqlx::query_as::<_, Board>(&format!(
            "UPDATE boards SET
                name = COALESCE($2, name),
                description = COALESCE($3, description),
                default_column_id = COALESCE($4, default_column_id),
                updated_at = NOW()
            WHERE id = $1
            RETURNING {BOARD_COLUMNS}"
        ))
        .bind(id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(input.default_column_id)
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let key = keys::board(id);
            cache.delete(&[key.as_str(), keys::BOARDS_ALL]).await;
        }

        Ok(UpdateBoardOutcome::Updated(board))
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Deleting a board cascades to its columns, which sets `column_id` to
        // NULL on their tasks. Lock the board and its columns so nothing is
        // added to them meanwhile, and collect what to evict from the cache.
        if !default_column::lock_board(&mut tx, id).await? {
            return Ok(false);
        }

        let column_ids: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM columns WHERE board_id = $1 FOR UPDATE")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;

        let tasks = sqlx::query_as::<_, TaskPlacement>(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS} FROM tasks
             WHERE column_id = ANY($1) AND deleted_at IS NULL"
        ))
        .bind(&column_ids)
        .fetch_all(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM boards WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let mut stale_keys = task_keys(&tasks);
            stale_keys.push(keys::board(id));
            stale_keys.push(keys::BOARDS_ALL.to_string());
            stale_keys.push(keys::board_columns(id));
            for &column_id in &column_ids {
                stale_keys.push(keys::column(column_id));
                stale_keys.push(keys::column_tasks(column_id));
            }
            cache.delete(&stale_keys).await;
        }

        Ok(true)
    }
}

/// The outcome of [`BoardRepository::update`].
#[derive(Debug)]
pub enum UpdateBoardOutcome {
    Updated(Board),
    BoardNotFound,
    /// `default_column_id` doesn't exist or is on another Board. Nothing
    /// changed.
    ColumnNotOnBoard,
}
