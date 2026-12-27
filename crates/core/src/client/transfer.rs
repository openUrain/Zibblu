use super::{
    Client, MediaDescriptor, MediaVariant, OnlineError, ensure_new_destination,
    local_sync::persist_message, media_store, read_limited, staging, unix_millis,
};
use crate::{
    Attachment, CHUNK_SIZE, ContentAck, ForwardRequest, ForwardResult, ForwardTarget,
    ForwardUploadProgress, ForwardUploadRequest, MAX_PASTED_IMAGE_BYTES, Message, Publication,
    UploadProgress, User,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom},
    task::JoinHandle,
};
use uuid::Uuid;

const MAX_PENDING: i64 = 8;
const MAX_RUNNING: usize = 2;
const RETRY_AFTER_MS: i64 = 2_000;
const MAX_STALLED_UPLOADS: u8 = 3;

#[derive(Debug, thiserror::Error)]
#[error("The staged attachment is missing or incomplete")]
struct MissingStagedUpload;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Upload,
    Download,
}

impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Download => "download",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Running,
    Queued,
    Paused,
    Failed,
    Expired,
    Complete,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transfer {
    pub attachment: Attachment,
    pub conversation_id: Uuid,
    pub direction: Direction,
    pub status: TransferStatus,
    pub received: u64,
    pub error: Option<String>,
    #[serde(default)]
    pub sharer: Option<User>,
    // Only the activity is exposed to the UI. The chosen path stays in the native job.
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub saving_as: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ViewerForwardItem {
    pub target: ForwardTarget,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ForwardGroup {
    batch_id: Uuid,
    leader_id: Uuid,
    #[serde(default)]
    batch_targets: Vec<ForwardTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct DirectForward {
    source_id: Uuid,
    request: ForwardRequest,
}

#[derive(Serialize, Deserialize)]
struct Job {
    #[serde(flatten)]
    transfer: Transfer,
    destination: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overwrite: Option<OverwriteTarget>,
    #[serde(default)]
    publishing: bool,
    #[serde(default)]
    retry_at: i64,
    #[serde(default)]
    stalled_attempts: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forward_group: Option<ForwardGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direct_forward: Option<DirectForward>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OverwriteTarget {
    volume: u32,
    index: u64,
    size: u64,
    last_write: u64,
}

pub(super) type JobKey = (Uuid, Direction);

pub(super) struct Active {
    conversation: Uuid,
    interrupt: Arc<tokio::sync::Notify>,
    stop: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OriginalDownloadStatus {
    pub attachment_id: Uuid,
    pub status: String,
    pub received: u64,
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub(super) struct OriginalVideoJob {
    conversation: Uuid,
    status: Arc<std::sync::Mutex<OriginalDownloadStatus>>,
    stop: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
}

impl Job {
    fn new(attachment: Attachment, conversation_id: Uuid, direction: Direction) -> Self {
        Self {
            transfer: Transfer {
                attachment,
                conversation_id,
                direction,
                status: TransferStatus::Paused,
                received: 0,
                error: None,
                sharer: None,
                saving_as: false,
                created_at: None,
            },
            destination: None,
            background: false,
            overwrite: None,
            publishing: false,
            retry_at: 0,
            stalled_attempts: 0,
            forward_group: None,
            direct_forward: None,
        }
    }

    fn key(&self) -> JobKey {
        (self.transfer.attachment.id, self.transfer.direction)
    }
}

impl Client {
    pub fn enable_auto_downloads(&self) {
        self.auto_downloads.store(true, Ordering::Relaxed);
    }

    pub(super) fn should_auto_download(&self, message: &Message, now: i64) -> bool {
        if message.sender.id == self.user.id
            || message.ai_provider.is_some()
            || message.recalled
            || message.expired.is_some()
            || message.expires_at.is_some_and(|expiry| expiry <= now)
        {
            return false;
        }
        let Some(file) = &message.attachment else {
            return false;
        };
        // Match the client's media gallery, including formats with no inline preview.
        file.kind == crate::AttachmentKind::Folder
            || !file.name.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png"
                        | "apng"
                        | "jpg"
                        | "jpeg"
                        | "gif"
                        | "webp"
                        | "bmp"
                        | "avif"
                        | "heic"
                        | "heif"
                        | "tif"
                        | "tiff"
                        | "svg"
                        | "ico"
                        | "mp4"
                        | "m4v"
                        | "webm"
                        | "mov"
                        | "avi"
                        | "mkv"
                        | "wmv"
                        | "flv"
                        | "mpg"
                        | "mpeg"
                        | "3gp"
                        | "ogv"
                )
            })
    }

    pub(super) async fn queue_incoming_file(
        db: &mut SqliteConnection,
        message: Message,
    ) -> Result<bool> {
        let Some(file) = message.attachment else {
            return Ok(false);
        };
        let mut job = Job::new(file, message.conversation_id, Direction::Download);
        job.background = true;
        job.transfer.status = TransferStatus::Queued;
        job.transfer.sharer = Some(message.sender);
        // Use the final directory and message state, after same-page recalls and deduplication.
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO transfers (id, direction, payload)
             SELECT ?1, 'download', ?2 FROM preview_eligible p
             WHERE p.seq = ?3 AND p.attachment_id = ?1
               AND NOT EXISTS (SELECT 1 FROM cancelled_downloads WHERE id = ?1)
               AND NOT EXISTS (SELECT 1 FROM conversation_prefs
                   WHERE conversation_id = p.conversation_id AND hidden_at_seq >= ?3)
               AND NOT EXISTS (SELECT 1 FROM media_refs r JOIN media_files f ON f.id = r.file_id
                   WHERE r.ref_kind = 'message' AND r.ref_id = CAST(?3 AS TEXT)
                     AND r.variant = 'attachment' AND f.status = 'available')",
        )
        .bind(job.transfer.attachment.id.to_string())
        .bind(serde_json::to_string(&job)?)
        .bind(message.seq)
        .execute(db)
        .await?;
        Ok(inserted.rows_affected() > 0)
    }

    pub(super) async fn cancel_message_download(
        db: &mut SqliteConnection,
        id: &str,
        recalled: bool,
        cancelled: &mut Vec<Uuid>,
    ) -> Result<()> {
        // Local deletion preserves an explicit Save As. A recall also stops pending exports.
        let deleted = sqlx::query(
            "DELETE FROM transfers WHERE id = ? AND direction = 'download'
             AND (? OR json_extract(payload, '$.destination') IS NULL)",
        )
        .bind(id)
        .bind(recalled)
        .execute(&mut *db)
        .await?;
        if recalled || deleted.rows_affected() > 0 {
            sqlx::query("INSERT OR IGNORE INTO cancelled_downloads (id) VALUES (?)")
                .bind(id)
                .execute(db)
                .await?;
            cancelled.push(Uuid::parse_str(id)?);
        }
        Ok(())
    }

    pub(super) async fn finish_cancelled_downloads(
        &self,
        workers: &HashMap<JobKey, Active>,
        downloads: Vec<Uuid>,
    ) {
        for id in downloads {
            let key = (id, Direction::Download);
            if let Some(active) = workers.get(&key) {
                active.stop.store(true, Ordering::Relaxed);
            } else {
                let _ = fs::remove_file(self.spool(key)).await;
            }
        }
    }

    pub async fn hide_pending_upload(&self, conversation: Uuid, id: Uuid) -> Result<()> {
        self.ensure_open()?;
        let prepare = self.prepare_gate.lock().await;
        let workers = self.workers.lock().await;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let chat = conversation.to_string();
        let published: Option<i64> = sqlx::query_scalar("SELECT seq FROM inbox WHERE attachment_id = ? AND conversation_id = ?")
            .bind(id.to_string()).bind(&chat).fetch_optional(&mut *tx).await?;
        if let Some(seq) = published {
            tx.commit().await?;
            drop(workers);
            drop(prepare);
            return self.hide_message(conversation, seq).await;
        }
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM transfers WHERE id = ? AND direction = 'upload'
            AND json_extract(payload, '$.conversation_id') = ? AND json_extract(payload, '$.status') <> 'complete')")
            .bind(id.to_string()).bind(&chat).fetch_one(&mut *tx).await?;
        ensure!(exists, "This upload is unavailable");
        sqlx::query("INSERT OR IGNORE INTO local_suppressed_sends (kind, id, conversation_id) VALUES ('upload', ?, ?)")
            .bind(id.to_string()).bind(&chat).execute(&mut *tx).await?;
        sqlx::query("UPDATE transfers SET payload = json_set(payload, '$.status', 'queued', '$.retry_at', 0)
            WHERE id = ? AND direction = 'upload' AND json_extract(payload, '$.status') IN ('paused','failed','expired')")
            .bind(id.to_string()).execute(&mut *tx).await?;
        let paths = release_detached_upload_media(&mut tx, &chat, Some(id)).await?;
        tx.commit().await?;
        self.remove_rel_paths(paths).await;
        self.history_changed();
        Ok(())
    }

    pub(super) async fn delete_received_history(&self, conversation: Uuid, seq: Option<i64>, delete_chat: bool) -> Result<()> {
        self.ensure_open()?;
        ensure!(seq != Some(0), "This message is unavailable");
        let _prepare = self.prepare_gate.lock().await;
        let workers = self.workers.lock().await;
        let chat = conversation.to_string();
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if let Some(seq) = seq.filter(|seq| *seq < 0) {
            let id = seq.checked_neg().context("Invalid message ID")?;
            let nonce: Option<String> = sqlx::query_scalar(
                "SELECT nonce FROM outbox WHERE id = ? AND conversation_id = ?",
            ).bind(id).bind(&chat).fetch_optional(&mut *tx).await?;
            let nonce = nonce.context("This message is unavailable")?;
            sqlx::query("INSERT OR IGNORE INTO local_suppressed_sends (kind, id, conversation_id) VALUES ('text', ?, ?)")
                .bind(&nonce).bind(&chat).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM outbox WHERE id = ? AND blocked = 1")
                .bind(id).execute(&mut *tx).await?;
            tx.commit().await?;
            self.history_changed();
            return Ok(());
        }
        let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT i.seq, coalesce(i.attachment_id, h.attachment_id) FROM inbox i
                LEFT JOIN hidden_messages h ON h.seq = i.seq
                WHERE i.conversation_id = ?1 AND (?2 IS NULL OR i.seq = ?2)",
        )
        .bind(&chat)
        .bind(seq)
        .fetch_all(&mut *tx)
        .await?;
        if let Some(seq) = seq
            && rows.is_empty()
        {
            let deleted: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ? AND conversation_id = ?)",
            ).bind(seq).bind(&chat).fetch_one(&mut *tx).await?;
            ensure!(deleted, "This message is unavailable");
        }
        sqlx::query(
            "INSERT OR IGNORE INTO local_deleted_messages (seq, conversation_id, attachment_id)
                SELECT i.seq, i.conversation_id, coalesce(i.attachment_id, h.attachment_id)
                FROM inbox i LEFT JOIN hidden_messages h ON h.seq = i.seq
                WHERE i.conversation_id = ?1 AND (?2 IS NULL OR i.seq = ?2)",
        ).bind(&chat).bind(seq).execute(&mut *tx).await?;
        sqlx::query(
            "DELETE FROM hidden_messages WHERE seq IN (
                SELECT seq FROM inbox WHERE conversation_id = ?1 AND (?2 IS NULL OR seq = ?2))",
        ).bind(&chat).bind(seq).execute(&mut *tx).await?;
        // Remove the entire selected set before releasing refs so dedup cannot rebind a deleted sibling.
        sqlx::query("DELETE FROM inbox WHERE conversation_id = ?1 AND (?2 IS NULL OR seq = ?2)")
            .bind(&chat).bind(seq).execute(&mut *tx).await?;
        let mut media_paths = Vec::new();
        let mut legacy_files = Vec::new();
        let mut downloads = Vec::new();
        if seq.is_none() {
            sqlx::query("INSERT OR IGNORE INTO local_suppressed_sends (kind, id, conversation_id)
                SELECT 'text', nonce, conversation_id FROM outbox WHERE conversation_id = ?")
                .bind(&chat).execute(&mut *tx).await?;
            sqlx::query("INSERT OR IGNORE INTO local_suppressed_sends (kind, id, conversation_id)
                SELECT 'upload', id, ?1 FROM transfers WHERE direction = 'upload'
                    AND json_extract(payload, '$.conversation_id') = ?1
                    AND json_extract(payload, '$.status') <> 'complete'")
                .bind(&chat).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM outbox WHERE conversation_id = ? AND blocked = 1")
                .bind(&chat).execute(&mut *tx).await?;
            sqlx::query("UPDATE transfers SET payload = json_set(payload, '$.status', 'queued', '$.retry_at', 0)
                WHERE direction = 'upload' AND json_extract(payload, '$.conversation_id') = ?
                    AND json_extract(payload, '$.status') IN ('paused', 'failed', 'expired')")
                .bind(&chat).execute(&mut *tx).await?;
            media_paths.extend(release_detached_upload_media(&mut tx, &chat, None).await?);
        }
        if delete_chat {
            sqlx::query("INSERT OR IGNORE INTO local_deleted_chats (conversation_id) VALUES (?)")
                .bind(&chat).execute(&mut *tx).await?;
            let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM transfers WHERE direction = 'download'
                AND json_extract(payload, '$.conversation_id') = ?")
                .bind(&chat).fetch_all(&mut *tx).await?;
            for id in ids {
                sqlx::query("INSERT OR IGNORE INTO cancelled_downloads (id) VALUES (?)")
                    .bind(&id).execute(&mut *tx).await?;
                media_paths.extend(media_store::release_media_refs_in_tx(&mut tx, "download", &id).await?);
                downloads.push(Uuid::parse_str(&id)?);
            }
            sqlx::query("DELETE FROM transfers WHERE direction = 'download' AND json_extract(payload, '$.conversation_id') = ?")
                .bind(&chat).execute(&mut *tx).await?;
        }
        for &(seq, ref attachment_id) in &rows {
            if let Some(id) = attachment_id.as_ref() {
                sqlx::query("INSERT OR IGNORE INTO local_suppressed_sends (kind, id, conversation_id)
                    SELECT 'upload', id, ?2 FROM transfers WHERE id = ?1 AND direction = 'upload'
                    AND json_extract(payload, '$.status') <> 'complete'")
                    .bind(id).bind(&chat).execute(&mut *tx).await?;
                if !delete_chat {
                    Self::cancel_message_download(&mut tx, id, false, &mut downloads).await?;
                    // An already requested external save owns its original independently of the message.
                    sqlx::query("INSERT OR IGNORE INTO media_refs (file_id, ref_kind, ref_id, conversation_id, attachment_id, variant, created_at)
                        SELECT r.file_id, 'download', ?1, r.conversation_id, r.attachment_id, r.variant, ?3
                        FROM media_refs r JOIN transfers t ON t.id = ?1 AND t.direction = 'download'
                        WHERE r.ref_kind = 'message' AND r.ref_id = ?2 AND r.attachment_id = ?1
                        AND r.variant IN ('image_original', 'video_original', 'attachment')
                        AND json_extract(t.payload, '$.status') <> 'complete'")
                        .bind(id).bind(seq.to_string()).bind(unix_millis()).execute(&mut *tx).await?;
                }
            }
            media_paths.extend(media_store::release_media_refs_in_tx(
                &mut tx, "message", &seq.to_string(),
            ).await?);
            sqlx::query("DELETE FROM media_previews WHERE message_seq = ?")
                .bind(seq).execute(&mut *tx).await?;
            let legacy: Option<String> = sqlx::query_scalar(
                "DELETE FROM local_files WHERE message_seq = ? RETURNING id",
            ).bind(seq).fetch_optional(&mut *tx).await?;
            if let Some(id) = legacy {
                legacy_files.push(id);
            }
            if let Some(id) = attachment_id.as_ref() {
                sqlx::query(
                    "DELETE FROM transfers WHERE id = ? AND json_extract(payload, '$.status') = 'complete'",
                ).bind(id).execute(&mut *tx).await?;
            }
        }
        if seq.is_none() {
            sqlx::query("DELETE FROM local_read_positions WHERE conversation_id = ?")
                .bind(&chat).execute(&mut *tx).await?;
            super::ai_prompts::delete_ai_prompts_in_tx(&mut tx, conversation).await?;
        }
        if delete_chat {
            sqlx::query("DELETE FROM conversation_prefs WHERE conversation_id = ?")
                .bind(&chat).execute(&mut *tx).await?;
        }
        // Signal active downloads before committing cancellation; external files already published remain user-owned.
        for id in &downloads {
            if let Some(active) = workers.get(&(*id, Direction::Download)) {
                active.stop.store(true, Ordering::Relaxed);
            }
        }
        if seq.is_none() || delete_chat {
            media_store::cleanup_unreferenced_video_partials_in_tx(&mut tx, &chat, &mut media_paths).await?;
        } else if !rows.is_empty() {
            media_store::cleanup_unreferenced_video_partials_in_tx(&mut tx, &chat, &mut media_paths).await?;
        }
        tx.commit().await?;
        self.finish_cancelled_downloads(&workers, downloads).await;
        drop(workers);
        {
            let jobs = self.original_video_jobs.lock().await;
            for (att_id, job) in jobs.iter() {
                if job.conversation == conversation
                    && (seq.is_none() || rows.iter().any(|(_, id)| id.as_deref() == Some(&att_id.to_string())))
                {
                    job.stop.store(true, Ordering::Relaxed);
                }
            }
        }
        self.remove_rel_paths(media_paths).await;
        if seq.is_none() { let _ = self.reclaim_ai_prompt_files().await; }
        for id in legacy_files {
            if let Ok(id) = Uuid::parse_str(&id) {
                let _ = fs::remove_file(self.managed_files.join(id.to_string())).await;
            }
        }
        self.history_changed();
        Ok(())
    }

    pub(super) async fn migrate_hidden_history(&self) -> Result<()> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.conversation_id, i.seq FROM inbox i JOIN hidden_messages h ON h.seq = i.seq",
        ).fetch_all(&self.db).await?;
        for (conversation, seq) in rows {
            self.delete_received_history(Uuid::parse_str(&conversation)?, Some(seq), false).await?;
        }
        Ok(())
    }

    pub(super) async fn restore_upload_times(&self) -> Result<()> {
        let deleted_attachments: Vec<String> = sqlx::query_scalar(
            "SELECT attachment_id FROM local_deleted_messages WHERE attachment_id IS NOT NULL",
        ).fetch_all(&self.db).await?;
        for id in deleted_attachments {
            if let Ok(id) = Uuid::parse_str(&id) {
                let _ = fs::remove_file(self.managed_files.join(id.to_string())).await;
            }
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let stale_downloads: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT ref_id FROM media_refs r WHERE r.ref_kind = 'download'
                AND NOT EXISTS (SELECT 1 FROM transfers t WHERE t.id = r.ref_id AND t.direction = 'download'
                    AND json_extract(t.payload, '$.status') <> 'complete')",
        ).fetch_all(&mut *tx).await?;
        let mut paths = Vec::new();
        for id in stale_downloads {
            paths.extend(media_store::release_media_refs_in_tx(&mut tx, "download", &id).await?);
        }
        tx.commit().await?;
        self.remove_rel_paths(paths).await;
        let retired: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, 'download' FROM cancelled_downloads
             UNION SELECT id, 'upload' FROM local_suppressed_sends s WHERE s.kind = 'upload'
                AND NOT EXISTS (SELECT 1 FROM transfers t WHERE t.id = s.id AND t.direction = 'upload')",
        ).fetch_all(&self.db).await?;
        for (id, direction) in retired {
            if let Ok(id) = Uuid::parse_str(&id) {
                let direction = if direction == "upload" { Direction::Upload } else { Direction::Download };
                let _ = fs::remove_file(self.spool((id, direction))).await;
            }
        }
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT payload FROM transfers WHERE direction = 'upload'
             AND json_extract(payload, '$.status') <> 'complete'
             AND json_extract(payload, '$.created_at') IS NULL",
        ).fetch_all(&self.db).await?;
        for row in rows {
            let mut job: Job = serde_json::from_str(&row)?;
            let time = fs::metadata(self.spool(job.key())).await.ok()
                .and_then(|metadata| metadata.created().or_else(|_| metadata.modified()).ok())
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
            if let Some(time) = time {
                job.transfer.created_at = Some(time.as_millis() as i64);
                self.store_job(&job).await?;
            }
        }
        Ok(())
    }

    pub async fn saved_destination(&self, id: Uuid) -> Result<Option<PathBuf>> {
        self.ensure_open()?;
        let file = self.attachment(id).await?.attachment.context("This attachment is unavailable")?;
        let job = self.job((id, Direction::Download)).await?
            .filter(|job| job.transfer.status == TransferStatus::Complete && job.transfer.attachment == file)
            .context("Save this attachment before opening it")?;
        let Some(path) = job.destination else {
            return Ok(None);
        };
        let verified = tokio::task::spawn_blocking(move || {
            verify_file(&path, &file).ok().map(|()| (path, file))
        })
        .await?;
        self.ensure_open()?;
        let Some((path, file)) = verified else { return Ok(None) };
        ensure!(self.attachment(id).await?.attachment == Some(file), "This attachment is unavailable");
        Ok(Some(path))
    }

    pub async fn verified_attachment_path(&self, id: Uuid) -> Result<Option<PathBuf>> {
        let message = self.preview_attachment(id).await?;
        let file = message
            .attachment
            .filter(Attachment::is_valid)
            .context("Invalid attachment")?;
        let Some((row, path, _)) = self
            .verified_media_path(
                message.conversation_id,
                message.seq,
                Some(id),
                MediaVariant::for_attachment(&file),
                &file.sha256,
                false,
            )
            .await?
        else {
            if message.local_file {
                self.history_changed();
            }
            return Ok(None);
        };
        // Hash against the message itself. A matching cache index alone cannot authorize opening a file.
        let verified = tokio::task::spawn_blocking(move || {
            verify_file(&path, &file).ok().map(|()| (path, file))
        })
        .await?;
        let Some((path, file)) = verified else {
            self.mark_media_status(row, "corrupted").await;
            self.history_changed();
            return Ok(None);
        };
        let current = self.preview_attachment(id).await?;
        ensure!(
            current.seq == message.seq
                && current.conversation_id == message.conversation_id
                && current.attachment.as_ref() == Some(&file),
            "This attachment is unavailable"
        );
        Ok(Some(path))
    }

    pub async fn transfers(&self) -> Result<Vec<Transfer>> {
        self.read_transfers(true).await
    }

    /// The timeline already reports managed files through Message::local_file.
    pub async fn transfers_for_ui(&self) -> Result<Vec<Transfer>> {
        self.read_transfers(false).await
    }

    async fn read_transfers(&self, include_managed_files: bool) -> Result<Vec<Transfer>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT t.payload, json_extract(i.payload, '$.sender') FROM transfers t
             LEFT JOIN inbox i ON t.id = i.attachment_id
             WHERE (json_extract(t.payload, '$.status') <> 'complete'
                OR NOT EXISTS (SELECT 1 FROM hidden_messages h WHERE h.attachment_id = t.id))
                AND (? OR t.direction <> 'download' OR json_extract(t.payload, '$.status') <> 'complete'
                    OR json_extract(t.payload, '$.destination') IS NOT NULL
                    OR EXISTS (SELECT 1 FROM media_refs r WHERE r.attachment_id = t.id
                        AND r.ref_kind = 'message' AND r.variant IN ('image_original', 'video_original')))
                AND NOT EXISTS (SELECT 1 FROM local_suppressed_sends s WHERE s.kind = 'upload' AND t.direction = 'upload' AND s.id = t.id)
                AND ((t.direction = 'download' AND json_extract(t.payload, '$.status') <> 'complete')
                    OR NOT EXISTS (SELECT 1 FROM local_deleted_messages d WHERE d.attachment_id = t.id))
             ORDER BY t.rowid DESC",
        )
        .bind(include_managed_files)
        .fetch_all(&self.db)
        .await?;
        rows.into_iter()
            .map(|(json, sender)| {
                let job = serde_json::from_str::<Job>(&json)?;
                let mut transfer = job.transfer;
                transfer.saving_as =
                    job.destination.is_some() && transfer.direction == Direction::Download;
                if transfer.sharer.is_none() {
                    transfer.sharer = if transfer.direction == Direction::Upload {
                        Some(self.current_user())
                    } else {
                        sender
                            .map(|value| serde_json::from_str(&value))
                            .transpose()?
                    };
                }
                Ok(transfer)
            })
            .collect()
    }

    /// Keep the request and target UUIDs unchanged when retrying an uncertain result.
    pub async fn forward_attachment(
        self: &Arc<Self>,
        source_id: Uuid,
        request: &ForwardRequest,
    ) -> Result<Vec<ForwardResult>> {
        self.ensure_open()?;
        let route = format!("/v2/files/{source_id}/forward");
        let mut results = self.forward_results(&route, request).await?;
        let needs_upload = results.iter().any(|item| item.status == 410);
        if !needs_upload && !results.iter().any(|item| item.publication.is_some()) {
            return Ok(results);
        }
        // A direct forward never downloads the original. A verified cached original can
        // also restore target caches after an earlier publication response was lost.
        let Ok(message) = self.attachment(source_id).await else { return Ok(results); };
        let Some(original) = message.attachment else { return Ok(results); };
        if message.recalled || !message.local_file {
            return Ok(results);
        }
        // Use the media store's active-temp guard so cleanup skips the snapshot
        // during forwarding, but can reclaim abandoned snapshots after a crash.
        let prefix = format!("forward-{}-", Uuid::new_v4());
        let _snapshot_guard = media_store::ActiveTempGuard::track(&self.active_tmp, prefix.clone());
        let staged: Result<Option<tempfile::TempPath>> = async {
            if !self.ensure_message_authorized_for_cache(message.conversation_id, message.seq).await? {
                return Ok(None);
            }
            let cached = self.verified_media_path(
                message.conversation_id, message.seq, Some(source_id),
                MediaVariant::for_attachment(&original), &original.sha256, true,
            ).await?;
            let (_, path, _) = cached.filter(|(_, _, size)| *size == original.size)
                .context("The local original failed verification.")?;
            let expected = original.clone();
            let destination = media_store::fs_path(&self.media_root().join("tmp").join("snapshot.part"));
            let staged = tokio::task::spawn_blocking(move || {
                stage_publication(&path, &destination, &expected, &prefix)
            }).await??;
            Ok(Some(staged))
        }.await;
        let staged = match staged {
            Ok(Some(path)) => path,
            Ok(None) => return Ok(results),
            Err(error) => {
                for item in &mut results {
                    if item.status == 410 {
                        item.status = 422;
                        item.error = Some(error.to_string());
                    } else if item.publication.is_some() {
                        item.cache_error = Some(error.to_string());
                    }
                }
                return Ok(results);
            }
        };
        if needs_upload {
            self.ensure_open()?;
            let upload: ForwardUploadProgress = self.api.json(
                self.api.request(Method::POST, &format!("/v2/files/{source_id}/forward-upload"))
                    .json(&ForwardUploadRequest { request: request.clone(), original: original.clone() }),
            ).await?;
            let mut received = upload.progress.received;
            ensure!(received <= original.size
                && (received == original.size || received % CHUNK_SIZE == 0)
                && (!upload.progress.complete || received == original.size), OnlineError::InvalidResponse);
            if !upload.progress.complete {
                let mut file = fs::File::open(&staged).await?;
                file.seek(SeekFrom::Start(received)).await?;
                while received < original.size {
                    self.ensure_open()?;
                    let len = (original.size - received).min(CHUNK_SIZE);
                    let mut bytes = vec![0; len as usize];
                    file.read_exact(&mut bytes).await?;
                    let progress: UploadProgress = self.api.json(
                        self.api.request(Method::PUT, &format!("/v1/files/{}/chunks/{received}", upload.id))
                            .body(bytes),
                    ).await?;
                    ensure!(progress.received == received + len && !progress.complete,
                        OnlineError::InvalidResponse);
                    received = progress.received;
                }
            }
            results = self.forward_results(&route, request).await?;

        }
        // Publication and cache recovery have separate outcomes. Never turn a known
        // committed target into a failed send because its local cache could not converge.
        if let Err(error) = self.sync_inbox().await {
            for item in &mut results {
                if item.publication.is_some() { item.cache_error = Some(error.to_string()); }
            }
            return Ok(results);
        }
        for item in &mut results {
            if let Some(stamp) = item.publication.as_ref()
                && let Err(error) = self.cache_forwarded_original(
                    &item.target, stamp, &original, &staged,
                ).await
            {
                item.cache_error = Some(error.to_string());
            }
        }
        self.history_changed();
        Ok(results)
    }

    fn validate_forward_targets(batch_id: Uuid, targets: &[ForwardTarget]) -> Result<()> {
        ensure!(
            !batch_id.is_nil() && (1..=9).contains(&targets.len()),
            "Choose one to nine target conversations"
        );
        let mut chats = std::collections::HashSet::with_capacity(targets.len());
        let mut ids = std::collections::HashSet::with_capacity(targets.len());
        for target in targets {
            ensure!(
                !target.attachment_id.is_nil()
                    && chats.insert(target.conversation_id)
                    && ids.insert(target.attachment_id),
                "Target conversations and attachment IDs must be unique"
            );
        }
        Ok(())
    }

    async fn is_discarded_upload(&self, id: Uuid) -> Result<bool> {
        let mut conn = self.db.acquire().await?;
        is_discarded_upload_in_tx(&mut conn, id).await
    }

    pub async fn queue_edited_media_batch(
        self: &Arc<Self>,
        file_name: String,
        source_path: PathBuf,
        batch_id: Uuid,
        targets: Vec<ForwardTarget>,
    ) -> Result<Vec<Transfer>> {
        Self::validate_forward_targets(batch_id, &targets)?;
        let _prepare = self.prepare_gate.lock().await;
        self.ensure_open()?;
        let directory = self.membership_directory().await?;
        enum BatchTargetState {
            Existing(Job),
            Discarded,
            New,
        }
        let mut target_states = Vec::with_capacity(targets.len());
        let mut has_new = false;
        for target in &targets {
            if let Some(existing) = self.job((target.attachment_id, Direction::Upload)).await? {
                ensure!(
                    !self.is_suppressed_upload(target.attachment_id).await?,
                    "This upload was deleted locally"
                );
                ensure!(
                    directory
                        .conversations
                        .iter()
                        .any(|chat| chat.id == target.conversation_id),
                    "Select an available conversation before sharing"
                );
                ensure!(
                    existing.transfer.conversation_id == target.conversation_id,
                    "This attachment belongs to another conversation"
                );
                target_states.push(BatchTargetState::Existing(existing));
            } else if self.is_discarded_upload(target.attachment_id).await? {
                target_states.push(BatchTargetState::Discarded);
            } else {
                ensure!(
                    !self.is_suppressed_upload(target.attachment_id).await?,
                    "This upload was deleted locally"
                );
                ensure!(
                    directory
                        .conversations
                        .iter()
                        .any(|chat| chat.id == target.conversation_id),
                    "Select an available conversation before sharing"
                );
                target_states.push(BatchTargetState::New);
                has_new = true;
            }
        }
        if has_new {
            self.check_capacity().await?;
        }

        let mut created_spools: Vec<PathBuf> = Vec::new();
        let stage_res: Result<(Vec<Attachment>, Vec<Job>)> = async {
            let mut template_attachment: Option<(Attachment, PathBuf)> = None;
            let mut batch_attachments = Vec::with_capacity(targets.len());

            for (target, state) in targets.iter().zip(target_states.iter()) {
                match state {
                    BatchTargetState::Existing(job) => {
                        batch_attachments.push(Some(job.transfer.attachment.clone()));
                        continue;
                    }
                    BatchTargetState::Discarded => {
                        batch_attachments.push(None);
                        continue;
                    }
                    BatchTargetState::New => {}
                }
                let spool = self.spool((target.attachment_id, Direction::Upload));
                if let Some((ref first_att, ref first_spool)) = template_attachment {
                    let src = first_spool.clone();
                    let dst = spool.clone();
                    tokio::task::spawn_blocking(move || -> Result<()> {
                        if std::fs::hard_link(&src, &dst).is_err() {
                            std::fs::copy(&src, &dst)?;
                        }
                        Ok(())
                    })
                    .await??;
                    created_spools.push(spool);
                    let mut cloned = first_att.clone();
                    cloned.id = target.attachment_id;
                    batch_attachments.push(Some(cloned));
                } else {
                    let src = source_path.clone();
                    let name = file_name.clone();
                    let dst = spool.clone();
                    let att_id = target.attachment_id;
                    let attachment = tokio::task::spawn_blocking(move || {
                        staging::stage_file_with_name(&src, &name, &dst, att_id)
                    })
                    .await??;
                    created_spools.push(spool.clone());
                    template_attachment = Some((attachment.clone(), spool));
                    batch_attachments.push(Some(attachment));
                }
            }

            let leader_id = targets[0].attachment_id;
            let follower_targets = targets[1..].to_vec();
            let now = self.server_now();
            let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
            let mut jobs = Vec::with_capacity(targets.len());
            for ((target, state), attachment) in targets
                .iter()
                .zip(target_states.into_iter())
                .zip(batch_attachments.into_iter())
            {
                let job = match (state, attachment) {
                    (BatchTargetState::Discarded, _) | (_, None) => continue,
                    (BatchTargetState::Existing(mut existing), _) => {
                        let conv = target.conversation_id.to_string();
                        sqlx::query("DELETE FROM local_deleted_chats WHERE conversation_id = ?")
                            .bind(&conv)
                            .execute(&mut *tx)
                            .await?;
                        sqlx::query(
                            "UPDATE conversation_prefs SET hidden_at_seq = NULL
                             WHERE conversation_id = ? AND hidden_at_seq IS NOT NULL",
                        )
                        .bind(&conv)
                        .execute(&mut *tx)
                        .await?;
                        if matches!(
                            existing.transfer.status,
                            TransferStatus::Paused | TransferStatus::Failed
                        ) {
                            existing.transfer.status = TransferStatus::Queued;
                            existing.transfer.error = None;
                            existing.retry_at = 0;
                            store_job(&mut tx, &existing).await?;
                        }
                        existing
                    }
                    (BatchTargetState::New, Some(attachment)) => {
                        let conv = target.conversation_id.to_string();
                        sqlx::query("DELETE FROM local_deleted_chats WHERE conversation_id = ?")
                            .bind(&conv)
                            .execute(&mut *tx)
                            .await?;
                        sqlx::query(
                            "UPDATE conversation_prefs SET hidden_at_seq = NULL
                             WHERE conversation_id = ? AND hidden_at_seq IS NOT NULL",
                        )
                        .bind(&conv)
                        .execute(&mut *tx)
                        .await?;
                        let mut job = Job::new(attachment, target.conversation_id, Direction::Upload);
                        job.transfer.sharer = Some(self.current_user());
                        job.transfer.created_at = Some(now);
                        job.transfer.status = TransferStatus::Queued;
                        job.forward_group = Some(ForwardGroup {
                            batch_id,
                            leader_id,
                            batch_targets: if target.attachment_id == leader_id {
                                Vec::new()
                            } else {
                                follower_targets.clone()
                            },
                        });
                        store_job(&mut tx, &job).await?;
                        job
                    }
                };
                jobs.push(job);
            }
            tx.commit().await?;
            Ok((Vec::new(), jobs))
        }
        .await;

        let (_, jobs) = match stage_res {
            Ok(ok) => ok,
            Err(err) => {
                for spool in created_spools {
                    let _ = fs::remove_file(spool).await;
                }
                return Err(err);
            }
        };

        self.history_changed();
        let _ = self.resume_queued().await;
        Ok(jobs.into_iter().map(|job| job.transfer).collect())
    }

    pub async fn forward_or_queue_media(
        self: &Arc<Self>,
        source_id: Uuid,
        request: &ForwardRequest,
    ) -> Result<Vec<ViewerForwardItem>> {
        Self::validate_forward_targets(request.batch_id, &request.targets)?;
        {
            let _prepare = self.prepare_gate.lock().await;
            self.ensure_open()?;
            let source_msg = self.attachment(source_id).await?;
            ensure!(!source_msg.recalled, "This attachment was recalled");
            let source_att = source_msg
                .attachment
                .filter(Attachment::is_valid)
                .context("Invalid attachment")?;
            let directory = self.membership_directory().await?;

            enum DirectTargetState {
                Existing(Job),
                Discarded,
                New,
            }
            let mut target_states = Vec::with_capacity(request.targets.len());
            let mut has_new = false;
            for target in &request.targets {
                if let Some(existing) = self.job((target.attachment_id, Direction::Upload)).await? {
                    ensure!(
                        !self.is_suppressed_upload(target.attachment_id).await?,
                        "This upload was deleted locally"
                    );
                    ensure!(
                        directory
                            .conversations
                            .iter()
                            .any(|chat| chat.id == target.conversation_id),
                        "Select an available conversation before sharing"
                    );
                    ensure!(
                        existing.transfer.conversation_id == target.conversation_id
                            && existing.direct_forward.as_ref().is_some_and(|df| {
                                df.source_id == source_id
                                    && df.request.batch_id == request.batch_id
                                    && df.request.targets == request.targets
                            }),
                        "The forwarding batch changed. Use the original request."
                    );
                    target_states.push(DirectTargetState::Existing(existing));
                } else if self.is_discarded_upload(target.attachment_id).await? {
                    target_states.push(DirectTargetState::Discarded);
                } else {
                    ensure!(
                        !self.is_suppressed_upload(target.attachment_id).await?,
                        "This upload was deleted locally"
                    );
                    ensure!(
                        directory
                            .conversations
                            .iter()
                            .any(|chat| chat.id == target.conversation_id),
                        "Select an available conversation before sharing"
                    );
                    target_states.push(DirectTargetState::New);
                    has_new = true;
                }
            }
            if has_new {
                self.check_capacity().await?;
            }

            let normalized_request = ForwardRequest {
                batch_id: request.batch_id,
                targets: request.targets.clone(),
                skip_attachment_ids: Vec::new(),
            };
            let now = self.server_now();
            let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
            for (target, state) in request.targets.iter().zip(target_states.into_iter()) {
                match state {
                    DirectTargetState::Discarded => continue,
                    DirectTargetState::Existing(mut existing) => {
                        let conv = target.conversation_id.to_string();
                        sqlx::query("DELETE FROM local_deleted_chats WHERE conversation_id = ?")
                            .bind(&conv)
                            .execute(&mut *tx)
                            .await?;
                        sqlx::query(
                            "UPDATE conversation_prefs SET hidden_at_seq = NULL
                             WHERE conversation_id = ? AND hidden_at_seq IS NOT NULL",
                        )
                        .bind(&conv)
                        .execute(&mut *tx)
                        .await?;
                        if matches!(
                            existing.transfer.status,
                            TransferStatus::Paused | TransferStatus::Failed | TransferStatus::Expired
                        ) {
                            existing.transfer.status = TransferStatus::Queued;
                            existing.transfer.error = None;
                            existing.retry_at = 0;
                            store_job(&mut tx, &existing).await?;
                        }
                    }
                    DirectTargetState::New => {
                        let conv = target.conversation_id.to_string();
                        sqlx::query("DELETE FROM local_deleted_chats WHERE conversation_id = ?")
                            .bind(&conv)
                            .execute(&mut *tx)
                            .await?;
                        sqlx::query(
                            "UPDATE conversation_prefs SET hidden_at_seq = NULL
                             WHERE conversation_id = ? AND hidden_at_seq IS NOT NULL",
                        )
                        .bind(&conv)
                        .execute(&mut *tx)
                        .await?;
                        let mut att = source_att.clone();
                        att.id = target.attachment_id;
                        let mut job = Job::new(att, target.conversation_id, Direction::Upload);
                        job.transfer.sharer = Some(self.current_user());
                        job.transfer.created_at = Some(now);
                        job.transfer.status = TransferStatus::Queued;
                        job.direct_forward = Some(DirectForward {
                            source_id,
                            request: normalized_request.clone(),
                        });
                        store_job(&mut tx, &job).await?;
                    }
                }
            }
            tx.commit().await?;
            self.history_changed();
        }

        self.execute_direct_forward_batch(source_id, request).await
    }

    async fn execute_direct_forward_batch(
        self: &Arc<Self>,
        source_id: Uuid,
        request: &ForwardRequest,
    ) -> Result<Vec<ViewerForwardItem>> {
        let _batch_gate = self.forward_batch_gate.lock().await;
        self.ensure_open()?;

        let (skip_attachment_ids, skip_set, discarded_set) = {
            let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
            let mut skip_attachment_ids = Vec::new();
            let mut skip_set = std::collections::HashSet::new();
            let mut discarded_set = std::collections::HashSet::new();
            let mut complete_set = std::collections::HashSet::new();
            let mut any_active = false;
            for target in &request.targets {
                let row: Option<String> = sqlx::query_scalar(
                    "SELECT payload FROM transfers WHERE id = ? AND direction = 'upload'",
                )
                .bind(target.attachment_id.to_string())
                .fetch_optional(&mut *tx)
                .await?;
                let mut active = false;
                if let Some(json) = row {
                    let mut job: Job = serde_json::from_str(&json)?;
                    match job.transfer.status {
                        TransferStatus::Queued | TransferStatus::Running => {
                            active = true;
                            any_active = true;
                            if !job.publishing {
                                job.publishing = true;
                                store_job(&mut tx, &job).await?;
                            }
                        }
                        TransferStatus::Complete => {
                            complete_set.insert(target.attachment_id);
                        }
                        TransferStatus::Paused | TransferStatus::Failed | TransferStatus::Expired => {}
                    }
                } else if is_discarded_upload_in_tx(&mut tx, target.attachment_id).await? {
                    discarded_set.insert(target.attachment_id);
                }
                if !active {
                    skip_attachment_ids.push(target.attachment_id);
                    skip_set.insert(target.attachment_id);
                }
            }
            tx.commit().await?;
            if !any_active {
                return Ok(request
                    .targets
                    .iter()
                    .cloned()
                    .map(|target| {
                        let (status, error) = if complete_set.contains(&target.attachment_id) {
                            ("sent", None)
                        } else if discarded_set.contains(&target.attachment_id) {
                            ("cancelled", Some("The forwarding target was cancelled.".into()))
                        } else {
                            ("failed", None)
                        };
                        ViewerForwardItem {
                            target,
                            status: status.into(),
                            error,
                            cache_error: None,
                        }
                    })
                    .collect());
            }
            (skip_attachment_ids, skip_set, discarded_set)
        };

        let effective_request = ForwardRequest {
            batch_id: request.batch_id,
            targets: request.targets.clone(),
            skip_attachment_ids,
        };
        match self.forward_attachment(source_id, &effective_request).await {
            Ok(results) => {
                let mut out = Vec::with_capacity(results.len());
                // resume_queued compares local deadlines, even when server time differs.
                let now = unix_millis();
                let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
                for item in results {
                    let is_skipped = skip_set.contains(&item.target.attachment_id);
                    let id_str = item.target.attachment_id.to_string();
                    let chat_str = item.target.conversation_id.to_string();
                    let row: Option<String> = sqlx::query_scalar(
                        "SELECT payload FROM transfers WHERE id = ? AND direction = 'upload'",
                    )
                    .bind(&id_str)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let suppressed: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM local_suppressed_sends WHERE kind = 'upload' AND id = ?1)
                         OR EXISTS(SELECT 1 FROM local_deleted_chats WHERE conversation_id = ?2)",
                    )
                    .bind(&id_str)
                    .bind(&chat_str)
                    .fetch_one(&mut *tx)
                    .await?;

                    if let Some(json) = row {
                        let mut job: Job = serde_json::from_str(&json)?;
                        if item.publication.is_some() {
                            if suppressed {
                                sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                                    .bind(&id_str)
                                    .execute(&mut *tx)
                                    .await?;
                            } else if job.transfer.status != TransferStatus::Complete {
                                job.transfer.status = TransferStatus::Complete;
                                job.transfer.received = job.transfer.attachment.size;
                                job.transfer.error = None;
                                job.publishing = false;
                                store_job(&mut tx, &job).await?;
                            }
                        } else if !is_skipped {
                            let transient = item.status == 408
                                || item.status == 429
                                || item.status >= 500;
                            if transient {
                                job.transfer.status = TransferStatus::Queued;
                                job.transfer.error = item.error.clone();
                                job.retry_at = now + 2_000;
                                store_job(&mut tx, &job).await?;
                            } else if suppressed {
                                sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                                    .bind(&id_str)
                                    .execute(&mut *tx)
                                    .await?;
                                sqlx::query("INSERT OR IGNORE INTO send_failure_notices (kind, id) VALUES ('upload', ?)")
                                    .bind(&id_str)
                                    .execute(&mut *tx)
                                    .await?;
                            } else {
                                job.transfer.status = if item.status == 410 {
                                    TransferStatus::Expired
                                } else {
                                    TransferStatus::Failed
                                };
                                job.transfer.error = item.error.clone();
                                job.publishing = false;
                                store_job(&mut tx, &job).await?;
                            }
                        }
                    }

                    let status_str = if item.publication.is_some() {
                        "sent"
                    } else if is_skipped && discarded_set.contains(&item.target.attachment_id) {
                        "cancelled"
                    } else if item.status == 408 || item.status == 429 || item.status >= 500 {
                        "queued"
                    } else {
                        "failed"
                    };
                    out.push(ViewerForwardItem {
                        target: item.target,
                        status: status_str.into(),
                        error: item.error,
                        cache_error: item.cache_error,
                    });
                }
                tx.commit().await?;
                self.history_changed();
                Ok(out)
            }
            Err(err) => {
                let unauthorized = matches!(
                    err.downcast_ref::<OnlineError>(),
                    Some(OnlineError::Rejected {
                        status: StatusCode::UNAUTHORIZED,
                        ..
                    })
                );
                let transient = !unauthorized
                    && (matches!(err.downcast_ref::<OnlineError>(), Some(OnlineError::Network(_)))
                        || matches!(
                            err.downcast_ref::<OnlineError>(),
                            Some(OnlineError::Rejected { status, .. })
                                if status.is_server_error()
                                    || matches!(
                                        *status,
                                        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
                                    )
                        ));
                if unauthorized {
                    return Err(err);
                }

                // resume_queued compares local deadlines, even when server time differs.
                let now = unix_millis();
                let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
                let mut out = Vec::with_capacity(request.targets.len());
                let gone = matches!(
                    err.downcast_ref::<OnlineError>(),
                    Some(OnlineError::Rejected {
                        status: StatusCode::GONE,
                        ..
                    })
                );
                for target in &request.targets {
                    let is_skipped = skip_set.contains(&target.attachment_id);
                    let id_str = target.attachment_id.to_string();
                    let chat_str = target.conversation_id.to_string();
                    let row: Option<String> = sqlx::query_scalar(
                        "SELECT payload FROM transfers WHERE id = ? AND direction = 'upload'",
                    )
                    .bind(&id_str)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let mut already_complete = false;
                    if let Some(json) = row {
                        let mut job: Job = serde_json::from_str(&json)?;
                        if job.transfer.status == TransferStatus::Complete {
                            already_complete = true;
                        } else if !is_skipped {
                            if transient {
                                job.transfer.status = TransferStatus::Queued;
                                job.transfer.error = Some(err.to_string());
                                job.retry_at = now + 2_000;
                                store_job(&mut tx, &job).await?;
                            } else {
                                let suppressed: bool = sqlx::query_scalar(
                                    "SELECT EXISTS(SELECT 1 FROM local_suppressed_sends WHERE kind = 'upload' AND id = ?1)
                                     OR EXISTS(SELECT 1 FROM local_deleted_chats WHERE conversation_id = ?2)",
                                )
                                .bind(&id_str)
                                .bind(&chat_str)
                                .fetch_one(&mut *tx)
                                .await?;
                                if suppressed {
                                    sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                                        .bind(&id_str)
                                        .execute(&mut *tx)
                                        .await?;
                                    sqlx::query("INSERT OR IGNORE INTO send_failure_notices (kind, id) VALUES ('upload', ?)")
                                        .bind(&id_str)
                                        .execute(&mut *tx)
                                        .await?;
                                } else {
                                    job.transfer.status = if gone {
                                        TransferStatus::Expired
                                    } else {
                                        TransferStatus::Failed
                                    };
                                    job.transfer.error = Some(err.to_string());
                                    job.publishing = false;
                                    store_job(&mut tx, &job).await?;
                                }
                            }
                        }
                    }
                    out.push(ViewerForwardItem {
                        target: target.clone(),
                        status: if already_complete {
                            "sent"
                        } else if discarded_set.contains(&target.attachment_id) {
                            "cancelled"
                        } else if is_skipped {
                            "failed"
                        } else {
                            "queued"
                        }
                        .into(),
                        error: None,
                        cache_error: None,
                    });
                }
                tx.commit().await?;
                self.history_changed();
                if transient {
                    Ok(out)
                } else {
                    Err(err)
                }
            }
        }
    }

    async fn cache_forwarded_original(
        &self, target: &crate::ForwardTarget, stamp: &Publication, original: &Attachment, source: &Path,
    ) -> Result<()> {
        if stamp.recalled || !self.ensure_message_authorized_for_cache(target.conversation_id, stamp.seq).await? {
            return Ok(());
        }
        let message = self.attachment(target.attachment_id).await?;
        let Some(file) = message.attachment else { return Ok(()); };
        if message.recalled || message.seq != stamp.seq || message.conversation_id != target.conversation_id
            || file.sha256 != original.sha256 || file.size != original.size {
            return Ok(());
        }
        let desc = MediaDescriptor {
            conversation_id: target.conversation_id,
            message_seq: stamp.seq,
            attachment_id: Some(file.id),
            variant: MediaVariant::for_attachment(&file),
            content_key: &file.sha256,
            expected_sha256: &file.sha256,
            expected_size: file.size,
            mime: file.preview_mime().unwrap_or("application/octet-stream"),
            dimensions: None,
        };
        self.commit_media_file(&desc, source).await?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let visible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM preview_eligible WHERE seq = ? AND attachment_id = ? AND conversation_id = ?)",
        ).bind(stamp.seq).bind(file.id.to_string()).bind(target.conversation_id.to_string())
            .fetch_one(&mut *tx).await?;
        let removed = if visible {
            record_local_file(&mut tx, &file, stamp.seq, true).await?;
            Vec::new()
        } else {
            media_store::release_media_refs_in_tx(&mut tx, "message", &stamp.seq.to_string()).await?
        };
        tx.commit().await?;
        self.remove_rel_paths(removed).await;
        Ok(())
    }

    async fn forward_results(&self, route: &str, request: &ForwardRequest) -> Result<Vec<ForwardResult>> {
        let results: Vec<ForwardResult> = self.api.json(
            self.api.request(Method::POST, route).json(request),
        ).await?;
        ensure!(results.len() == request.targets.len()
            && results.iter().zip(&request.targets).all(|(item, target)| {
                &item.target == target && ((item.status == 200) == item.publication.is_some())
                    && item.publication.as_ref().is_none_or(|stamp| stamp.seq > 0)
            }), OnlineError::InvalidResponse);
        Ok(results)
    }

    pub async fn queue_upload(
        self: &Arc<Self>,
        conversation: Uuid,
        source: PathBuf,
    ) -> Result<Transfer> {
        let _prepare = self.prepare_gate.lock().await;
        self.check_upload(conversation).await?;
        let id = Uuid::new_v4();
        let target = self.spool((id, Direction::Upload));
        let attachment =
            tokio::task::spawn_blocking(move || staging::stage(&source, &target, id)).await??;
        self.start_upload(conversation, attachment).await
    }

    pub async fn queue_upload_verified(
        self: &Arc<Self>,
        conversation: Uuid,
        upload_id: Uuid,
        source: PathBuf,
        expected: staging::SourceSnapshot,
    ) -> Result<Transfer> {
        let _prepare = self.prepare_gate.lock().await;
        self.ensure_open()?;
        ensure!(!self.is_suppressed_upload(upload_id).await?, "This upload was deleted locally");
        if let Some(existing) = self.job((upload_id, Direction::Upload)).await? {
            ensure!(
                existing.transfer.conversation_id == conversation,
                "This attachment belongs to another conversation"
            );
            return Ok(existing.transfer);
        }
        self.check_upload(conversation).await?;
        let target = self.spool((upload_id, Direction::Upload));
        let attachment = tokio::task::spawn_blocking(move || {
            staging::stage_verified(&source, &expected, &target, upload_id)
        })
        .await??;
        self.start_upload(conversation, attachment).await
    }

    pub async fn queue_pasted_image(
        self: &Arc<Self>,
        conversation: Uuid,
        bytes: Vec<u8>,
    ) -> Result<Transfer> {
        self.queue_pasted_image_with_id(conversation, Uuid::new_v4(), bytes)
            .await
    }

    pub async fn queue_pasted_image_with_id(
        self: &Arc<Self>,
        conversation: Uuid,
        upload_id: Uuid,
        bytes: Vec<u8>,
    ) -> Result<Transfer> {
        ensure!(
            bytes.len() <= MAX_PASTED_IMAGE_BYTES,
            "Pasted images can be up to 16 MiB"
        );
        let _prepare = self.prepare_gate.lock().await;
        self.ensure_open()?;
        ensure!(!self.is_suppressed_upload(upload_id).await?, "This upload was deleted locally");
        if let Some(existing) = self.job((upload_id, Direction::Upload)).await? {
            ensure!(
                existing.transfer.conversation_id == conversation,
                "This attachment belongs to another conversation"
            );
            return Ok(existing.transfer);
        }
        self.check_upload(conversation).await?;
        let spool = self.spool((upload_id, Direction::Upload));
        let attachment =
            tokio::task::spawn_blocking(move || staging::stage_pasted(&bytes, &spool, upload_id))
                .await??;
        self.start_upload(conversation, attachment).await
    }

    async fn check_upload(&self, conversation: Uuid) -> Result<()> {
        self.ensure_open()?;
        ensure!(
            self.directory()
                .await?
                .conversations
                .iter()
                .any(|chat| chat.id == conversation),
            "Select an available conversation before sharing"
        );
        self.check_capacity().await
    }

    async fn start_upload(
        self: &Arc<Self>,
        conversation: Uuid,
        attachment: Attachment,
    ) -> Result<Transfer> {
        let mut job = Job::new(attachment, conversation, Direction::Upload);
        job.transfer.sharer = Some(self.current_user());
        job.transfer.created_at = Some(self.server_now());
        job.transfer.status = TransferStatus::Queued;
        if let Err(error) = self.store_job(&job).await {
            let _ = fs::remove_file(self.spool(job.key())).await;
            return Err(error);
        }
        self.history_changed();
        let mut workers = self.workers.lock().await;
        self.launch(job, &mut workers).await
    }

    pub async fn queue_download(
        self: &Arc<Self>,
        id: Uuid,
        destination: PathBuf,
    ) -> Result<Transfer> {
        self.queue_download_to(id, Some(destination), None).await
    }

    pub async fn queue_managed_download(self: &Arc<Self>, id: Uuid) -> Result<Transfer> {
        self.queue_download_to(id, None, None).await
    }

    #[cfg(windows)]
    pub async fn queue_windows_save(
        self: &Arc<Self>,
        id: Uuid,
        destination: PathBuf,
    ) -> Result<Transfer> {
        // Only pass a path returned by the native save dialog with overwrite confirmation.
        let path = destination.clone();
        let overwrite = tokio::task::spawn_blocking(move || overwrite_target(&path, 0)).await??;
        self.queue_download_to(id, Some(destination), overwrite)
            .await
    }

    async fn queue_download_to(
        self: &Arc<Self>,
        id: Uuid,
        destination: Option<PathBuf>,
        overwrite: Option<OverwriteTarget>,
    ) -> Result<Transfer> {
        let _prepare = self.prepare_gate.lock().await;
        self.ensure_open()?;
        if let Some(path) = &destination
            && overwrite.is_none()
        {
            ensure_new_destination(path)?;
        }
        let key = (id, Direction::Download);
        let mut workers = self.workers.lock().await;
        let mut existing = self.job(key).await?;
        if let Some(job) = &existing {
            if destination.is_none()
                && (workers.contains_key(&key)
                    || (job.destination.is_some()
                        && !matches!(
                            job.transfer.status,
                            TransferStatus::Complete | TransferStatus::Expired
                        )))
            {
                self.preview_attachment(id).await?;
                return Ok(job.transfer.clone());
            }
            // A user-selected export can take over the partial file without competing for its spool.
            if destination.is_some()
                && job.destination.is_none()
                && let Some(active) = workers.remove(&key)
            {
                active.stop.store(true, Ordering::Relaxed);
                drop(workers);
                active.task.await?;
                self.ensure_open()?;
                workers = self.workers.lock().await;
                existing = self.job(key).await?;
            }
        }
        let message = if destination.is_some() {
            self.attachment(id).await?
        } else {
            self.preview_attachment(id).await?
        };
        let file = message
            .attachment
            .filter(Attachment::is_valid)
            .context("Invalid attachment")?;
        ensure!(
            !workers.contains_key(&key),
            "Pause this transfer before choosing another filename"
        );
        let mut job = match existing {
            Some(job)
                if !matches!(
                    job.transfer.status,
                    TransferStatus::Complete | TransferStatus::Expired
                ) =>
            {
                job
            }
            _ => {
                self.check_capacity().await?;
                Job::new(file, message.conversation_id, Direction::Download)
            }
        };
        job.destination = destination;
        job.background = false;
        job.overwrite = overwrite;
        job.publishing = false;
        job.retry_at = 0;
        job.transfer.sharer = Some(message.sender);
        job.transfer.status = TransferStatus::Queued;
        job.transfer.error = None;
        self.store_job(&job).await?;
        self.launch(job, &mut workers).await
    }

    pub async fn pause(&self, id: Uuid, direction: Direction) -> Result<()> {
        let workers = self.workers.lock().await;
        if let Some(active) = workers.get(&(id, direction)) {
            active.stop.store(true, Ordering::Relaxed);
            active.interrupt.notify_one();
        } else if let Some(mut job) = self.job((id, direction)).await?
            && job.transfer.status == TransferStatus::Queued
        {
            job.transfer.status = TransferStatus::Paused;
            self.store_job(&job).await?;
        }
        Ok(())
    }

    pub async fn resume(self: &Arc<Self>, id: Uuid, direction: Direction) -> Result<Transfer> {
        let mut workers = self.workers.lock().await;
        self.ensure_open()?;
        let key = (id, direction);
        let mut job = self
            .job(key)
            .await?
            .context("This transfer is unavailable")?;
        if workers.contains_key(&key)
            || matches!(
                job.transfer.status,
                TransferStatus::Complete | TransferStatus::Expired | TransferStatus::Running
            )
        {
            return Ok(job.transfer);
        }
        if direction == Direction::Upload {
            // Persist Queued before barrier/capacity checks so retries behind a running upload
            // or pending text are never dropped and will resume automatically once unblocked.
            job.transfer.status = TransferStatus::Queued;
            job.transfer.error = None;
            job.retry_at = 0;
            job.stalled_attempts = 0;
            self.store_job(&job).await?;
            return self.launch(job, &mut workers).await;
        }
        ensure!(
            workers.len() < MAX_RUNNING,
            "Pause a running transfer or wait for it to finish"
        );
        job.background = false;
        self.launch(job, &mut workers).await
    }

    pub async fn discard(self: &Arc<Self>, id: Uuid, direction: Direction) -> Result<()> {
        let _prepare = self.prepare_gate.lock().await;
        self.ensure_open()?;
        let key = (id, direction);
        if direction == Direction::Upload {
            let active = {
                let mut workers = self.workers.lock().await;
                if let Some(active) = workers.remove(&key) {
                    active.stop.store(true, Ordering::Relaxed);
                    active.interrupt.notify_one();
                    Some(active)
                } else {
                    None
                }
            };
            if let Some(active) = active {
                let _ = active.task.await;
            }
        }
        let workers = self.workers.lock().await;
        self.ensure_open()?;
        ensure!(
            !workers.contains_key(&key),
            "Pause the transfer before discarding it"
        );
        let job = self
            .job(key)
            .await?
            .context("This transfer is unavailable")?;
        let published_in_inbox: bool = if direction == Direction::Upload {
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM inbox WHERE attachment_id = ?)")
                .bind(id.to_string())
                .fetch_one(&self.db)
                .await?
        } else {
            false
        };
        ensure!(
            job.transfer.status != TransferStatus::Complete && !published_in_inbox,
            "This attachment was already sent."
        );
        let is_batch_forward = job.direct_forward.is_some()
            || job
                .forward_group
                .as_ref()
                .is_some_and(|group| group.leader_id != id);
        if direction == Direction::Upload && is_batch_forward {
            if job.publishing
                && matches!(
                    job.transfer.status,
                    TransferStatus::Paused | TransferStatus::Queued
                )
            {
                bail!(
                    "Could not verify whether this attachment was already forwarded. Reconnect and try again."
                );
            }
        }
        if direction == Direction::Upload
            && job.direct_forward.is_none()
            && job.transfer.status != TransferStatus::Expired
        {
            match self
                .api
                .send(self.api.request(Method::DELETE, &format!("/v1/files/{id}")))
                .await
            {
                Ok(_)
                | Err(OnlineError::Rejected {
                    status: StatusCode::NOT_FOUND | StatusCode::GONE,
                    ..
                }) => {}
                Err(OnlineError::Rejected {
                    status: StatusCode::CONFLICT,
                    ..
                }) => bail!("This attachment was already sent."),
                Err(error) => {
                    // If all chunks were uploaded, /complete may have raced or had an unknown ACK.
                    // Require server confirmation instead of falsely reporting cancellation.
                    if job.transfer.received >= job.transfer.attachment.size {
                        bail!(
                            "Could not verify whether this attachment was already sent. Reconnect and try again."
                        );
                    }
                    if !matches!(error, OnlineError::Network(_)) {
                        return Err(error.into());
                    }
                }
            }
        }
        match fs::remove_file(self.spool(key)).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Could not remove the partial transfer"),
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = ?")
            .bind(id.to_string())
            .bind(direction.as_str())
            .execute(&mut *tx)
            .await?;
        if direction == Direction::Upload {
            sqlx::query("INSERT OR IGNORE INTO discarded_uploads (id) VALUES (?)")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        drop(workers);
        if direction == Direction::Download {
            self.release_task_media_ref("download", &id.to_string()).await?;
        }
        if direction == Direction::Upload {
            self.history_changed();
            if !self.closed.load(Ordering::Relaxed) {
                let _ = self.resume_queued().await;
            }
        }
        Ok(())
    }

    pub async fn logout(&self) -> Result<()> {
        self.close().await;
        self.api
            .send(self.api.request(Method::DELETE, "/v2/session"))
            .await?;
        Ok(())
    }

    pub async fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _sync = self.sync_gate.lock().await;
        let _outbox = self.outbox_gate.lock().await;
        let active = std::mem::take(&mut *self.workers.lock().await);
        for worker in active.values() {
            worker.stop.store(true, Ordering::Relaxed);
        }
        for (_, worker) in active {
            let _ = worker.task.await;
        }
        let orig_jobs = std::mem::take(&mut *self.original_video_jobs.lock().await);
        for (_, mut job) in orig_jobs {
            job.stop.store(true, Ordering::Relaxed);
            if let Some(task) = job.task.take() {
                let _ = task.await;
            }
        }
        let _prepare = self.prepare_gate.lock().await;
    }

    pub async fn original_video_download_status(&self, id: Uuid) -> Option<OriginalDownloadStatus> {
        let jobs = self.original_video_jobs.lock().await;
        jobs.get(&id).map(|job| job.status.lock().unwrap().clone())
    }

    pub async fn cancel_original_video_download(&self, id: Uuid) -> Result<()> {
        let mut jobs = self.original_video_jobs.lock().await;
        if let Some(job) = jobs.get_mut(&id) {
            job.stop.store(true, Ordering::Relaxed);
            let mut st = job.status.lock().unwrap();
            if matches!(st.status.as_str(), "downloading" | "verifying") {
                st.status = "cancelled".into();
                st.error = None;
            }
        }
        Ok(())
    }

    pub async fn start_original_video_download(
        self: &Arc<Self>,
        id: Uuid,
    ) -> Result<OriginalDownloadStatus> {
        self.ensure_open()?;
        let message = self.preview_attachment(id).await?;
        let file = message
            .attachment
            .clone()
            .filter(|att| att.is_valid() && att.preview_mime().is_some_and(|m| m.starts_with("video/")))
            .context("This attachment is not a supported video")?;

        if self
            .local_video_original_path(message.conversation_id, message.seq, &file, true)
            .await?
            .is_some()
        {
            let _ = self
                .release_video_preview_after_original(message.conversation_id, &file.sha256)
                .await;
            return Ok(OriginalDownloadStatus {
                attachment_id: id,
                status: "complete".into(),
                received: file.size,
                total: file.size,
                error: None,
            });
        }

        let mut jobs = self.original_video_jobs.lock().await;
        if let Some(existing) = jobs.get(&id) {
            let current = existing.status.lock().unwrap().clone();
            if matches!(current.status.as_str(), "downloading" | "verifying") {
                return Ok(current);
            }
            if let Some(old) = jobs.remove(&id)
                && let Some(task) = old.task
            {
                old.stop.store(true, Ordering::Relaxed);
                drop(jobs);
                let _ = task.await;
                jobs = self.original_video_jobs.lock().await;
            }
        }

        let initial = OriginalDownloadStatus {
            attachment_id: id,
            status: "downloading".into(),
            received: 0,
            total: file.size,
            error: None,
        };
        let status_arc = Arc::new(std::sync::Mutex::new(initial.clone()));
        let stop = Arc::new(AtomicBool::new(false));
        let client = Arc::clone(self);
        let status_clone = Arc::clone(&status_arc);
        let stop_clone = Arc::clone(&stop);
        let conv_id = message.conversation_id;
        let seq = message.seq;

        let task = tokio::spawn(async move {
            let prefix = format!("vorig-{id}-");
            let _guard = media_store::ActiveTempGuard::track(&client.active_tmp, prefix.clone());
            let tmp_dir = media_store::fs_path(&client.media_root().join("tmp"));
            let temp_path = tmp_dir.join(format!("{prefix}{}.part", Uuid::new_v4().simple()));

            let outcome: Result<()> = async {
                client
                    .api
                    .send(
                        client
                            .api
                            .request(Method::POST, &format!("/v2/files/{id}/download")),
                    )
                    .await?;
                fs::create_dir_all(&tmp_dir).await?;
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&temp_path)
                    .await
                    .map_err(save_io_error)?;
                let mut offset = 0u64;
                while offset < file.size {
                    if stop_clone.load(Ordering::Relaxed) || client.closed.load(Ordering::Relaxed) {
                        bail!("Download cancelled");
                    }
                    let expected = (file.size - offset).min(CHUNK_SIZE) as usize;
                    let chunk = client.remote_chunk(id, offset, expected).await?;
                    out.write_all(&chunk).await.map_err(save_io_error)?;
                    offset += expected as u64;
                    status_clone.lock().unwrap().received = offset;
                }
                out.sync_all().await.map_err(save_io_error)?;
                drop(out);

                if stop_clone.load(Ordering::Relaxed) || client.closed.load(Ordering::Relaxed) {
                    bail!("Download cancelled");
                }
                status_clone.lock().unwrap().status = "verifying".into();

                let desc = MediaDescriptor {
                    conversation_id: conv_id,
                    message_seq: seq,
                    attachment_id: Some(file.id),
                    variant: MediaVariant::VideoOriginal,
                    content_key: &file.sha256,
                    expected_sha256: &file.sha256,
                    expected_size: file.size,
                    mime: file.preview_mime().unwrap_or("video/mp4"),
                    dimensions: None,
                };
                client.commit_media_file(&desc, &temp_path).await?;
                {
                    let mut tx = client.db.begin_with("BEGIN IMMEDIATE").await?;
                    record_local_file(&mut tx, &file, seq, true).await?;
                    tx.commit().await?;
                }
                let _ = client.flush_content_acks().await;
                let _ = client
                    .release_video_preview_after_original(conv_id, &file.sha256)
                    .await;
                client.history_changed();
                Ok(())
            }
            .await;

            let _ = fs::remove_file(&temp_path).await;
            let mut st = status_clone.lock().unwrap();
            match outcome {
                Ok(()) => {
                    st.status = "complete".into();
                    st.received = file.size;
                    st.error = None;
                }
                Err(err) => {
                    if stop_clone.load(Ordering::Relaxed) {
                        st.status = "cancelled".into();
                        st.error = None;
                    } else {
                        st.status = "failed".into();
                        st.error = Some(err.to_string());
                    }
                }
            }
        });

        jobs.insert(
            id,
            OriginalVideoJob {
                conversation: message.conversation_id,
                status: status_arc,
                stop,
                task: Some(task),
            },
        );
        Ok(initial)
    }

    pub(super) fn ensure_open(&self) -> Result<()> {
        ensure!(
            !self.closed.load(Ordering::Relaxed),
            "The session has ended"
        );
        Ok(())
    }

    async fn check_capacity(&self) -> Result<()> {
        let pending: i64 = sqlx::query_scalar(
            "SELECT count(DISTINCT coalesce(
                json_extract(payload, '$.forward_group.batch_id'),
                json_extract(payload, '$.direct_forward.request.batch_id'),
                id
             ))
             FROM transfers WHERE json_extract(payload, '$.status') <> 'complete'
               AND json_extract(payload, '$.background') IS NOT 1",
        )
        .fetch_one(&self.db)
        .await?;
        ensure!(
            pending < MAX_PENDING,
            "Finish or discard a transfer first (8 pending maximum)"
        );
        Ok(())
    }

    async fn has_earlier_pending_in_conversation(
        &self,
        conversation: Uuid,
        upload_id: Uuid,
    ) -> Result<bool> {
        let chat = conversation.to_string();
        let pending_text: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM outbox
                WHERE conversation_id = ?
                  AND blocked = 0
                  AND submitted = 0
                  AND json_extract(work, '$.kind') = 'text'
            )",
        )
        .bind(&chat)
        .fetch_one(&self.db)
        .await?;
        if pending_text {
            return Ok(true);
        }
        let earlier_upload: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM transfers AS earlier
                JOIN transfers AS cur ON cur.id = ? AND cur.direction = 'upload'
                WHERE earlier.direction = 'upload'
                  AND earlier.rowid < cur.rowid
                  AND json_extract(earlier.payload, '$.conversation_id') = ?
                  AND json_extract(earlier.payload, '$.status') IN ('queued', 'running')
            )",
        )
        .bind(upload_id.to_string())
        .bind(&chat)
        .fetch_one(&self.db)
        .await?;
        Ok(earlier_upload)
    }

    async fn launch(
        self: &Arc<Self>,
        mut job: Job,
        workers: &mut HashMap<JobKey, Active>,
    ) -> Result<Transfer> {
        if self.closed.load(Ordering::Relaxed) || workers.len() >= MAX_RUNNING {
            return Ok(job.transfer);
        }
        let key = job.key();
        if key.1 == Direction::Upload {
            if let Some(ref group) = job.forward_group
                && group.leader_id != key.0
            {
                let leader_pending: bool = sqlx::query_scalar(
                    "SELECT EXISTS(
                        SELECT 1 FROM transfers
                        WHERE id = ? AND direction = 'upload'
                          AND json_extract(payload, '$.status') IN ('queued', 'running')
                    )",
                )
                .bind(group.leader_id.to_string())
                .fetch_one(&self.db)
                .await?;
                if leader_pending {
                    return Ok(job.transfer);
                }
            }
            let conversation = job.transfer.conversation_id;
            if workers
                .iter()
                .any(|((_, dir), active)| *dir == Direction::Upload && active.conversation == conversation)
                || self
                    .has_earlier_pending_in_conversation(conversation, key.0)
                    .await?
            {
                return Ok(job.transfer);
            }
        }
        job.transfer.status = TransferStatus::Running;
        job.transfer.error = None;
        self.store_job(&job).await?;
        let transfer = job.transfer.clone();
        let conversation = job.transfer.conversation_id;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let client = self.clone();
        let is_direct_forward = job.direct_forward.is_some();
        let interrupt=Arc::new(tokio::sync::Notify::new());
        let interrupted = interrupt.clone();
        let task = tokio::spawn(async move {
            let starting_offset = job.transfer.received;
            let result = match key.1 {
                Direction::Upload => client.upload(&mut job, &signal,&interrupted).await,
                Direction::Download => client.download(&mut job, &signal).await,
            };
            if is_direct_forward {
                {
                    let mut workers = client.workers.lock().await;
                    if let Err(error) = result
                        && signal.load(Ordering::Relaxed)
                    {
                        job.transfer.status = TransferStatus::Paused;
                        job.transfer.error = Some(error.to_string());
                        let _ = client.store_job(&job).await;
                    }
                    workers.remove(&key);
                }
                if !client.closed.load(Ordering::Relaxed) {
                    tokio::spawn(async move {
                        let _ = client.resume_queued().await;
                    });
                }
                return;
            }
            let mut definitive_failure = false;
            match result {
                Ok(status) => job.transfer.status = status,
                Err(error) => {
                    job.transfer.error = Some(error.to_string());
                    job.transfer.status = if signal.load(Ordering::Relaxed) {
                        TransferStatus::Paused
                    } else {
                        match error.downcast_ref::<OnlineError>() {
                            Some(OnlineError::Rejected {
                                status: StatusCode::GONE,
                                ..
                            }) => TransferStatus::Expired,
                            Some(OnlineError::Network(_)) => TransferStatus::Queued,
                            Some(OnlineError::Rejected { status, .. })
                                if matches!(
                                    *status,
                                    StatusCode::UNAUTHORIZED
                                        | StatusCode::TOO_MANY_REQUESTS
                                        | StatusCode::REQUEST_TIMEOUT
                                ) || (status.is_server_error()
                                    && *status != StatusCode::INSUFFICIENT_STORAGE) =>
                            {
                                TransferStatus::Queued
                            }
                            _ => TransferStatus::Failed,
                        }
                    };
                    definitive_failure = matches!(job.transfer.status, TransferStatus::Failed | TransferStatus::Expired)
                        && (matches!(error.downcast_ref::<OnlineError>(), Some(OnlineError::Rejected { .. }))
                            || error.is::<MissingStagedUpload>());
                    // An offline device keeps its work queued. A live API that repeatedly
                    // refuses this upload must not monopolize the chat's publication barrier.
                    // Keep the spool and stable ID even if /complete lost its response.
                    if key.1 == Direction::Upload && job.forward_group.is_none()
                        && job.transfer.status == TransferStatus::Queued {
                        let rejected = matches!(error.downcast_ref::<OnlineError>(),Some(OnlineError::Rejected{..}));
                        let responsive = job.retry_at > 0 && client.api.last_response.load(Ordering::Relaxed)
                            >= job.retry_at.saturating_sub(RETRY_AFTER_MS);
                        if job.transfer.received > starting_offset { job.stalled_attempts = 0; }
                        if rejected || responsive {
                            job.stalled_attempts = job.stalled_attempts.saturating_add(1);
                        }
                        if job.stalled_attempts >= MAX_STALLED_UPLOADS || matches!(error.downcast_ref::<OnlineError>(),
                            Some(OnlineError::Rejected{status:StatusCode::UNAUTHORIZED,..})) {
                            job.transfer.status = TransferStatus::Failed;
                        }
                    }
                    job.retry_at = unix_millis() + RETRY_AFTER_MS;
                }
            }
            if job.background
                && client.closed.load(Ordering::Relaxed)
                && job.transfer.status == TransferStatus::Paused
            {
                job.transfer.status = TransferStatus::Queued;
            }
            {
                let mut workers = client.workers.lock().await;
                let complete = job.transfer.status == TransferStatus::Complete;
                let deleted_download = key.1 == Direction::Download && sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM cancelled_downloads WHERE id = ?)",
                ).bind(key.0.to_string()).fetch_one(&client.db).await.unwrap_or(false);
                let mut retired = false;
                if key.1 == Direction::Upload && client.is_suppressed_upload(key.0).await.unwrap_or(false) && !complete {
                    let confirmed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE attachment_id = ?)")
                        .bind(key.0.to_string()).fetch_one(&client.db).await.unwrap_or(false);
                    if definitive_failure || confirmed {
                        let finish = async {
                            let mut tx = client.db.begin_with("BEGIN IMMEDIATE").await?;
                            let confirmed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE attachment_id = ?)")
                                .bind(key.0.to_string()).fetch_one(&mut *tx).await?;
                            if !confirmed {
                                sqlx::query("INSERT OR IGNORE INTO send_failure_notices (kind, id) VALUES ('upload', ?)")
                                    .bind(key.0.to_string()).execute(&mut *tx).await?;
                            }
                            sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                                .bind(key.0.to_string()).execute(&mut *tx).await?;
                            tx.commit().await?;
                            Ok::<_, anyhow::Error>(())
                        }.await;
                        retired = finish.is_ok();
                    }
                    if !retired {
                        // Unknown publication results and local errors need reconciliation with the stable upload ID.
                        job.transfer.status = TransferStatus::Queued;
                    }
                }
                if complete || deleted_download || retired
                    || (client.store_job(&job).await.is_ok()
                        && job.transfer.status == TransferStatus::Expired)
                {
                    let _ = fs::remove_file(client.spool(key)).await;
                }
                workers.remove(&key);
            }
            if !client.closed.load(Ordering::Relaxed) {
                tokio::spawn(async move {
                    let _ = client.resume_queued().await;
                });
            }
        });
        workers.insert(key, Active { conversation, stop, interrupt, task });
        Ok(transfer)
    }

    pub fn resume_queued(
        self: &Arc<Self>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + '_>> {
        Box::pin(async move {
            let mut workers = self.workers.lock().await;
            let available = MAX_RUNNING.saturating_sub(workers.len());
            if available > 0 {
                let rows: Vec<String> = sqlx::query_scalar(
                    "SELECT payload FROM transfers WHERE json_extract(payload, '$.status') = 'queued'
                     AND coalesce(json_extract(payload, '$.retry_at'), 0) <= ?
                     AND (? OR json_extract(payload, '$.background') IS NOT 1)
                     ORDER BY coalesce(json_extract(payload, '$.background'), 0), rowid LIMIT 16",
                )
                .bind(unix_millis())
                .bind(self.auto_downloads.load(Ordering::Relaxed))
                .fetch_all(&self.db)
                .await?;
                for row in rows {
                    if workers.len() >= MAX_RUNNING {
                        break;
                    }
                    let job: Job = serde_json::from_str(&row)?;
                    // Background work goes last and leaves a slot for the next user action.
                    if job.background && !workers.is_empty() {
                        break;
                    }
                    if !workers.contains_key(&job.key()) {
                        if job.transfer.direction == Direction::Upload && self.is_suppressed_upload(job.key().0).await? {
                            let confirmed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE attachment_id = ?)")
                                .bind(job.key().0.to_string()).fetch_one(&self.db).await?;
                            if confirmed {
                                sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                                    .bind(job.key().0.to_string()).execute(&self.db).await?;
                                let _ = fs::remove_file(self.spool(job.key())).await;
                                continue;
                            }
                        }
                        self.launch(job, &mut workers).await?;
                    }
                }
            }
            Ok(())
        })
    }

    fn spool(&self, (id, direction): JobKey) -> PathBuf {
        self.staging
            .join(format!("{}-{id}.part", direction.as_str()))
    }

    async fn job(&self, (id, direction): JobKey) -> Result<Option<Job>> {
        let json: Option<String> =
            sqlx::query_scalar("SELECT payload FROM transfers WHERE id = ? AND direction = ?")
                .bind(id.to_string())
                .bind(direction.as_str())
                .fetch_optional(&self.db)
                .await?;
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    pub async fn staged_image(&self, id: Uuid) -> Result<std::fs::File> {
        self.ensure_open()?;
        let key = (id, Direction::Upload);
        ensure!(!self.is_suppressed_upload(id).await?, "This upload was deleted locally");
        let job = self.job(key).await?.context("This upload is unavailable")?;
        let file = job.transfer.attachment;
        ensure!(file.size <= MAX_PASTED_IMAGE_BYTES as u64
            && file.preview_mime().is_some_and(|mime| mime.starts_with("image/")), "This upload is not an image");
        open_verified_input(&self.spool(key), file.size)
    }

    pub async fn staged_video(&self, id: Uuid) -> Result<(Uuid, PathBuf, std::fs::File)> {
        self.ensure_open()?;
        let key = (id, Direction::Upload);
        ensure!(!self.is_suppressed_upload(id).await?, "This upload was deleted locally");
        let job = self.job(key).await?.context("This upload is unavailable")?;
        let conversation = job.transfer.conversation_id;
        let file = job.transfer.attachment;
        ensure!(file.preview_mime().is_some_and(|mime| mime.starts_with("video/")), "This upload is not a video");
        let path = self.spool(key);
        let handle = open_verified_input(&path, file.size)?;
        Ok((conversation, path, handle))
    }

    async fn store_job(&self, job: &Job) -> Result<()> {
        let mut db = self.db.acquire().await?;
        store_job(&mut db, job).await
    }

    async fn upload(self: &Arc<Self>, job: &mut Job, stop: &AtomicBool, interrupt: &tokio::sync::Notify) -> Result<TransferStatus> {
        if let Some(ref direct) = job.direct_forward {
            if stop.load(Ordering::Relaxed) {
                return Ok(TransferStatus::Paused);
            }
            let source_id = direct.source_id;
            let request = direct.request.clone();
            let id = job.transfer.attachment.id;
            let _ = self.execute_direct_forward_batch(source_id, &request).await;
            return Ok(self
                .job((id, Direction::Upload))
                .await?
                .map(|latest| latest.transfer.status)
                .unwrap_or(TransferStatus::Complete));
        }
        let attachment = job.transfer.attachment.clone();
        let conversation = job.transfer.conversation_id;
        let id = attachment.id;
        let spool = self.spool(job.key());
        if let Some(ref group) = job.forward_group
            && group.leader_id != id
        {
            let leader_complete: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1 FROM transfers
                    WHERE id = ?1 AND direction = 'upload' AND json_extract(payload, '$.status') = 'complete'
                ) OR EXISTS(
                    SELECT 1 FROM inbox WHERE attachment_id = ?1
                )",
            )
            .bind(group.leader_id.to_string())
            .fetch_one(&self.db)
            .await?;
            if leader_complete {
                let targets = if group.batch_targets.is_empty() {
                    vec![ForwardTarget {
                        conversation_id: conversation,
                        attachment_id: id,
                    }]
                } else {
                    group.batch_targets.clone()
                };
                let skip_attachment_ids: Vec<Uuid> = targets
                    .iter()
                    .filter(|target| target.attachment_id != id)
                    .map(|target| target.attachment_id)
                    .collect();
                let req = ForwardRequest {
                    batch_id: group.batch_id,
                    targets,
                    skip_attachment_ids,
                };
                job.publishing = true;
                self.store_job(job).await?;
                let forward_res = {
                    let _batch_gate = self.forward_batch_gate.lock().await;
                    self.forward_results(&format!("/v2/files/{}/forward", group.leader_id), &req)
                        .await
                };
                match forward_res {
                    Ok(results) => {
                        if let Some(item) = results
                            .into_iter()
                            .find(|item| item.target.attachment_id == id)
                        {
                            if let Some(stamp) = item.publication {
                                job.publishing = false;
                                job.transfer.received = attachment.size;
                                return self.finish_published_upload(job, stamp, &spool).await;
                            }
                            if !matches!(item.status, 404 | 410) {
                                let transient = item.status == 408
                                    || item.status == 429
                                    || item.status >= 500;
                                if !transient {
                                    job.publishing = false;
                                }
                                let status = StatusCode::from_u16(item.status)
                                    .unwrap_or(StatusCode::BAD_REQUEST);
                                return Err(OnlineError::Rejected {
                                    status,
                                    message: item
                                        .error
                                        .unwrap_or_else(|| format!("Forward failed ({status})")),
                                }
                                .into());
                            }
                        }
                        job.publishing = false;
                        self.store_job(job).await?;
                    }
                    Err(err) => {
                        let missing_leader = matches!(
                            err.downcast_ref::<OnlineError>(),
                            Some(OnlineError::Rejected {
                                status: StatusCode::NOT_FOUND | StatusCode::GONE,
                                ..
                            })
                        );
                        if !missing_leader {
                            let transient = matches!(
                                err.downcast_ref::<OnlineError>(),
                                Some(OnlineError::Network(_))
                            ) || matches!(
                                err.downcast_ref::<OnlineError>(),
                                Some(OnlineError::Rejected { status, .. })
                                    if matches!(
                                        *status,
                                        StatusCode::UNAUTHORIZED
                                            | StatusCode::TOO_MANY_REQUESTS
                                            | StatusCode::REQUEST_TIMEOUT
                                    ) || (status.is_server_error()
                                        && *status != StatusCode::INSUFFICIENT_STORAGE)
                            );
                            if !transient {
                                job.publishing = false;
                            }
                            return Err(err);
                        }
                        job.publishing = false;
                        self.store_job(job).await?;
                    }
                }
            }
        }
        let begin = self.api.request(Method::POST,&format!("/v1/conversations/{conversation}/uploads")).json(&attachment);
        let progress: UploadProgress = tokio::select! {
            biased;
            _ = interrupt.notified() => return Ok(TransferStatus::Paused),
            reply = self.api.json(begin) => reply?,
        };
        ensure!(
            progress.received <= attachment.size
                && (progress.received == attachment.size || progress.received % CHUNK_SIZE == 0)
                && (!progress.complete || progress.received == attachment.size),
            OnlineError::InvalidResponse
        );
        job.transfer.received = progress.received;
        self.store_job(job).await?;
        if !progress.complete && progress.received < attachment.size {
            // The server has confirmed this ID is not yet published and still needs bytes.
            let mut source = fs::File::open(&spool).await.map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    anyhow::Error::new(MissingStagedUpload)
                } else {
                    anyhow::Error::new(error).context("The staged file is unavailable. Share it again.")
                }
            })?;
            source.seek(SeekFrom::Start(progress.received)).await?;
            while job.transfer.received < attachment.size {
                if stop.load(Ordering::Relaxed) {
                    return Ok(TransferStatus::Paused);
                }
                let offset = job.transfer.received;
                let len = (attachment.size - offset).min(CHUNK_SIZE);
                let mut bytes = vec![0; len as usize];
                source.read_exact(&mut bytes).await.map_err(|error| {
                    if error.kind() == std::io::ErrorKind::UnexpectedEof {
                        anyhow::Error::new(MissingStagedUpload)
                    } else {
                        anyhow::Error::new(error).context("Could not read the staged attachment")
                    }
                })?;
                // A slow link may need longer than the general HTTP timeout for 1 MiB.
                // Cancellation can interrupt this wait. Resume always checks the server offset.
                let put = self.api.request(Method::PUT,&format!("/v1/files/{id}/chunks/{offset}"))
                    .header(reqwest::header::CONTENT_TYPE,"application/octet-stream")
                    .timeout(std::time::Duration::from_secs(60)).body(bytes);
                let progress: UploadProgress = tokio::select! {
                    biased;
                    _ = interrupt.notified() => return Ok(TransferStatus::Paused),
                    reply = self.api.json(put) => reply?,
                };
                ensure!(
                    progress.received == offset + len && !progress.complete,
                    OnlineError::InvalidResponse
                );
                job.transfer.received = progress.received;
                self.store_job(job).await?;
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(TransferStatus::Paused);
            }
        }
        if self
            .has_earlier_pending_in_conversation(conversation, id)
            .await?
        {
            return Ok(TransferStatus::Queued);
        }
        if stop.load(Ordering::Relaxed) { return Ok(TransferStatus::Paused); }
        let stamp: Publication = self
            .api
            .json(
                self.api
                    .request(Method::POST, &format!("/v1/files/{id}/complete")),
            )
            .await?;
        self.finish_published_upload(job, stamp, &spool).await
    }

    async fn finish_published_upload(
        &self,
        job: &mut Job,
        stamp: Publication,
        spool: &Path,
    ) -> Result<TransferStatus> {
        let attachment = job.transfer.attachment.clone();
        let conversation = job.transfer.conversation_id;
        let id = attachment.id;
        ensure!(stamp.seq > 0, OnlineError::InvalidResponse);
        if !stamp.recalled && !self.is_locally_deleted(stamp.seq).await? && !self.is_suppressed_upload(id).await? {
            let desc = MediaDescriptor {
                conversation_id: conversation,
                message_seq: stamp.seq,
                attachment_id: Some(attachment.id),
                variant: MediaVariant::for_attachment(&attachment),
                content_key: &attachment.sha256,
                expected_sha256: &attachment.sha256,
                expected_size: attachment.size,
                mime: attachment
                    .preview_mime()
                    .unwrap_or("application/octet-stream"),
                dimensions: None,
            };
            if let Err(error) = self.commit_media_file(&desc, spool).await
                && !self.is_locally_deleted(stamp.seq).await?
                && !self.is_suppressed_upload(id).await?
            {
                return Err(error);
            }
        }
        let message = Message {
            seq: stamp.seq,
            conversation_id: conversation,
            sender: self.current_user(),
            created_at: stamp.created_at,
            text: None,
            attachment: Some(attachment),
            ai_provider: None,
            published_at: None,
            ai_sources: Vec::new(),
            recalled: stamp.recalled,
            reply_to: None,
            nonce: None,
            expires_at: stamp.expires_at,
            expired: None,
            pending: None,
            local_file: false,
        };
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        persist_message(&mut tx, message).await?;
        let visible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM inbox WHERE seq = ? AND attachment_id = ?)",
        )
        .bind(stamp.seq)
        .bind(id.to_string())
        .fetch_one(&mut *tx)
        .await?;
        let removed_paths = if visible {
            record_local_file(&mut tx, &job.transfer.attachment, stamp.seq, false).await?;
            Vec::new()
        } else {
            media_store::release_media_refs_in_tx(&mut tx, "message", &stamp.seq.to_string())
                .await?
        };
        job.transfer.status = TransferStatus::Complete;
        let deleted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?1)
             OR EXISTS(SELECT 1 FROM local_suppressed_sends WHERE kind = 'upload' AND id = ?2)
             OR EXISTS(SELECT 1 FROM local_deleted_chats WHERE conversation_id = ?3)",
        )
        .bind(stamp.seq)
        .bind(id.to_string())
        .bind(conversation.to_string())
        .fetch_one(&mut *tx)
        .await?;
        if deleted {
            sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'upload'")
                .bind(id.to_string()).execute(&mut *tx).await?;
        } else {
            store_job(&mut tx, job).await?;
        }
        tx.commit().await?;
        if !removed_paths.is_empty() {
            self.remove_rel_paths(removed_paths).await;
        }
        self.history_changed();
        Ok(TransferStatus::Complete)
    }

    pub(super) async fn flush_content_acks(&self) -> Result<()> {
        let pending: Vec<(String, i64, String, i64)> = sqlx::query_as(
            "SELECT id, message_seq, sha256, size FROM local_files WHERE ack_pending = 1 LIMIT 8",
        )
        .fetch_all(&self.db)
        .await?;
        for (id, seq, sha256, _size) in pending {
            let inbox_row: Option<(String, String)> = sqlx::query_as(
                "SELECT conversation_id, payload FROM inbox
                 WHERE seq = ?1 AND attachment_id = ?2
                   AND json_extract(payload, '$.recalled') IS NOT 1
                   AND seq NOT IN (SELECT seq FROM hidden_messages)",
            )
            .bind(seq)
            .bind(&id)
            .fetch_optional(&self.db)
            .await?;
            let verified = if let Some((conv_str, payload)) = inbox_row
                && let (Ok(conv_id), Ok(att_id), Ok(msg)) = (
                    Uuid::parse_str(&conv_str),
                    Uuid::parse_str(&id),
                    serde_json::from_str::<Message>(&payload),
                )
                && let Some(att) = msg.attachment
            {
                let variant = MediaVariant::for_attachment(&att);
                self.verified_media_path(conv_id, seq, Some(att_id), variant, &sha256, true)
                    .await
                    .ok()
                    .flatten()
                    .is_some()
            } else {
                false
            };
            if !verified {
                sqlx::query("DELETE FROM local_files WHERE id = ?")
                    .bind(&id)
                    .execute(&self.db)
                    .await?;
                self.history_changed();
                continue;
            }
            let request = self
                .api
                .request(Method::POST, &format!("/v2/files/{id}/ack"))
                .timeout(std::time::Duration::from_secs(3))
                .json(&ContentAck { sha256 });
            match self.api.send(request).await {
                Ok(_)
                | Err(OnlineError::Rejected {
                    status: StatusCode::NOT_FOUND | StatusCode::GONE,
                    ..
                }) => {
                    sqlx::query("UPDATE local_files SET ack_pending = 0 WHERE id = ?")
                        .bind(id)
                        .execute(&self.db)
                        .await?;
                }
                Err(
                    error @ OnlineError::Rejected {
                        status: StatusCode::UNAUTHORIZED,
                        ..
                    },
                ) => return Err(error.into()),
                Err(_) => break,
            }
        }
        Ok(())
    }

    async fn download(&self, job: &mut Job, stop: &Arc<AtomicBool>) -> Result<TransferStatus> {
        let attachment = job.transfer.attachment.clone();
        let id = attachment.id;
        let managed = job.destination.is_none();
        if managed {
            let message = self.preview_attachment(id).await?;
            ensure!(
                message.attachment.as_ref() == Some(&attachment)
                    && message.conversation_id == job.transfer.conversation_id,
                "This attachment is no longer available"
            );
        }
        let (seq, conv_str): (i64, String) =
            sqlx::query_as("SELECT seq, conversation_id FROM inbox WHERE attachment_id = ?1
                UNION ALL SELECT seq, conversation_id FROM local_deleted_messages WHERE attachment_id = ?1")
                .bind(id.to_string())
                .fetch_optional(&self.db)
                .await?
                .context("This attachment is no longer available")?;
        let conversation_id = Uuid::parse_str(&conv_str)?;
        let is_hidden: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM hidden_messages WHERE seq = ?1)
                OR EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?1)",
        )
        .bind(seq)
        .fetch_one(&self.db)
        .await?;
        let revoked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM recall_tombstones WHERE message_seq = ?1)
            OR EXISTS(SELECT 1 FROM cancelled_downloads WHERE id = ?2)",
        )
        .bind(seq)
        .bind(id.to_string())
        .fetch_one(&self.db)
        .await?;
        ensure!(
            !revoked && (!managed || !is_hidden) && conversation_id == job.transfer.conversation_id,
            "This attachment is no longer available"
        );
        let variant = MediaVariant::for_attachment(&attachment);
        let spool = self.spool(job.key());
        let has_local_ack: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_files WHERE id = ?)")
                .bind(id.to_string())
                .fetch_one(&self.db)
                .await?;
        if let Some(destination) = &job.destination
            && !job.publishing
            && job.overwrite.is_none()
        {
            ensure_new_destination(destination)?;
        }
        let existing_cached = if is_hidden {
            let row: Option<(i64, String)> = sqlx::query_as(
                "SELECT f.id, f.rel_path FROM media_refs r JOIN media_files f ON f.id = r.file_id
                 WHERE r.ref_kind = 'download' AND r.ref_id = ?1 AND r.conversation_id = ?2
                 AND r.attachment_id = ?1 AND r.variant = ?3 AND f.status = 'available'
                 AND f.sha256 = ?4 AND f.size = ?5 AND f.device_id = ?6
                 AND EXISTS (SELECT 1 FROM directory d, json_each(d.payload, '$.conversations') c
                    WHERE d.id = 1 AND json_extract(c.value, '$.id') = ?2
                    AND json_extract(c.value, '$.joined_after') < ?7)",
            ).bind(id.to_string()).bind(&conv_str).bind(variant.as_str())
                .bind(&attachment.sha256).bind(attachment.size as i64)
                .bind(self.device_id.to_string()).bind(seq).fetch_optional(&self.db).await?;
            if let Some((file_id, rel)) = row {
                let path = self.resolve_conversation_path(conversation_id, &rel)?;
                let check = path.clone();
                let file = attachment.clone();
                if tokio::task::spawn_blocking(move || verify_file(&check, &file)).await?.is_ok() {
                    Some((file_id, path, attachment.size))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            self.verified_media_path(
                conversation_id,
                seq,
                Some(id),
                variant,
                &attachment.sha256,
                true,
            )
            .await?
        };
        let (cached_file_id, cached, need_ack) = if let Some((file_id, path, _)) = existing_cached {
            let need_ack = if has_local_ack || is_hidden {
                false
            } else {
                // Best-effort download registration for content ACK if cached earlier via preview;
                // offline or expired server copies still export cleanly from verified local media.
                self.api
                    .send(
                        self.api
                            .request(Method::POST, &format!("/v2/files/{id}/download")),
                    )
                    .await
                    .is_ok()
            };
            (Some(file_id), path, need_ack)
        } else {
            self.api
                .send(
                    self.api
                        .request(Method::POST, &format!("/v2/files/{id}/download")),
                )
                .await?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&spool)
                .await
                .map_err(save_io_error)?;
            let length = output.metadata().await?.len();
            let offset = if length == attachment.size {
                length
            } else if length > attachment.size {
                0
            } else {
                length - length % CHUNK_SIZE
            };
            output.set_len(offset).await?;
            output.seek(SeekFrom::Start(offset)).await?;
            job.transfer.received = offset;
            self.store_job(job).await?;
            while job.transfer.received < attachment.size {
                if stop.load(Ordering::Relaxed) {
                    return Ok(TransferStatus::Paused);
                }
                let offset = job.transfer.received;
                let expected = (attachment.size - offset).min(CHUNK_SIZE) as usize;
                let bytes = self.remote_chunk(id, offset, expected).await?;
                output
                    .write_all(&bytes)
                    .await
                    .map_err(save_io_error)?;
                output.flush().await.map_err(save_io_error)?;
                job.transfer.received += expected as u64;
                self.store_job(job).await?;
            }
            output.sync_all().await.map_err(save_io_error)?;
            drop(output);
            if managed {
                ensure!(
                    self.ensure_message_authorized_for_cache(conversation_id, seq)
                        .await?,
                    "This attachment is no longer available"
                );
            }
            if is_hidden || self.is_locally_deleted(seq).await? {
                ensure!(!managed, "This attachment is no longer available");
                let check_spool = spool.clone();
                let check_att = attachment.clone();
                if let Err(error) =
                    tokio::task::spawn_blocking(move || verify_file(&check_spool, &check_att))
                        .await?
                {
                    let _ = fs::remove_file(&spool).await;
                    job.transfer.received = 0;
                    return Err(error);
                }
                (None, spool.clone(), false)
            } else {
                let desc = MediaDescriptor {
                    conversation_id,
                    message_seq: seq,
                    attachment_id: Some(attachment.id),
                    variant,
                    content_key: &attachment.sha256,
                    expected_sha256: &attachment.sha256,
                    expected_size: attachment.size,
                    mime: attachment
                        .preview_mime()
                        .unwrap_or("application/octet-stream"),
                    dimensions: None,
                };
                match self.commit_media_file(&desc, &spool).await {
                    Ok(path) => {
                        let file_id = self
                            .verified_media_path(
                                conversation_id,
                                seq,
                                Some(id),
                                variant,
                                &attachment.sha256,
                                false,
                            )
                            .await?
                            .context("The downloaded file is unavailable")?
                            .0;
                        (Some(file_id), path, !has_local_ack)
                    }
                    Err(error) => {
                        if !managed && self.is_locally_deleted(seq).await? {
                            // A single-message deletion may race the cache commit; retry the independent export.
                            return Ok(TransferStatus::Queued);
                        }
                        let _ = fs::remove_file(&spool).await;
                        job.transfer.received = 0;
                        return Err(error);
                    }
                }
            }
        };
        // Pin an active download ref so hiding the message cannot delete the backing file mid-export.
        let download_ref_id = id.to_string();
        if !managed && let Some(file_id) = cached_file_id {
            self.pin_task_media_ref(
                file_id,
                "download",
                &download_ref_id,
                conversation_id,
                Some(id),
                variant,
            )
            .await?;
        }
        let result = async {
            if stop.load(Ordering::Relaxed) {
                return Ok(TransferStatus::Paused);
            }
            let revoked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recall_tombstones WHERE message_seq = ?1)
                OR EXISTS(SELECT 1 FROM cancelled_downloads WHERE id = ?2)")
                .bind(seq).bind(id.to_string()).fetch_one(&self.db).await?;
            ensure!(!revoked, "This attachment is no longer available");
            if let Some(destination) = job.destination.clone() {
                let recovering = job.publishing;
                job.publishing = true;
                self.store_job(job).await?;
                let file = attachment.clone();
                let overwrite = job.overwrite.clone();
                let stop = stop.clone();
                let saved = tokio::task::spawn_blocking(move || {
                    publish_download(
                        &cached,
                        &destination,
                        &file,
                        overwrite.as_ref(),
                        recovering,
                        &stop,
                    )
                })
                .await?;
                if !matches!(saved, Ok(true)) {
                    job.publishing = false;
                    return saved.map(|_| TransferStatus::Paused);
                }
            }
            let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
            let visible: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM inbox WHERE seq = ? AND attachment_id = ?)",
            )
            .bind(seq)
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await?;
            let deleted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?)")
                .bind(seq).fetch_one(&mut *tx).await?;
            if !visible && !deleted {
                let removed =
                    media_store::release_media_refs_in_tx(&mut tx, "message", &seq.to_string())
                        .await?;
                tx.commit().await?;
                self.remove_rel_paths(removed).await;
                bail!("This attachment was recalled");
            }
            if deleted {
                sqlx::query("DELETE FROM transfers WHERE id = ? AND direction = 'download'")
                    .bind(id.to_string()).execute(&mut *tx).await?;
                tx.commit().await?;
                self.history_changed();
                return Ok(TransferStatus::Complete);
            }
            if !has_local_ack && !is_hidden {
                record_local_file(&mut tx, &attachment, seq, need_ack).await?;
            }
            job.publishing = false;
            job.overwrite = None;
            job.transfer.received = attachment.size;
            job.transfer.status = TransferStatus::Complete;
            store_job(&mut tx, job).await?;
            tx.commit().await?;
            self.history_changed();
            Ok(TransferStatus::Complete)
        }
        .await;
        if !managed
            && cached_file_id.is_some()
            && (matches!(&result, Ok(TransferStatus::Complete))
                || !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?)")
                    .bind(seq).fetch_one(&self.db).await?)
        {
            self.release_task_media_ref("download", &download_ref_id).await?;
        }
        result
    }

    pub async fn read_attachment_chunk(
        &self,
        id: Uuid,
        offset: u64,
        expected: usize,
    ) -> Result<Vec<u8>> {
        self.ensure_open()?;
        ensure!(
            expected <= CHUNK_SIZE as usize,
            OnlineError::InvalidResponse
        );
        let row: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT i.seq, i.conversation_id, i.payload FROM inbox i
             WHERE i.attachment_id = ?1
               AND json_extract(i.payload, '$.recalled') IS NOT 1
               AND NOT EXISTS (SELECT 1 FROM hidden_messages h WHERE h.seq = i.seq)",
        )
        .bind(id.to_string())
        .fetch_optional(&self.db)
        .await?;
        if let Some((seq, conv_str, payload)) = row
            && let (Ok(conv_id), Ok(message)) = (
                Uuid::parse_str(&conv_str),
                serde_json::from_str::<Message>(&payload),
            )
            && let Some(attachment) = message.attachment
        {
            let variant = MediaVariant::for_attachment(&attachment);
            if let Some((file_id, path, size)) = self
                .verified_media_path(conv_id, seq, Some(id), variant, &attachment.sha256, false)
                .await?
            {
                ensure!(
                    offset <= size && expected as u64 <= size - offset,
                    OnlineError::InvalidResponse
                );
                let read = async {
                    let mut file = fs::File::open(&path).await?;
                    ensure!(
                        file.metadata().await?.len() == size,
                        "The local file is incomplete"
                    );
                    file.seek(SeekFrom::Start(offset)).await?;
                    let mut bytes = vec![0; expected];
                    file.read_exact(&mut bytes).await?;
                    Ok::<_, anyhow::Error>(bytes)
                }
                .await;
                match read {
                    Ok(bytes) => return Ok(bytes),
                    Err(_) => {
                        self.mark_media_status(file_id, "corrupted").await;
                    }
                }
            }
        }
        self.remote_chunk(id, offset, expected).await
    }

    async fn remote_chunk(&self, id: Uuid, offset: u64, expected: usize) -> Result<Vec<u8>> {
        self.ensure_open()?;
        let response = self
            .api
            .send(
                self.api
                    .request(Method::GET, &format!("/v1/files/{id}/chunks/{offset}")),
            )
            .await?;
        let bytes = read_limited(response, expected).await?;
        ensure!(bytes.len() == expected, OnlineError::InvalidResponse);
        Ok(bytes)
    }
}

