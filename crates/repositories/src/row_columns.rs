//! The columns each query reads to build a row type, named one by one.
//!
//! Never `SELECT *` or `RETURNING *`: when a newer release adds a column, a
//! running server's prepared queries that use `*` fail with "cached plan must
//! not change result type" (ADR 0008). A test below keeps them out.
//!
//! A field added to a row type has to be added here too, or reading it fails.

/// An empty `default_column_id` on a Board with Columns means the leftmost one:
/// the previous release can leave it that way (see `default_column.rs`). Only
/// for queries where the table is called `boards`, without an alias.
pub(crate) const BOARD_COLUMNS: &str = "id, name, description, \
     COALESCE(default_column_id, (\
         SELECT c.id FROM columns c WHERE c.board_id = boards.id \
         ORDER BY c.position, c.created_at, c.id LIMIT 1\
     )) AS default_column_id, \
     created_at, updated_at";

pub(crate) const COLUMN_COLUMNS: &str = "id, name, position, board_id, created_at, updated_at";

pub(crate) const LABEL_COLUMNS: &str = "id, name, color, created_at, updated_at";

pub(crate) const PROJECT_COLUMNS: &str = "id, name, prefix, description, created_at, updated_at";

pub(crate) const REFRESH_TOKEN_COLUMNS: &str =
    "id, user_id, token_hash, expires_at, used_at, revoked_at, created_at";

pub(crate) const SAVED_VIEW_COLUMNS: &str =
    "id, name, description, owner_id, filters, created_at, updated_at";

pub(crate) const TASK_COLUMNS: &str = "id, reference, reference_number, title, description, \
     project_id, author, assigned_to, column_id, estimate, created_at, updated_at";

pub(crate) const TASK_HISTORY_COLUMNS: &str =
    "id, task_id, user_id, event_type, old_value, new_value, created_at";

pub(crate) const USER_COLUMNS: &str = "id, name, email, password_hash, created_at, updated_at";

/// `columns` read from the table with this alias, for a query that joins:
/// `qualified("t", "id, title")` is `t.id, t.title`.
pub(crate) fn qualified(alias: &str, columns: &str) -> String {
    columns
        .split(", ")
        .map(|column| format!("{alias}.{column}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::qualified;

    #[test]
    fn qualified_puts_the_alias_before_every_column() {
        assert_eq!(qualified("t", "id, title"), "t.id, t.title");
    }

    /// Whether `source` has a query that reads every column: `SELECT *`,
    /// `RETURNING *` or `t.*`. `COUNT(*)` is fine.
    fn reads_every_column(source: &str) -> bool {
        let words: Vec<String> = source
            .split_whitespace()
            .map(|word| word.trim_start_matches('"').to_ascii_uppercase())
            .collect();
        words.windows(2).any(|pair| {
            matches!(pair[0].as_str(), "SELECT" | "RETURNING") && pair[1].starts_with('*')
        }) || words.iter().any(|word| {
            word.split_once(".*")
                .is_some_and(|(alias, _)| alias.ends_with(|c: char| c.is_ascii_alphanumeric()))
        })
    }

    #[test]
    fn finds_queries_that_read_every_column() {
        for query in [
            "\"SELECT * FROM tasks\"",
            "RETURNING\n    *\",",
            "SELECT t.*, c.name FROM tasks t",
        ] {
            assert!(reads_every_column(query), "missed {query}");
        }
        assert!(!reads_every_column("SELECT COUNT(*) FROM tasks"));
        assert!(!reads_every_column("SELECT id, title FROM tasks"));
    }

    #[test]
    fn no_repository_reads_every_column() {
        let mut checked = 0;
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = entry.unwrap().path();
            // This file names the patterns it looks for.
            if path.ends_with("row_columns.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(
                !reads_every_column(&source),
                "{} reads every column with `*`; name them (see row_columns.rs)",
                path.display()
            );
            checked += 1;
        }
        assert!(checked > 0, "found no source files to check");
    }
}
