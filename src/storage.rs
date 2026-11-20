use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use std::path::Path;
#[cfg(test)]
use std::str::FromStr;

use crate::config::AppConfig;
use crate::models::HistoryRecord;

/// SQLite-backed download archive and history store.
#[derive(Clone)]
pub struct HistoryStore {
    pool: SqlitePool,
}

impl HistoryStore {
    /// Open or create the default SQLite database inside `%LOCALAPPDATA%\WinYtdlp`.
    pub async fn open_default() -> anyhow::Result<Self> {
        let dir = AppConfig::app_data_dir();
        std::fs::create_dir_all(&dir)?;
        let db_path = dir.join("history.db");
        Self::open_path(&db_path).await
    }

    pub async fn open_path(path: &Path) -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);

        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(opts)
            .await?;

        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    #[cfg(test)]
    pub async fn open_in_memory() -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?;
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;
        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> anyhow::Result<()> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS download_history (
                id TEXT PRIMARY KEY NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                format_summary TEXT NOT NULL,
                output_path TEXT,
                file_size INTEGER,
                status TEXT NOT NULL,
                engine_kind TEXT NOT NULL,
                created_at TEXT NOT NULL,
                completed_at TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_history_created_at
                ON download_history(created_at DESC);
            "#,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert(&self, rec: &HistoryRecord) -> anyhow::Result<()> {
        sqlx::query(
            r#"
            INSERT INTO download_history (
                id, url, title, format_summary, output_path, file_size,
                status, engine_kind, created_at, completed_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                format_summary = excluded.format_summary,
                output_path = excluded.output_path,
                file_size = excluded.file_size,
                status = excluded.status,
                engine_kind = excluded.engine_kind,
                completed_at = excluded.completed_at
            "#,
        )
        .bind(&rec.id)
        .bind(&rec.url)
        .bind(&rec.title)
        .bind(&rec.format_summary)
        .bind(&rec.output_path)
        .bind(rec.file_size.map(|v| v as i64))
        .bind(&rec.status)
        .bind(&rec.engine_kind)
        .bind(&rec.created_at)
        .bind(&rec.completed_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_recent(&self, limit: i64) -> anyhow::Result<Vec<HistoryRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, url, title, format_summary, output_path, file_size,
                   status, engine_kind, created_at, completed_at
            FROM download_history
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let mut records = Vec::with_capacity(rows.len());
        for row in rows {
            let size_i64: Option<i64> = row.try_get("file_size")?;
            records.push(HistoryRecord {
                id: row.try_get("id")?,
                url: row.try_get("url")?,
                title: row.try_get("title")?,
                format_summary: row.try_get("format_summary")?,
                output_path: row.try_get("output_path")?,
                file_size: size_i64.map(|v| v.max(0) as u64),
                status: row.try_get("status")?,
                engine_kind: row.try_get("engine_kind")?,
                created_at: row.try_get("created_at")?,
                completed_at: row.try_get("completed_at")?,
            });
        }
        Ok(records)
    }

    pub async fn delete_one(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM download_history WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn clear_all(&self) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM download_history")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_roundtrip_works() {
        let store = HistoryStore::open_in_memory().await.unwrap();
        let rec = HistoryRecord {
            id: "task-1".to_string(),
            url: "https://youtu.be/test".to_string(),
            title: "Test Video".to_string(),
            format_summary: "最佳画质 MP4".to_string(),
            output_path: Some(r"C:\Downloads\Test Video.mp4".to_string()),
            file_size: Some(10_485_760),
            status: "已完成".to_string(),
            engine_kind: "yt-dlp".to_string(),
            created_at: "2026-11-16T02:00:00Z".to_string(),
            completed_at: Some("2026-11-16T02:00:30Z".to_string()),
        };

        store.upsert(&rec).await.unwrap();
        let items = store.list_recent(20).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Test Video");
        assert_eq!(items[0].file_size, Some(10_485_760));

        store.delete_one("task-1").await.unwrap();
        assert!(store.list_recent(20).await.unwrap().is_empty());
    }
}