async fn release_detached_upload_media(db: &mut SqliteConnection, chat: &str, id: Option<Uuid>) -> Result<Vec<String>> {
    let refs: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT r.ref_id FROM media_refs r JOIN local_suppressed_sends s
            ON s.kind = 'upload' AND s.id = r.attachment_id AND s.conversation_id = r.conversation_id
            WHERE r.ref_kind = 'message' AND r.conversation_id = ?1 AND (?2 IS NULL OR s.id = ?2)",
    ).bind(chat).bind(id.map(|id| id.to_string())).fetch_all(&mut *db).await?;
    let mut paths = Vec::new();
    for reference in refs {
        paths.extend(media_store::release_media_refs_in_tx(&mut *db, "message", &reference).await?);
    }
    Ok(paths)
}

async fn is_discarded_upload_in_tx(db: &mut SqliteConnection, id: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM discarded_uploads WHERE id = ?)",
    )
    .bind(id.to_string())
    .fetch_one(db)
    .await?)
}

async fn store_job(db: &mut SqliteConnection, job: &Job) -> Result<()> {
    let (id, direction) = job.key();
    sqlx::query(
        "INSERT INTO transfers (id, direction, payload)
             SELECT ?1, ?2, ?3 WHERE (?2 <> 'download' OR NOT EXISTS (
                 SELECT 1 FROM cancelled_downloads WHERE id = ?1))
               AND (?2 <> 'upload' OR NOT EXISTS (
                 SELECT 1 FROM discarded_uploads WHERE id = ?1))
             ON CONFLICT (id, direction) DO UPDATE SET payload = excluded.payload",
    )
    .bind(id.to_string())
    .bind(direction.as_str())
    .bind(serde_json::to_string(job)?)
    .execute(db)
    .await
    .context("Could not save transfer progress")?;
    Ok(())
}

