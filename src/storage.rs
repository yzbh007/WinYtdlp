use chrono::{DateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::str::FromStr;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use uuid::Uuid;

use crate::config::{AppConfig, DownloadOptions};
#[cfg(test)]
use crate::models::HistoryRecord;
use crate::models::{DownloadTask, EngineKind, QueueTaskSnapshot, TaskProgress, TaskStatus};

fn queue_snapshot_fingerprint(task: &QueueTaskSnapshot) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    task.url.hash(&mut hasher);
    task.title.hash(&mut hasher);
    task.extractor.hash(&mut hasher);
    task.thumbnail.hash(&mut hasher);
    task.options.hash(&mut hasher);
    task.command_preview.hash(&mut hasher);
    task.engine_kind.hash(&mut hasher);
    task.status.hash(&mut hasher);
    task.progress.percent.to_bits().hash(&mut hasher);
    task.progress.downloaded_bytes.hash(&mut hasher);
    task.progress.total_bytes.hash(&mut hasher);
    task.progress.speed_bytes_per_sec.map(f64::to_bits).hash(&mut hasher);
    task.progress.eta_seconds.hash(&mut hasher);
    task.progress.fragment_index.hash(&mut hasher);
    task.progress.fragment_count.hash(&mut hasher);
    task.progress.stage_label.hash(&mut hasher);
    task.progress.outcome_kind.hash(&mut hasher);
    task.output_path.hash(&mut hasher);
    task.created_at.hash(&mut hasher);
    task.completed_at.hash(&mut hasher);
    task.is_live.hash(&mut hasher);
    hasher.finish()
}

/// SQLite-backed download archive, history, and persistent queue store.
type SyncFingerprintCache = Arc<tokio::sync::Mutex<Option<HashMap<Uuid, (i64, u64)>>>>;

#[derive(Clone)]
pub struct HistoryStore {
    pool: SqlitePool,
    sync_state: SyncFingerprintCache,
    #[cfg(test)]
    last_sync_upsert_count: Arc<AtomicUsize>,
}