async fn record_local_file(
    db: &mut SqliteConnection,
    file: &Attachment,
    seq: i64,
    ack_pending: bool,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO local_files (id, message_seq, sha256, size, ack_pending) VALUES (?,?,?,?,?)
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(file.id.to_string())
    .bind(seq)
    .bind(&file.sha256)
    .bind(file.size as i64)
    .bind(ack_pending)
    .execute(db)
    .await?;
    Ok(())
}

fn open_verified_input(path: &std::path::Path, size: u64) -> Result<std::fs::File> {
    let metadata = std::fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && !staging::is_link(&metadata) && metadata.len() == size,
        "File length or type verification failed. Retry the download."
    );
    Ok(std::fs::File::open(path)?)
}

fn check_hash(path: &std::path::Path, size: u64, sha256: &str) -> Result<()> {
    let input = open_verified_input(path, size)?;
    ensure!(
        staging::hash_copy(input, std::io::sink())? == sha256,
        "File verification failed. Retry the download."
    );
    Ok(())
}

fn verify_file(path: &std::path::Path, attachment: &Attachment) -> Result<()> {
    check_hash(path, attachment.size, &attachment.sha256)
}

fn stage_publication(source: &Path, destination: &Path, attachment: &Attachment, prefix: &str) -> Result<tempfile::TempPath> {
    let parent = destination.parent().context("Choose a save folder")?;
    let input = open_verified_input(source, attachment.size)?;
    let mut temp = tempfile::Builder::new().prefix(prefix).tempfile_in(parent).map_err(save_io_error)?;
    ensure!(
        staging::hash_copy(input, temp.as_file_mut()).map_err(|error| {
            error.downcast::<std::io::Error>().map_or_else(|error| error, save_io_error)
        })? == attachment.sha256,
        "File verification failed. Retry the download."
    );
    temp.as_file().sync_all().map_err(save_io_error)?;
    Ok(temp.into_temp_path())
}

#[cfg(windows)]
pub fn mark_internet_download(path: &Path) -> std::io::Result<()> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(stream, b"[ZoneTransfer]\r\nZoneId=3\r\n")
}

#[cfg(windows)]
pub fn mark_export(path: &Path) -> std::io::Result<()> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::{
        Storage::FileSystem::GetVolumeInformationByHandleW,
        System::SystemServices::FILE_NAMED_STREAMS,
    };
    // Removable destinations such as FAT32 cannot store alternate streams. A failure on a
    // volume that supports them must abort before replacing the user's existing file.
    let file = std::fs::File::open(path)?;
    let mut flags = 0;
    let known = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    if known != 0 && flags & FILE_NAMED_STREAMS == 0 {
        return Ok(());
    }
    mark_internet_download(path)
}

fn publish_download(
    source: &Path,
    destination: &Path,
    attachment: &Attachment,
    overwrite: Option<&OverwriteTarget>,
    recovering: bool,
    stop: &AtomicBool,
) -> Result<bool> {
    if recovering && verify_file(destination, attachment).is_ok() {
        return Ok(true);
    }
    let temp = stage_publication(source, destination, attachment, ".tmp")?;
    #[cfg(windows)]
    mark_export(&temp).map_err(save_io_error)?;
    if stop.load(Ordering::Relaxed) {
        return Ok(false);
    }
    if let Some(expected) = overwrite {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::DELETE;

            // MoveFileEx may report a sharing conflict as access denied. Check delete access first.
            ensure!(overwrite_target(destination, DELETE)?.as_ref() == Some(expected),
                "The destination changed. Choose the save location and confirm replacement again.");
            // The temp file is already verified, closed and on the destination volume.
            temp.persist(destination).map_err(|error| save_io_error(error.error))?;
        }
        #[cfg(not(windows))]
        {
            let _ = expected;
            bail!("Choose a new save location on this device");
        }
    } else {
        temp.persist_noclobber(destination).map_err(|error| save_io_error(error.error))?;
    }
    Ok(true)
}