impl HistoryStore {
    fn from_pool(pool: SqlitePool) -> Self {
        Self {
            pool,
            sync_state: Arc::new(tokio::sync::Mutex::new(None)),
            #[cfg(test)]
            last_sync_upsert_count: Arc::new(AtomicUsize::new(0)),
        }
    }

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
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal);

        let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;

        let store = Self::from_pool(pool);
        store.migrate().await?;
        Ok(store)
    }

    #[cfg(test)]
    pub async fn open_in_memory() -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?;
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;
        let store = Self::from_pool(pool);
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> anyhow::Result<()> {
        #[cfg(test)]
        {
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
                    error_message TEXT,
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

            let cols = sqlx::query("PRAGMA table_info(download_history)")
                .fetch_all(&self.pool)
                .await?;
            let has_error_col = cols.iter().any(|row| {
                row.try_get::<String, _>("name")
                    .is_ok_and(|name| name == "error_message")
            });
            if !has_error_col {
                sqlx::query("ALTER TABLE download_history ADD COLUMN error_message TEXT")
                    .execute(&self.pool)
                    .await?;
            }
        }

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS queue_tasks (
                id TEXT PRIMARY KEY NOT NULL,
                sort_order INTEGER NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                extractor TEXT,
                thumbnail TEXT,
                options_json TEXT NOT NULL,
                command_preview TEXT NOT NULL,
                engine_kind TEXT NOT NULL,
                status_json TEXT NOT NULL,
                progress_json TEXT NOT NULL,
                output_path TEXT,
                created_at TEXT NOT NULL,
                completed_at TEXT,
                is_live INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_queue_sort_order
                ON queue_tasks(sort_order ASC);
            CREATE TABLE IF NOT EXISTS queue_task_logs (
                task_id TEXT PRIMARY KEY NOT NULL,
                logs_json TEXT NOT NULL
            );
            "#,
        )
        .execute(&self.pool)
        .await?;

        let queue_cols = sqlx::query("PRAGMA table_info(queue_tasks)")
            .fetch_all(&self.pool)
            .await?;
        let has_is_live_col = queue_cols
            .iter()
            .any(|row| row.try_get::<String, _>("name").is_ok_and(|name| name == "is_live"));
        if !has_is_live_col {
            sqlx::query("ALTER TABLE queue_tasks ADD COLUMN is_live INTEGER NOT NULL DEFAULT 0")
                .execute(&self.pool)
                .await?;
        }

        Ok(())
    }

    #[cfg(test)]
    pub async fn upsert(&self, rec: &HistoryRecord) -> anyhow::Result<()> {
        sqlx::query(
            r#"
            INSERT INTO download_history (
                id, url, title, format_summary, output_path, file_size,
                status, error_message, engine_kind, created_at, completed_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                format_summary = excluded.format_summary,
                output_path = excluded.output_path,
                file_size = excluded.file_size,
                status = excluded.status,
                error_message = excluded.error_message,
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
        .bind(&rec.error_message)
        .bind(&rec.engine_kind)
        .bind(&rec.created_at)
        .bind(&rec.completed_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    #[cfg(test)]
    pub async fn list_recent(&self, limit: i64) -> anyhow::Result<Vec<HistoryRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, url, title, format_summary, output_path, file_size,
                   status, error_message, engine_kind, created_at, completed_at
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
                error_message: row.try_get("error_message")?,
                engine_kind: row.try_get("engine_kind")?,
                created_at: row.try_get("created_at")?,
                completed_at: row.try_get("completed_at")?,
            });
        }
        Ok(records)
    }

    #[cfg(test)]
    pub async fn delete_one(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM download_history WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub async fn clear_all(&self) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM download_history").execute(&self.pool).await?;
        Ok(())
    }

    /// Incrementally upsert the persisted download queue snapshot and delete removed IDs.
    pub async fn sync_queue_tasks(&self, tasks: &[QueueTaskSnapshot]) -> anyhow::Result<()> {
        let mut synced_guard = self.sync_state.lock().await;
        let mut tx = self.pool.begin().await?;
        if tasks.is_empty() {
            sqlx::query("DELETE FROM queue_tasks").execute(&mut *tx).await?;
            sqlx::query("DELETE FROM queue_task_logs").execute(&mut *tx).await?;
            tx.commit().await?;
            *synced_guard = Some(HashMap::new());
            #[cfg(test)]
            self.last_sync_upsert_count.store(0, Ordering::SeqCst);
            return Ok(());
        }

        let mut keep_ids = HashSet::with_capacity(tasks.len());
        let mut next_state = HashMap::with_capacity(tasks.len());
        #[cfg(test)]
        let mut upserts = 0usize;
        for (idx, task) in tasks.iter().enumerate() {
            let sort_order = idx as i64;
            let fp = queue_snapshot_fingerprint(task);
            next_state.insert(task.id, (sort_order, fp));
            let id_str = task.id.to_string();
            if synced_guard
                .as_ref()
                .is_some_and(|prev| prev.get(&task.id) == Some(&(sort_order, fp)))
            {
                keep_ids.insert(id_str);
                continue;
            }

            #[cfg(test)]
            {
                upserts += 1;
            }
            let options_json = serde_json::to_string(&task.options)?;
            let engine_kind = serde_json::to_string(&task.engine_kind)?;
            let status_json = serde_json::to_string(&task.status)?;
            let progress_json = serde_json::to_string(&task.progress)?;
            let output_path = task.output_path.as_ref().map(|p| p.to_string_lossy().to_string());
            let created_at = task.created_at.to_rfc3339();
            let completed_at = task.completed_at.map(|dt| dt.to_rfc3339());

            sqlx::query(
                r#"
                INSERT INTO queue_tasks (
                    id, sort_order, url, title, extractor, thumbnail,
                    options_json, command_preview, engine_kind,
                    status_json, progress_json, output_path,
                    created_at, completed_at, is_live
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ON CONFLICT(id) DO UPDATE SET
                    sort_order = excluded.sort_order,
                    url = excluded.url,
                    title = excluded.title,
                    extractor = excluded.extractor,
                    thumbnail = excluded.thumbnail,
                    options_json = excluded.options_json,
                    command_preview = excluded.command_preview,
                    engine_kind = excluded.engine_kind,
                    status_json = excluded.status_json,
                    progress_json = excluded.progress_json,
                    output_path = excluded.output_path,
                    completed_at = excluded.completed_at,
                    is_live = excluded.is_live
                "#,
            )
            .bind(&id_str)
            .bind(sort_order)
            .bind(&task.url)
            .bind(&task.title)
            .bind(&task.extractor)
            .bind(&task.thumbnail)
            .bind(options_json)
            .bind(&task.command_preview)
            .bind(engine_kind)
            .bind(status_json)
            .bind(progress_json)
            .bind(output_path)
            .bind(created_at)
            .bind(completed_at)
            .bind(if task.is_live { 1_i64 } else { 0_i64 })
            .execute(&mut *tx)
            .await?;
            keep_ids.insert(id_str);
        }

        if let Some(prev) = synced_guard.as_ref() {
            for old_id in prev.keys() {
                if !next_state.contains_key(old_id) {
                    let old_id_str = old_id.to_string();
                    sqlx::query("DELETE FROM queue_tasks WHERE id = ?1")
                        .bind(&old_id_str)
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query("DELETE FROM queue_task_logs WHERE task_id = ?1")
                        .bind(&old_id_str)
                        .execute(&mut *tx)
                        .await?;
                }
            }
        } else {
            let existing_rows = sqlx::query("SELECT id FROM queue_tasks").fetch_all(&mut *tx).await?;
            for row in existing_rows {
                let existing_id: String = row.try_get("id")?;
                if !keep_ids.contains(&existing_id) {
                    sqlx::query("DELETE FROM queue_tasks WHERE id = ?1")
                        .bind(&existing_id)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            sqlx::query("DELETE FROM queue_task_logs WHERE task_id NOT IN (SELECT id FROM queue_tasks)")
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        *synced_guard = Some(next_state);
        #[cfg(test)]
        self.last_sync_upsert_count.store(upserts, Ordering::SeqCst);
        Ok(())
    }

    /// Atomically replace the persisted download queue snapshot while preserving task order.
    pub async fn replace_queue_tasks(&self, tasks: &[DownloadTask]) -> anyhow::Result<()> {
        let snapshots: Vec<QueueTaskSnapshot> = tasks.iter().map(QueueTaskSnapshot::from).collect();
        self.sync_queue_tasks(&snapshots).await
    }

    /// Load all persisted download queue tasks ordered by `sort_order ASC`.
    pub async fn load_queue_tasks(&self) -> anyhow::Result<Vec<DownloadTask>> {
        let rows = sqlx::query(
            r#"
            SELECT q.id, q.url, q.title, q.extractor, q.thumbnail,
                   q.options_json, q.command_preview, q.engine_kind,
                   q.status_json, q.progress_json, q.output_path,
                   q.created_at, q.completed_at, q.is_live,
                   l.logs_json
            FROM queue_tasks q
            LEFT JOIN queue_task_logs l ON q.id = l.task_id
            ORDER BY q.sort_order ASC, q.created_at ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut tasks = Vec::with_capacity(rows.len());
        let mut skipped_ids = Vec::new();
        for row in rows {
            let id_str: String = row.try_get("id")?;
            let Ok(id) = Uuid::parse_str(&id_str) else {
                tracing::warn!("skipping persisted queue task with invalid uuid: {id_str}");
                continue;
            };
            let options_json: String = row.try_get("options_json")?;
            let Ok(options) = serde_json::from_str::<DownloadOptions>(&options_json) else {
                tracing::warn!("skipping persisted queue task {id_str}: invalid options_json");
                skipped_ids.push(id);
                continue;
            };
            let engine_raw: String = row.try_get("engine_kind")?;
            let engine_kind = serde_json::from_str::<EngineKind>(&engine_raw).unwrap_or_else(|_| {
                if engine_raw.eq_ignore_ascii_case("Rust HTTP") || engine_raw.eq_ignore_ascii_case("NativeHttp") {
                    EngineKind::NativeHttp
                } else {
                    EngineKind::YtDlp
                }
            });
            let status_json: String = row.try_get("status_json")?;
            let Ok(status) = serde_json::from_str::<TaskStatus>(&status_json) else {
                tracing::info!("dropping legacy/invalid persisted queue task {id_str} with status {status_json}");
                skipped_ids.push(id);
                continue;
            };
            let progress_json: String = row.try_get("progress_json")?;
            let progress = serde_json::from_str::<TaskProgress>(&progress_json).unwrap_or_default();
            let output_path: Option<String> = row.try_get("output_path")?;
            let created_raw: String = row.try_get("created_at")?;
            let created_at = DateTime::parse_from_rfc3339(&created_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let completed_raw: Option<String> = row.try_get("completed_at")?;
            let completed_at =
                completed_raw.and_then(|s| DateTime::parse_from_rfc3339(&s).ok().map(|dt| dt.with_timezone(&Utc)));

            let logs_raw: Option<String> = row.try_get("logs_json").unwrap_or(None);
            let logs = logs_raw
                .and_then(|s| serde_json::from_str::<VecDeque<String>>(&s).ok())
                .unwrap_or_else(|| VecDeque::with_capacity(128));

            tasks.push(DownloadTask {
                id,
                url: row.try_get("url")?,
                title: row.try_get("title")?,
                extractor: row.try_get("extractor")?,
                thumbnail: row.try_get("thumbnail")?,
                options,
                command_preview: row.try_get("command_preview")?,
                status,
                progress,
                output_path: output_path.filter(|s| !s.trim().is_empty()).map(PathBuf::from),
                predicted_output_path: None,
                logs,
                created_at,
                completed_at,
                engine_kind,
                is_live: row.try_get::<i64, _>("is_live").unwrap_or(0) != 0,
                show_logs: false,
            });
        }
        if !skipped_ids.is_empty() {
            *self.sync_state.lock().await = None;
            let _ = self.delete_task_logs(&skipped_ids).await;
            let _ = self.replace_queue_tasks(&tasks).await;
        }
        Ok(tasks)
    }

    /// Persist terminal/paused logs for a single queue task.
    pub async fn save_task_logs(&self, task_id: Uuid, logs: &VecDeque<String>) -> anyhow::Result<()> {
        if logs.is_empty() {
            return Ok(());
        }
        let logs_json = serde_json::to_string(logs)?;
        sqlx::query(
            r#"
            INSERT INTO queue_task_logs (task_id, logs_json)
            VALUES (?1, ?2)
            ON CONFLICT(task_id) DO UPDATE SET logs_json = excluded.logs_json
            "#,
        )
        .bind(task_id.to_string())
        .bind(logs_json)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persist logs for all tasks that have non-empty logs (used on graceful shutdown).
    pub async fn save_all_task_logs(&self, tasks: &[DownloadTask]) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        for task in tasks {
            if task.logs.is_empty() {
                continue;
            }
            let logs_json = serde_json::to_string(&task.logs)?;
            sqlx::query(
                r#"
                INSERT INTO queue_task_logs (task_id, logs_json)
                VALUES (?1, ?2)
                ON CONFLICT(task_id) DO UPDATE SET logs_json = excluded.logs_json
                "#,
            )
            .bind(task.id.to_string())
            .bind(logs_json)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Delete persisted logs for tasks removed from the download queue.
    pub async fn delete_task_logs(&self, task_ids: &[Uuid]) -> anyhow::Result<()> {
        if task_ids.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        for id in task_ids {
            sqlx::query("DELETE FROM queue_task_logs WHERE task_id = ?1")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Normalize a task restored from persistent storage (or snapshotted on shutdown).
///
/// Any previously active/queued task is transitioned to `TaskStatus::Paused` so launching the app
/// never immediately consumes bandwidth without user confirmation.
///
/// Returns `(changed, needs_temp_cleanup)`.
pub fn normalize_restored_task(task: &mut DownloadTask) -> (bool, bool) {
    let mut changed = false;
    let mut needs_temp_cleanup = false;

    if task.progress.speed_bytes_per_sec.is_some() {
        task.progress.speed_bytes_per_sec = None;
        changed = true;
    }

    match &mut task.status {
        TaskStatus::Queued => {
            task.status = TaskStatus::Paused;
            task.progress.eta_seconds = None;
            task.progress.stage_label = "已暂停（上次退出前等待中）".to_string();
            changed = true;
        }
        TaskStatus::Probing | TaskStatus::Downloading => {
            task.status = TaskStatus::Paused;
            task.progress.eta_seconds = None;
            task.progress.stage_label = if task.is_live {
                "已暂停（点击继续可续录并自动合并分段）".to_string()
            } else {
                "已暂停（上次退出中断，支持断点续传）".to_string()
            };
            changed = true;
        }
        TaskStatus::PostProcessing(_) => {
            task.status = TaskStatus::Paused;
            task.progress.eta_seconds = None;
            task.progress.stage_label = "已暂停（上次后处理中断，可继续完成）".to_string();
            changed = true;
            needs_temp_cleanup = true;
        }
        TaskStatus::Paused => {
            if task.progress.eta_seconds.is_some() {
                task.progress.eta_seconds = None;
                changed = true;
            }
            if task.progress.stage_label.trim().is_empty() || task.progress.stage_label.contains("正在暂停") {
                task.progress.stage_label = "已暂停（支持断点续传）".to_string();
                changed = true;
            }
        }
        TaskStatus::FileLocked { temp_path, .. } => {
            if task.progress.eta_seconds.is_some() {
                task.progress.eta_seconds = None;
                changed = true;
            }
            if temp_path.as_ref().is_some_and(|p| !p.exists()) {
                *temp_path = None;
                changed = true;
            }
        }
        TaskStatus::Completed => {
            if (task.progress.percent - 100.0).abs() > f32::EPSILON {
                task.progress.percent = 100.0;
                changed = true;
            }
            if task.progress.eta_seconds != Some(0) {
                task.progress.eta_seconds = Some(0);
                changed = true;
            }
        }
        TaskStatus::Failed(_) => {
            if task.progress.eta_seconds.is_some() {
                task.progress.eta_seconds = None;
                changed = true;
            }
        }
    }

    (changed, needs_temp_cleanup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::QualityPreset;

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
            error_message: Some("sample error".to_string()),
            engine_kind: "yt-dlp".to_string(),
            created_at: "2026-11-16T02:00:00Z".to_string(),
            completed_at: Some("2026-11-16T02:00:30Z".to_string()),
        };

        store.upsert(&rec).await.unwrap();
        let items = store.list_recent(20).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Test Video");
        assert_eq!(items[0].file_size, Some(10_485_760));
        assert_eq!(items[0].error_message.as_deref(), Some("sample error"));

        store.delete_one("task-1").await.unwrap();
        assert!(store.list_recent(20).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn queue_tasks_roundtrip_preserves_order_uuid_and_options() {
        let store = HistoryStore::open_in_memory().await.unwrap();

        let mut opts1 = DownloadOptions::default();
        opts1.apply_preset(QualityPreset::AudioMp3);
        opts1.save_dir = PathBuf::from(r"C:\tmp\ytdlpdownloads");
        let mut t1 = DownloadTask::new(
            "https://www.youtube.com/watch?v=EqXd7mBDteo".to_string(),
            "#06 Belinda Carlisle".to_string(),
            Some("YoutubeTab".to_string()),
            Some("https://i.ytimg.com/vi/EqXd7mBDteo/hqdefault.jpg".to_string()),
            opts1,
            "yt-dlp -x ...".to_string(),
            EngineKind::YtDlp,
        );
        t1.status = TaskStatus::Paused;
        t1.progress.percent = 42.5;
        t1.progress.downloaded_bytes = 5_000_000;
        t1.progress.total_bytes = Some(12_000_000);
        t1.progress.stage_label = "已暂停（支持断点续传）".to_string();

        let mut t2 = DownloadTask::new(
            "https://example.com/file.mp4".to_string(),
            "Direct File".to_string(),
            None,
            None,
            DownloadOptions::default(),
            "native-http".to_string(),
            EngineKind::NativeHttp,
        );
        t2.status = TaskStatus::Completed;
        t2.output_path = Some(PathBuf::from(r"C:\tmp\file.mp4"));
        t2.completed_at = Some(Utc::now());

        let id1 = t1.id;
        let id2 = t2.id;

        store.replace_queue_tasks(&[t1, t2]).await.unwrap();
        let loaded = store.load_queue_tasks().await.unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, id1);
        assert_eq!(loaded[0].status, TaskStatus::Paused);
        assert_eq!(loaded[0].options.quality_preset, QualityPreset::AudioMp3);
        assert_eq!(loaded[0].progress.downloaded_bytes, 5_000_000);
        assert_eq!(loaded[1].id, id2);
        assert_eq!(loaded[1].engine_kind, EngineKind::NativeHttp);
        assert_eq!(loaded[1].status, TaskStatus::Completed);
        assert_eq!(loaded[1].output_path, Some(PathBuf::from(r"C:\tmp\file.mp4")));

        // Replacing with empty slice clears persisted queue.
        store.replace_queue_tasks(&[]).await.unwrap();
        assert!(store.load_queue_tasks().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn task_logs_persist_across_queue_reload_and_delete_cleanly() {
        let store = HistoryStore::open_in_memory().await.unwrap();
        let mut task = DownloadTask::new(
            "https://youtu.be/logtest".to_string(),
            "Log Test".to_string(),
            None,
            None,
            DownloadOptions::default(),
            "yt-dlp ...".to_string(),
            EngineKind::YtDlp,
        );
        task.push_log("[info] line 1");
        task.push_log("[info] line 2");
        let id = task.id;

        store.replace_queue_tasks(&[task.clone()]).await.unwrap();
        store.save_task_logs(id, &task.logs).await.unwrap();

        // Subsequent queue progress flush must not wipe saved logs.
        store.replace_queue_tasks(&[task.clone()]).await.unwrap();
        let loaded = store.load_queue_tasks().await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[0].logs.iter().cloned().collect::<Vec<_>>(),
            vec!["[info] line 1".to_string(), "[info] line 2".to_string()]
        );

        // Removing the task cleans up its logs too.
        store.delete_task_logs(&[id]).await.unwrap();
        let loaded_after_delete = store.load_queue_tasks().await.unwrap();
        assert!(loaded_after_delete[0].logs.is_empty());
    }

    #[test]
    fn normalize_restored_task_pauses_in_flight_and_keeps_terminal_states() {
        let mut downloading = DownloadTask::new(
            "https://youtu.be/abc".to_string(),
            "Active".to_string(),
            None,
            None,
            DownloadOptions::default(),
            String::new(),
            EngineKind::YtDlp,
        );
        downloading.status = TaskStatus::Downloading;
        downloading.progress.speed_bytes_per_sec = Some(1_024_000.0);
        downloading.progress.eta_seconds = Some(15);

        let (changed, cleanup) = normalize_restored_task(&mut downloading);
        assert!(changed);
        assert!(!cleanup);
        assert_eq!(downloading.status, TaskStatus::Paused);
        assert_eq!(downloading.progress.speed_bytes_per_sec, None);
        assert_eq!(downloading.progress.eta_seconds, None);

        let mut postproc = DownloadTask::new(
            "https://youtu.be/def".to_string(),
            "Muxing".to_string(),
            None,
            None,
            DownloadOptions::default(),
            String::new(),
            EngineKind::YtDlp,
        );
        postproc.status = TaskStatus::PostProcessing("混流中".to_string());
        let (changed, cleanup) = normalize_restored_task(&mut postproc);
        assert!(changed);
        assert!(cleanup);
        assert_eq!(postproc.status, TaskStatus::Paused);

        let mut locked = DownloadTask::new(
            "https://youtu.be/ghi".to_string(),
            "Locked".to_string(),
            None,
            None,
            DownloadOptions::default(),
            String::new(),
            EngineKind::YtDlp,
        );
        locked.status = TaskStatus::FileLocked {
            target_path: PathBuf::from(r"C:\nonexistent\target.mp4"),
            temp_path: Some(PathBuf::from(r"C:\nonexistent\missing.temp.mp4")),
        };
        let (changed, cleanup) = normalize_restored_task(&mut locked);
        assert!(changed);
        assert!(!cleanup);
        assert_eq!(
            locked.status,
            TaskStatus::FileLocked {
                target_path: PathBuf::from(r"C:\nonexistent\target.mp4"),
                temp_path: None,
            }
        );

        let mut failed = DownloadTask::new(
            "https://youtu.be/jkl".to_string(),
            "Failed".to_string(),
            None,
            None,
            DownloadOptions::default(),
            String::new(),
            EngineKind::YtDlp,
        );
        failed.status = TaskStatus::Failed("HTTP 403".to_string());
        let (_, cleanup) = normalize_restored_task(&mut failed);
        assert!(!cleanup);
        assert_eq!(failed.status, TaskStatus::Failed("HTTP 403".to_string()));
    }

    #[tokio::test]
    async fn load_queue_tasks_drops_legacy_cancelled_rows_and_keeps_fifo_order() {
        let store = HistoryStore::open_in_memory().await.unwrap();
        let mut t1 = DownloadTask::new(
            "https://youtu.be/1".to_string(),
            "#01 First".to_string(),
            None,
            None,
            DownloadOptions::default(),
            "yt-dlp 1".to_string(),
            EngineKind::YtDlp,
        );
        t1.status = TaskStatus::Paused;
        let mut t2 = DownloadTask::new(
            "https://youtu.be/2".to_string(),
            "#02 Second".to_string(),
            None,
            None,
            DownloadOptions::default(),
            "yt-dlp 2".to_string(),
            EngineKind::YtDlp,
        );
        t2.status = TaskStatus::Queued;
        let id1 = t1.id;
        let id2 = t2.id;
        store.replace_queue_tasks(&[t1, t2]).await.unwrap();

        // Inject a legacy "Cancelled" row + log entry directly into SQLite.
        let legacy_id = Uuid::new_v4();
        let opts_json = serde_json::to_string(&DownloadOptions::default()).unwrap();
        let engine_json = serde_json::to_string(&EngineKind::YtDlp).unwrap();
        let progress_json = serde_json::to_string(&TaskProgress::default()).unwrap();
        sqlx::query(
            r#"
            INSERT INTO queue_tasks (
                id, sort_order, url, title, extractor, thumbnail,
                options_json, command_preview, engine_kind,
                status_json, progress_json, output_path,
                created_at, completed_at, is_live
            )
            VALUES (?1, 1, 'https://youtu.be/old', 'Old Cancelled', NULL, NULL, ?2, '', ?3, '"Cancelled"', ?4, NULL, '2026-01-01T00:00:00Z', NULL, 0)
            "#,
        )
        .bind(legacy_id.to_string())
        .bind(opts_json)
        .bind(engine_json)
        .bind(progress_json)
        .execute(&store.pool)
        .await
        .unwrap();
        let mut logs = VecDeque::new();
        logs.push_back("legacy log".to_string());
        store.save_task_logs(legacy_id, &logs).await.unwrap();

        let loaded = store.load_queue_tasks().await.unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, id1);
        assert_eq!(loaded[1].id, id2);
    }

    #[tokio::test]
    async fn sync_queue_tasks_skips_unchanged_updates_metadata_and_cleans_orphan_logs() {
        let store = HistoryStore::open_in_memory().await.unwrap();

        let mut completed = DownloadTask::new(
            "https://example.com/done.mp4".to_string(),
            "Completed Archive".to_string(),
            Some("NativeHTTP".to_string()),
            None,
            DownloadOptions::default(),
            "cmd".to_string(),
            EngineKind::NativeHttp,
        );
        completed.status = TaskStatus::Completed;
        completed.push_log("done log");

        let mut active = DownloadTask::new(
            "https://youtu.be/old".to_string(),
            "Active Download".to_string(),
            Some("youtube".to_string()),
            None,
            DownloadOptions::default(),
            "yt-dlp".to_string(),
            EngineKind::YtDlp,
        );
        active.status = TaskStatus::Downloading;
        active.push_log("active log");

        store
            .replace_queue_tasks(&[completed.clone(), active.clone()])
            .await
            .unwrap();
        assert_eq!(store.last_sync_upsert_count.load(Ordering::SeqCst), 2);
        store.save_task_logs(completed.id, &completed.logs).await.unwrap();
        store.save_task_logs(active.id, &active.logs).await.unwrap();

        // Next sync with only `active` progress changed should skip `completed` completely.
        active.progress.percent = 45.0;
        active.progress.downloaded_bytes = 4_500;
        store
            .replace_queue_tasks(&[completed.clone(), active.clone()])
            .await
            .unwrap();
        assert_eq!(store.last_sync_upsert_count.load(Ordering::SeqCst), 1);

        // Mutating url / extractor / engine_kind / is_live must also persist on conflict (2.2).
        active.url = "https://youtu.be/updated".to_string();
        active.extractor = Some("YoutubeLive".to_string());
        active.engine_kind = EngineKind::NativeHttp;
        active.is_live = true;
        store
            .replace_queue_tasks(&[completed.clone(), active.clone()])
            .await
            .unwrap();
        assert_eq!(store.last_sync_upsert_count.load(Ordering::SeqCst), 1);

        let loaded = store.load_queue_tasks().await.unwrap();
        assert_eq!(loaded[1].url, "https://youtu.be/updated");
        assert_eq!(loaded[1].extractor.as_deref(), Some("YoutubeLive"));
        assert_eq!(loaded[1].engine_kind, EngineKind::NativeHttp);
        assert!(loaded[1].is_live);

        // Removing `active` from queue must clean its orphan log row in `queue_task_logs` (2.3).
        store.replace_queue_tasks(&[completed.clone()]).await.unwrap();
        let remaining_logs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queue_task_logs")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(remaining_logs, 1);

        // Clearing entire queue cleans remaining log rows too (2.3).
        store.replace_queue_tasks(&[]).await.unwrap();
        let logs_after_clear: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queue_task_logs")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(logs_after_clear, 0);
    }
}