#[cfg(windows)]
fn overwrite_target(path: &Path, access: u32) -> Result<Option<OverwriteTarget>> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
    };

    ensure!(path.is_absolute() && path.file_name().is_some(), "Choose an absolute save path");
    let file = match std::fs::OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(save_io_error(error)),
    };
    let metadata = file.metadata().map_err(save_io_error)?;
    ensure!(metadata.is_file() && !staging::is_link(&metadata), "Choose a regular file to replace");
    ensure!(!metadata.permissions().readonly(), "The save destination is read-only. Choose another location or change its permissions.");
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(save_io_error(std::io::Error::last_os_error()));
    }
    Ok(Some(OverwriteTarget {
        volume: info.dwVolumeSerialNumber,
        index: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
        size: metadata.len(),
        last_write: u64::from(info.ftLastWriteTime.dwHighDateTime) << 32
            | u64::from(info.ftLastWriteTime.dwLowDateTime),
    }))
}

pub(super) fn save_io_error(error: std::io::Error) -> anyhow::Error {
    use std::io::ErrorKind;
    let message = if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        "The save destination is in use. Close the file and retry."
    } else {
        match error.kind() {
            ErrorKind::AlreadyExists => "The save destination already exists. Choose the location again to confirm replacement.",
            ErrorKind::PermissionDenied => "Permission denied at the save destination. Check its permissions or choose another location.",
            ErrorKind::StorageFull => "There is not enough disk space to save the file. Free up space and retry.",
            _ => "Could not save the attachment",
        }
    };
    anyhow::Error::new(error).context(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AttachmentKind, DeviceSession, FileFilter};
    use super::super::Api;

    #[cfg(windows)]
    #[test]
    fn windows_replaces_only_the_confirmed_file_with_verified_bytes() -> Result<()> {
        use sha2::{Digest, Sha256};
        use std::{fs, os::windows::fs::OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let root = tempfile::tempdir()?;
        let source = root.path().join("cache");
        let destination = root.path().join("saved.txt");
        let old = b"edited copy";
        let new = b"correct copy";
        let file = Attachment {
            id: Uuid::new_v4(),
            kind: AttachmentKind::File,
            name: "saved.txt".into(),
            size: new.len() as u64,
            sha256: format!("{:x}", Sha256::digest(new)),
        };
        fs::write(&destination, old)?;
        let target = overwrite_target(&destination, 0)?;
        let stop = AtomicBool::new(false);
        let publish = |target, recovering| {
            publish_download(&source, &destination, &file, target, recovering, &stop)
        };
        fs::write(&source, b"corrupt copy")?;
        assert!(publish(target.as_ref(), false).unwrap_err().to_string().contains("verification failed"));
        assert_eq!(fs::read(&destination)?, old);

        fs::write(&source, new)?;
        assert!(publish(None, false).is_err());
        stop.store(true, Ordering::Relaxed);
        assert!(!publish(target.as_ref(), false)?);
        stop.store(false, Ordering::Relaxed);
        let locked = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&destination)?;
        assert!(publish(target.as_ref(), false).unwrap_err().to_string().contains("in use"));
        assert_eq!(fs::read(&destination)?, old);
        drop(locked);

        fs::write(&destination, b"another edit after choosing the destination")?;
        assert!(publish(target.as_ref(), false).unwrap_err().to_string().contains("destination changed"));
        assert_eq!(fs::read(&destination)?, b"another edit after choosing the destination");
        let reconfirmed = overwrite_target(&destination, 0)?;
        assert!(publish(reconfirmed.as_ref(), true)?);
        assert!(publish(reconfirmed.as_ref(), true)?);
        verify_file(&destination, &file)?;
        let zone = |path: &Path| {
            let mut stream = path.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            fs::read(stream)
        };
        assert_eq!(zone(&destination)?, b"[ZoneTransfer]\r\nZoneId=3\r\n");
        let separate = root.path().join("new export.txt");
        assert!(publish_download(
            &source, &separate, &file, None, false, &stop
        )?);
        verify_file(&separate, &file)?;
        assert_eq!(zone(&separate)?, zone(&destination)?);
        assert_eq!(
            zone(&source).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(fs::read_dir(root.path())?.count(), 3);
        Ok(())
    }

    #[tokio::test]
    async fn shared_files_keep_the_upload_position_and_cursor_after_publication() -> Result<()> {
        let root = tempfile::tempdir()?;
        let session = || DeviceSession {
            user: User { id: Uuid::nil(), handle: "file_fixture".into() },
            device_id: Uuid::nil(),
            cursor: Uuid::nil(),
        };
        let open = || Client::open(root.path(), Api::new("http://127.0.0.1:7841").unwrap(), session(), false);
        let client = open().await?;
        let conversation = Uuid::new_v4();
        let attachment = |name: &str| Attachment {
            id: Uuid::new_v4(), kind: AttachmentKind::File, name: name.into(), size: 1, sha256: "0".repeat(64),
        };
        let message = |seq, file: Attachment, created_at| Message {
            seq, conversation_id: conversation, sender: session().user, created_at, text: None,
            attachment: Some(file), ai_provider: None, published_at: None, recalled: false, reply_to: None, nonce: None,
            ai_sources: Vec::new(),
            expires_at: None, expired: None, pending: None, local_file: false,
        };
        let pending = attachment("pending.txt");
        let mut upload = Job::new(pending.clone(), conversation, Direction::Upload);
        upload.transfer.created_at = Some(200);
        upload.transfer.status = TransferStatus::Failed;
        client.store_job(&upload).await?;
        let mut tx = client.db.begin().await?;
        persist_message(&mut tx, message(10, attachment("old.txt"), 100)).await?;
        persist_message(&mut tx, message(11, attachment("new.txt"), 300)).await?;
        tx.commit().await?;
        drop(client);

        let client = open().await?;
        let filter = || FileFilter { conversation_id: Some(conversation), include_transfer_rows: true, ..Default::default() };
        let before = client.files(filter(), None).await?.items;
        assert_eq!(before.iter().map(|message| message.created_at).collect::<Vec<_>>(), [300, 200, 100]);
        assert_eq!(before[1].sender.handle, "file_fixture");
        let pending_cursor = before[1].seq;
        assert!(pending_cursor < 0);
        assert_eq!(client.transfers().await?[0].status, TransferStatus::Failed);
        assert_eq!(client.files(FileFilter::default(), None).await?.items.len(), 2);

        upload.transfer.status = TransferStatus::Complete;
        let mut tx = client.db.begin().await?;
        persist_message(&mut tx, message(12, pending.clone(), 400)).await?;
        store_job(&mut tx, &upload).await?;
        tx.commit().await?;
        let after = client.files(filter(), None).await?.items;
        assert_eq!(after.iter().map(|message| message.seq).collect::<Vec<_>>(), [11, 12, 10]);
        assert_eq!(after[1].attachment.as_ref(), Some(&pending));
        assert_eq!(after[1].created_at, 400);
        assert_eq!(client.files(filter(), Some(pending_cursor)).await?.items[0].seq, 10);
        assert_eq!(client.files(FileFilter { oldest_first: true, ..filter() }, Some(pending_cursor)).await?.items[0].seq, 11);
        Ok(())
    }

    #[tokio::test]
    async fn verified_upload_blocks_changed_source_and_deduplicates_by_upload_id() -> Result<()> {
        let root = tempfile::tempdir()?;
        let files = tempfile::tempdir()?;
        let source = files.path().join("doc.txt");
        std::fs::write(&source, b"version-1")?;
        let snapshot = staging::capture_source_snapshot(&source)?;

        let session = DeviceSession {
            user: User { id: Uuid::nil(), handle: "draft_tester".into() },
            device_id: Uuid::nil(),
            cursor: Uuid::nil(),
        };
        let client = Client::open(root.path(), Api::new("http://127.0.0.1:7841").unwrap(), session, false).await?;
        let conversation = Uuid::new_v4();
        let directory = crate::Directory {
            contacts: Vec::new(),
            conversations: vec![crate::Conversation {
                id: conversation,
                title: None,
                members: vec![client.user.clone()],
                activity_at: 1,
                preview: None,
                preview_attachment_kind: None,
                preview_seq: None,
                latest_seq: 0,
                unread: 0,
                read_through: 0,
                joined_after: None,
                pinned: false,
                manual_unread: false,
                muted: false,
            }],
            pending_contacts: Vec::new(),
            remarks: HashMap::new(),
            names: HashMap::new(),
            avatars: HashMap::new(),
            own_handle: None,
            read_receipts: false,
        };
        sqlx::query("INSERT INTO directory (id, payload) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET payload = excluded.payload")
            .bind(serde_json::to_string(&directory)?)
            .execute(&client.db)
            .await?;

        // Modify source before enqueue -> blocked with SourceChangedError and nothing queued.
        std::fs::write(&source, b"version-2")?;
        let blocked = client
            .queue_upload_verified(conversation, Uuid::new_v4(), source.clone(), snapshot)
            .await
            .unwrap_err();
        assert!(blocked.downcast_ref::<staging::SourceChangedError>().is_some());
        assert!(client.transfers().await?.is_empty());

        // Re-capture snapshot after modification -> queues once; second call with same upload_id is idempotent.
        let fresh = staging::capture_source_snapshot(&source)?;
        let upload_id = Uuid::new_v4();
        let first = client
            .queue_upload_verified(conversation, upload_id, source.clone(), fresh.clone())
            .await?;
        let second = client
            .queue_upload_verified(conversation, upload_id, source, fresh)
            .await?;
        assert_eq!(first.attachment.id, upload_id);
        assert_eq!(second.attachment.id, upload_id);
        assert_eq!(client.transfers().await?.len(), 1);
        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn mixed_text_and_varying_size_uploads_publish_in_queue_order_across_recovery_and_failure() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use std::sync::Mutex;

        #[derive(Default)]
        struct MockState {
            seq: i64,
            published: Vec<String>,
            text_attempts: usize,
            uploads: HashMap<String, (String, u64, u64)>,
            fail_name: Option<String>,
        }

        let state = Arc::new(Mutex::new(MockState {
            fail_name: Some("bad.txt".into()),
            ..Default::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server_state = state.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { break };
                let state = server_state.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else { return };
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_len: usize = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok()).flatten()
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_len {
                        let Ok(n) = stream.read(&mut tmp).await else { return };
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = &buf[header_end..header_end + content_len];
                    let req_line = headers.lines().next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("");

                    let (status, resp_body) = if method == "POST" && path.ends_with("/messages") {
                        let mut s = state.lock().unwrap();
                        s.text_attempts += 1;
                        if s.text_attempts == 1 {
                            (503, r#"{"error":"temporary outage"}"#.to_string())
                        } else {
                            let val: serde_json::Value = serde_json::from_slice(body).unwrap();
                            s.seq += 1;
                            let seq = s.seq;
                            s.published.push(format!("text:{}", val["text"].as_str().unwrap()));
                            (200, serde_json::json!({ "seq": seq, "created_at": 1000 + seq, "recalled": false }).to_string())
                        }
                    } else if method == "POST" && path.ends_with("/uploads") {
                        let att: Attachment = serde_json::from_slice(body).unwrap();
                        let mut s = state.lock().unwrap();
                        if s.fail_name.as_deref() == Some(att.name.as_str()) {
                            (400, r#"{"error":"rejected attachment"}"#.to_string())
                        } else {
                            let entry = s.uploads.entry(att.id.to_string()).or_insert((att.name.clone(), att.size, 0));
                            (200, serde_json::json!({ "received": entry.2, "complete": false }).to_string())
                        }
                    } else if method == "PUT" && path.contains("/chunks/") {
                        let segs: Vec<&str> = path.split('/').collect();
                        let id = segs[3].to_string();
                        let offset: u64 = segs[5].parse().unwrap();
                        let slow = {
                            let s = state.lock().unwrap();
                            s.uploads.get(&id).is_some_and(|(name, _, _)| name == "large.bin") && offset == 0
                        };
                        if slow {
                            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                        }
                        let mut s = state.lock().unwrap();
                        let entry = s.uploads.get_mut(&id).unwrap();
                        entry.2 = offset + body.len() as u64;
                        (200, serde_json::json!({ "received": entry.2, "complete": false }).to_string())
                    } else if method == "POST" && path.ends_with("/complete") {
                        let segs: Vec<&str> = path.split('/').collect();
                        let id = segs[3].to_string();
                        let mut s = state.lock().unwrap();
                        let name = s.uploads.get(&id).unwrap().0.clone();
                        s.seq += 1;
                        let seq = s.seq;
                        s.published.push(format!("file:{name}"));
                        (200, serde_json::json!({ "seq": seq, "created_at": 1000 + seq, "recalled": false }).to_string())
                    } else {
                        (404, "{}".to_string())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let root = tempfile::tempdir()?;
        let files = tempfile::tempdir()?;
        let large = files.path().join("large.bin");
        let bad = files.path().join("bad.txt");
        let small = files.path().join("small.txt");
        std::fs::write(&large, vec![b'A'; 600 * 1024])?; // 2 chunks, slower
        std::fs::write(&bad, b"will-fail")?;
        std::fs::write(&small, b"tiny")?; // 1 chunk, fast

        let session = DeviceSession {
            user: User { id: Uuid::nil(), handle: "order_tester".into() },
            device_id: Uuid::nil(),
            cursor: Uuid::nil(),
        };
        let client = Client::open(root.path(), Api::new(&format!("http://{addr}")).unwrap(), session, false).await?;
        let conversation = Uuid::new_v4();
        let directory = crate::Directory {
            contacts: Vec::new(),
            conversations: vec![crate::Conversation {
                id: conversation,
                title: None,
                members: vec![client.user.clone()],
                activity_at: 1,
                preview: None,
                preview_attachment_kind: None,
                preview_seq: None,
                latest_seq: 0,
                unread: 0,
                read_through: 0,
                joined_after: None,
                pinned: false,
                manual_unread: false,
                muted: false,
            }],
            pending_contacts: Vec::new(),
            remarks: HashMap::new(),
            names: HashMap::new(),
            avatars: HashMap::new(),
            own_handle: None,
            read_receipts: false,
        };
        sqlx::query("INSERT INTO directory (id, payload) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET payload = excluded.payload")
            .bind(serde_json::to_string(&directory)?)
            .execute(&client.db)
            .await?;

        // Queue text, then large.bin, then bad.txt (400 rejected), then small.txt
        client
            .queue_message(
                conversation,
                crate::SendMessage {
                    text: "hello first".into(),
                    nonce: Uuid::new_v4(),
                    reply_to: None,
                },
            )
            .await?;
        let large_snap = staging::capture_source_snapshot(&large)?;
        let bad_snap = staging::capture_source_snapshot(&bad)?;
        let small_snap = staging::capture_source_snapshot(&small)?;
        client.queue_upload_verified(conversation, Uuid::new_v4(), large, large_snap).await?;
        client.queue_upload_verified(conversation, Uuid::new_v4(), bad, bad_snap).await?;
        client.queue_upload_verified(conversation, Uuid::new_v4(), small, small_snap).await?;

        // First flush hits 503 on text; force next_attempt=0 to simulate reconnect recovery.
        let _ = client.flush_pending_messages().await?;
        sqlx::query("UPDATE outbox SET next_attempt = 0").execute(&client.db).await?;
        let _ = client.flush_pending_messages().await?;
        client.resume_queued().await?;

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let published_len = state.lock().unwrap().published.len();
            if published_len >= 3 {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "timed out waiting for ordered publications");
            let _ = client.resume_queued().await;
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        let published = state.lock().unwrap().published.clone();
        assert_eq!(published, vec!["text:hello first", "file:large.bin", "file:small.txt"]);
        let transfers = client.transfers().await?;
        let bad_job = transfers.iter().find(|t| t.attachment.name == "bad.txt").unwrap();
        assert_eq!(bad_job.status, TransferStatus::Failed);

        client.close().await;
        server.abort();
        Ok(())
    }

    #[tokio::test]
    async fn upload_retry_persists_queued_behind_running_upload_and_pending_text() -> Result<()> {
        let root = tempfile::tempdir()?;
        let session = DeviceSession {
            user: User { id: Uuid::nil(), handle: "retry_tester".into() },
            device_id: Uuid::nil(),
            cursor: Uuid::nil(),
        };
        let client = Client::open(root.path(), Api::new("http://127.0.0.1:1").unwrap(), session, false).await?;
        let conversation = Uuid::new_v4();
        let make_att = |name: &str| Attachment {
            id: Uuid::new_v4(),
            kind: AttachmentKind::File,
            name: name.into(),
            size: 4,
            sha256: "0".repeat(64),
        };

        // Case 1: Retry paused upload A while upload B is actively running in the same conversation.
        let att_a = make_att("a.txt");
        let att_b = make_att("b.txt");
        let mut job_a = Job::new(att_a.clone(), conversation, Direction::Upload);
        job_a.transfer.status = TransferStatus::Paused;
        job_a.transfer.error = Some("old pause".into());
        job_a.retry_at = unix_millis() + 60_000;
        client.store_job(&job_a).await?;
        {
            let mut workers = client.workers.lock().await;
            workers.insert(
                (att_b.id, Direction::Upload),
                Active {
                    conversation,
                    interrupt: Arc::new(tokio::sync::Notify::new()),
                    stop: Arc::new(AtomicBool::new(false)),
                    task: tokio::spawn(async {}),
                },
            );
        }
        let resumed_a = client.resume(att_a.id, Direction::Upload).await?;
        assert_eq!(resumed_a.status, TransferStatus::Queued);
        assert_eq!(resumed_a.error, None);
        let stored_a = client.job((att_a.id, Direction::Upload)).await?.unwrap();
        assert_eq!(stored_a.transfer.status, TransferStatus::Queued);
        assert_eq!(stored_a.retry_at, 0);
        client.workers.lock().await.clear();

        // Case 2: Retry failed upload C while pending text exists in outbox for the same conversation.
        client
            .queue_message(
                conversation,
                crate::SendMessage {
                    text: "pending text".into(),
                    nonce: Uuid::new_v4(),
                    reply_to: None,
                },
            )
            .await?;
        let att_c = make_att("c.txt");
        let mut job_c = Job::new(att_c.clone(), conversation, Direction::Upload);
        job_c.transfer.status = TransferStatus::Failed;
        job_c.transfer.error = Some("network failed".into());
        client.store_job(&job_c).await?;
        let resumed_c = client.resume(att_c.id, Direction::Upload).await?;
        assert_eq!(resumed_c.status, TransferStatus::Queued);
        assert_eq!(resumed_c.error, None);
        let stored_c = client.job((att_c.id, Direction::Upload)).await?.unwrap();
        assert_eq!(stored_c.transfer.status, TransferStatus::Queued);

        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn upload_discard_handles_in_flight_published_race_and_unknown_ack() -> Result<()> {
        let root = tempfile::tempdir()?;
        let src_dir = tempfile::tempdir()?;
        let original = src_dir.path().join("keep_me.txt");
        std::fs::write(&original, b"user-original-file")?;

        let session = DeviceSession {
            user: User { id: Uuid::nil(), handle: "discard_tester".into() },
            device_id: Uuid::nil(),
            cursor: Uuid::nil(),
        };
        let client = Client::open(root.path(), Api::new("http://127.0.0.1:1").unwrap(), session, false).await?;
        let conversation = Uuid::new_v4();

        // Case 1: Discard upload with partial received < size while offline succeeds and keeps original file.
        let att_partial = Attachment {
            id: Uuid::new_v4(),
            kind: AttachmentKind::File,
            name: "keep_me.txt".into(),
            size: 100,
            sha256: "0".repeat(64),
        };
        let mut job_partial = Job::new(att_partial.clone(), conversation, Direction::Upload);
        job_partial.transfer.status = TransferStatus::Queued;
        job_partial.transfer.received = 0;
        std::fs::write(client.spool(job_partial.key()), b"staged-copy")?;
        client.store_job(&job_partial).await?;
        client.discard(att_partial.id, Direction::Upload).await?;
        assert!(client.job(job_partial.key()).await?.is_none());
        assert!(!client.spool(job_partial.key()).exists());
        assert!(original.exists(), "discard must never delete the user's original file");

        // Case 2: Discard upload when all chunks were uploaded (received == size) and server unreachable
        // fails closed so we never falsely claim cancellation on an unknown /complete ACK.
        let att_unknown = Attachment {
            id: Uuid::new_v4(),
            kind: AttachmentKind::File,
            name: "unknown_ack.txt".into(),
            size: 10,
            sha256: "0".repeat(64),
        };
        let mut job_unknown = Job::new(att_unknown.clone(), conversation, Direction::Upload);
        job_unknown.transfer.status = TransferStatus::Failed;
        job_unknown.transfer.received = 10;
        client.store_job(&job_unknown).await?;
        let err = client.discard(att_unknown.id, Direction::Upload).await.unwrap_err();
        assert!(err.to_string().contains("Could not verify whether this attachment was already sent"));
        assert!(client.job(job_unknown.key()).await?.is_some());

        // Case 3: Discard upload already recorded in inbox (published race) is rejected.
        let att_sent = Attachment {
            id: Uuid::new_v4(),
            kind: AttachmentKind::File,
            name: "sent.txt".into(),
            size: 5,
            sha256: "0".repeat(64),
        };
        let mut job_sent = Job::new(att_sent.clone(), conversation, Direction::Upload);
        job_sent.transfer.status = TransferStatus::Queued;
        client.store_job(&job_sent).await?;
        let mut tx = client.db.begin().await?;
        persist_message(
            &mut tx,
            Message {
                seq: 99,
                conversation_id: conversation,
                sender: client.user.clone(),
                created_at: 1000,
                text: None,
                attachment: Some(att_sent.clone()),
                ai_provider: None,
                published_at: None,
                ai_sources: Vec::new(),
                recalled: false,
                reply_to: None,
                nonce: None,
                expires_at: None,
                expired: None,
                pending: None,
                local_file: false,
            },
        )
        .await?;
        tx.commit().await?;
        let err = client.discard(att_sent.id, Direction::Upload).await.unwrap_err();
        assert!(err.to_string().contains("already sent"));

        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn batch_edited_media_dedups_staging_and_respects_capacity_and_tombstones() -> Result<()> {
        let root = tempfile::tempdir()?;
        let user = User {
            id: Uuid::new_v4(),
            handle: "batch_tester".into(),
        };
        let session = DeviceSession {
            user: user.clone(),
            device_id: Uuid::new_v4(),
            cursor: Uuid::new_v4(),
        };
        let client = Client::open(
            root.path(),
            super::super::Api::new("http://127.0.0.1:1")?,
            session,
            false,
        )
        .await?;

        let chats: Vec<Uuid> = (0..10).map(|_| Uuid::new_v4()).collect();
        let dir = crate::Directory {
            contacts: Vec::new(),
            conversations: chats
                .iter()
                .map(|&id| crate::Conversation {
                    id,
                    title: Some(format!("Group {id}")),
                    members: vec![user.clone()],
                    activity_at: 1000,
                    preview: None,
                    preview_attachment_kind: None,
                    preview_seq: None,
                    latest_seq: 1,
                    unread: 0,
                    read_through: 0,
                    joined_after: None,
                    pinned: false,
                    manual_unread: false,
                    muted: false,
                })
                .collect(),
            pending_contacts: Vec::new(),
            remarks: Default::default(),
            names: Default::default(),
            avatars: Default::default(),
            own_handle: None,
            read_receipts: true,
        };
        sqlx::query("INSERT INTO directory (id, payload) VALUES (1, ?)")
            .bind(serde_json::to_string(&dir)?)
            .execute(&client.db)
            .await?;

        let src = root.path().join("edited.png");
        std::fs::write(&src, b"\x89PNG\r\n\x1a\nannotated-data")?;

        let batch_id = Uuid::new_v4();
        let ten_targets: Vec<ForwardTarget> = chats
            .iter()
            .map(|&conversation_id| ForwardTarget {
                conversation_id,
                attachment_id: Uuid::new_v4(),
            })
            .collect();
        assert!(
            client
                .queue_edited_media_batch(
                    "photo_annotated.png".into(),
                    src.clone(),
                    batch_id,
                    ten_targets
                )
                .await
                .is_err(),
            "Must reject more than 9 targets"
        );

        let nine_targets: Vec<ForwardTarget> = chats[..9]
            .iter()
            .map(|&conversation_id| ForwardTarget {
                conversation_id,
                attachment_id: Uuid::new_v4(),
            })
            .collect();
        let queued = client
            .queue_edited_media_batch(
                "photo_annotated.png".into(),
                src.clone(),
                batch_id,
                nine_targets.clone(),
            )
            .await?;
        assert_eq!(queued.len(), 9);
        assert!(queued
            .iter()
            .all(|t| t.attachment.sha256 == queued[0].attachment.sha256 && t.attachment.name == "photo_annotated.png"));
        // 9-target batch counts as 1 logical pending slot so check_capacity still allows another transfer.
        assert!(client.check_capacity().await.is_ok());

        // Verifies ForwardGroup stores the FULL ordered follower targets list on every follower job
        let follower_job = client
            .job((nine_targets[1].attachment_id, Direction::Upload))
            .await?
            .unwrap();
        assert_eq!(
            follower_job
                .forward_group
                .as_ref()
                .map(|g| g.batch_targets.len()),
            Some(8)
        );

        // Suppressing target[0] via chat deletion inserts upload suppression without failing sibling followers.
        client.delete_received_history(chats[0], None, true).await?;
        assert!(client.is_suppressed_upload(nine_targets[0].attachment_id).await?);

        // Unedited direct-forward batch respects capacity, persists full request, and suppresses on chat delete.
        let direct_req = ForwardRequest {
            batch_id: Uuid::new_v4(),
            targets: vec![ForwardTarget {
                conversation_id: chats[1],
                attachment_id: Uuid::new_v4(),
            }],
            skip_attachment_ids: Vec::new(),
        };
        let mut att = queued[0].attachment.clone();
        att.id = direct_req.targets[0].attachment_id;
        let mut df_job = Job::new(att, chats[1], Direction::Upload);
        df_job.transfer.status = TransferStatus::Queued;
        df_job.direct_forward = Some(DirectForward {
            source_id: Uuid::new_v4(),
            request: direct_req.clone(),
        });
        client.store_job(&df_job).await?;
        client.delete_received_history(chats[1], None, true).await?;
        assert!(client.is_suppressed_upload(direct_req.targets[0].attachment_id).await?);

        client.close().await;
        Ok(())
    }
}
