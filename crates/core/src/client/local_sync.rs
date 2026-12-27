use super::{Client, OnlineError, SyncUpdate, media_store, unix_millis};
use crate::{
    Attachment, DeviceSession, Directory, Message, MessageRecall, SYNC_PAGE_SIZE, SyncAck,
    SyncEvent, SyncPage, SyncPosition,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Method, StatusCode};
use sqlx::{SqliteConnection, SqlitePool};
use std::sync::{Arc, atomic::Ordering};

impl Client {
    pub(super) async fn initialize_history(
        db: &SqlitePool,
        session: &DeviceSession,
        restore: bool,
    ) -> Result<(bool, Option<String>)> {
        let mut tx = db.begin().await?;
        let statements =
            "CREATE TABLE IF NOT EXISTS inbox (
                seq INTEGER PRIMARY KEY, conversation_id TEXT NOT NULL, payload TEXT NOT NULL,
                attachment_id TEXT UNIQUE
             );
             CREATE INDEX IF NOT EXISTS inbox_chat ON inbox (conversation_id, seq);
             CREATE INDEX IF NOT EXISTS inbox_chat_time ON inbox (conversation_id, json_extract(payload, '$.created_at'), seq);
             CREATE INDEX IF NOT EXISTS inbox_nonce ON inbox (json_extract(payload, '$.nonce'))
                WHERE json_extract(payload, '$.nonce') IS NOT NULL;
             CREATE INDEX IF NOT EXISTS inbox_ai_replies ON inbox (seq)
                WHERE json_type(payload, '$.ai_provider') = 'text';
             CREATE TABLE IF NOT EXISTS hidden_messages (
                seq INTEGER PRIMARY KEY REFERENCES inbox (seq), attachment_id TEXT UNIQUE
             );
             CREATE TABLE IF NOT EXISTS local_deleted_messages (
                seq INTEGER PRIMARY KEY, conversation_id TEXT NOT NULL, attachment_id TEXT UNIQUE
             );
             CREATE TABLE IF NOT EXISTS local_deleted_chats (conversation_id TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS local_suppressed_sends (
                kind TEXT NOT NULL, id TEXT NOT NULL, conversation_id TEXT NOT NULL,
                PRIMARY KEY (kind, id)
             );
             CREATE TABLE IF NOT EXISTS cancelled_downloads (id TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS discarded_uploads (id TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS send_failure_notices (
                kind TEXT NOT NULL, id TEXT NOT NULL, PRIMARY KEY (kind, id)
             );
             CREATE TABLE IF NOT EXISTS media_reclaims (rel_path TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS directory (
                id INTEGER PRIMARY KEY CHECK (id = 1), payload TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cached_profiles (
                user_id TEXT PRIMARY KEY, payload TEXT NOT NULL, expires_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cached_profile_images (
                user_id TEXT NOT NULL, version TEXT NOT NULL, data BLOB NOT NULL,
                expires_at INTEGER NOT NULL, PRIMARY KEY (user_id, version)
             );
             CREATE TABLE IF NOT EXISTS sync_checkpoint (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                device_id TEXT NOT NULL, cursor TEXT NOT NULL, pending_ack TEXT, reconcile_after INTEGER
             );
             CREATE TABLE IF NOT EXISTS recall_tombstones (
                message_seq INTEGER PRIMARY KEY, event_seq INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS local_read_positions (
                conversation_id TEXT PRIMARY KEY, read_through INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS conversation_prefs (
                conversation_id TEXT PRIMARY KEY,
                pinned_at INTEGER,
                manual_unread INTEGER NOT NULL DEFAULT 0,
                muted INTEGER NOT NULL DEFAULT 0,
                hidden_at_seq INTEGER
             );
             CREATE TABLE IF NOT EXISTS ai_local_prompts (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                prompt_text TEXT NOT NULL,
                reply_deleted INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS ai_local_prompts_chat
                ON ai_local_prompts (conversation_id, created_at, id);
             CREATE TABLE IF NOT EXISTS ai_prompt_items (
                prompt_id TEXT NOT NULL REFERENCES ai_local_prompts(id) ON DELETE CASCADE,
                position INTEGER NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL,
                size INTEGER, sha256 TEXT, thumbnail TEXT,
                PRIMARY KEY (prompt_id, position),
                CHECK ((size IS NULL AND sha256 IS NULL AND thumbnail IS NULL)
                    OR (size IS NOT NULL AND size > 0 AND sha256 IS NOT NULL))
             );
             CREATE UNIQUE INDEX IF NOT EXISTS ai_prompt_files ON ai_prompt_items (id) WHERE size IS NOT NULL;
             CREATE TABLE IF NOT EXISTS ai_local_replies (
                id TEXT PRIMARY KEY,
                prompt_id TEXT NOT NULL UNIQUE REFERENCES ai_local_prompts(id) ON DELETE CASCADE,
                text TEXT NOT NULL,
                sources TEXT NOT NULL,
                web_sources TEXT,
                created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS outbox (
                id INTEGER PRIMARY KEY AUTOINCREMENT, nonce TEXT NOT NULL UNIQUE, conversation_id TEXT,
                work TEXT NOT NULL, draft TEXT, blocked INTEGER NOT NULL DEFAULT 0,
                submitted INTEGER NOT NULL DEFAULT 0, next_attempt INTEGER NOT NULL DEFAULT 0,
                attempts INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS outbox_pending ON outbox (id) WHERE blocked = 0 AND submitted = 0;
             CREATE TABLE IF NOT EXISTS confirmed_sends (
                nonce TEXT PRIMARY KEY, request_hash TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS transfers (
                id TEXT NOT NULL, direction TEXT NOT NULL, payload TEXT NOT NULL,
                PRIMARY KEY (id, direction)
             );
             CREATE TABLE IF NOT EXISTS local_files (
                id TEXT PRIMARY KEY, message_seq INTEGER NOT NULL UNIQUE,
                sha256 TEXT NOT NULL, size INTEGER NOT NULL, ack_pending INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS media_previews (
                message_seq INTEGER NOT NULL, sha256 TEXT NOT NULL, variant INTEGER NOT NULL,
                mime TEXT NOT NULL, bytes BLOB NOT NULL, touched INTEGER NOT NULL,
                PRIMARY KEY (message_seq, sha256, variant)
             );
             CREATE TABLE IF NOT EXISTS media_files (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                variant TEXT NOT NULL,
                content_key TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                size INTEGER NOT NULL,
                mime TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'available',
                width INTEGER,
                height INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                UNIQUE (device_id, conversation_id, variant, content_key)
             );
             CREATE INDEX IF NOT EXISTS media_files_conv_status
                ON media_files (device_id, conversation_id, variant, status);
             CREATE TABLE IF NOT EXISTS media_refs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                file_id INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
                ref_kind TEXT NOT NULL,
                ref_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                attachment_id TEXT,
                variant TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                UNIQUE (ref_kind, ref_id, variant)
             );
             CREATE INDEX IF NOT EXISTS media_refs_file ON media_refs (file_id);
             CREATE INDEX IF NOT EXISTS media_refs_attachment ON media_refs (attachment_id, variant);
             CREATE INDEX IF NOT EXISTS media_refs_conversation ON media_refs (conversation_id);
             CREATE TABLE IF NOT EXISTS public_cache_files (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                version TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                size INTEGER NOT NULL,
                mime TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'available',
                created_at INTEGER NOT NULL,
                touched_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                UNIQUE (device_id, kind, version)
             );
             CREATE TABLE IF NOT EXISTS public_cache_refs (
                user_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                active_file_id INTEGER REFERENCES public_cache_files(id) ON DELETE SET NULL,
                active_version TEXT,
                desired_version TEXT,
                updated_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, kind)
             );
             CREATE INDEX IF NOT EXISTS public_cache_refs_file ON public_cache_refs (active_file_id);
             CREATE TABLE IF NOT EXISTS media_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS video_preview_partials (
                device_id TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                content_key TEXT NOT NULL,
                preview_sha256 TEXT NOT NULL,
                preview_size INTEGER NOT NULL,
                mime TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                chunks_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (device_id, conversation_id, content_key)
             );
             CREATE VIEW preview_eligible AS
                SELECT i.seq, i.conversation_id, i.attachment_id,
                       json_extract(i.payload, '$.attachment.sha256') AS sha256,
                       json_extract(i.payload, '$.expires_at') AS expires_at
                FROM inbox i JOIN directory d ON d.id = 1
                JOIN json_each(d.payload, '$.conversations') c
                  ON json_extract(c.value, '$.id') = i.conversation_id
                 AND (json_extract(c.value, '$.joined_after') IS NULL
                      OR i.seq > json_extract(c.value, '$.joined_after'))
                WHERE i.attachment_id IS NOT NULL
                  AND json_extract(i.payload, '$.recalled') IS NOT 1
                  AND NOT EXISTS (SELECT 1 FROM hidden_messages h WHERE h.seq = i.seq);
             CREATE VIEW timeline AS
                SELECT seq, conversation_id, attachment_id,
                  CASE WHEN attachment_id IS NOT NULL AND EXISTS (
                         SELECT 1 FROM media_refs r
                         JOIN media_files f ON f.id = r.file_id
                         WHERE r.ref_kind = 'message'
                           AND r.ref_id = CAST(inbox.seq AS TEXT)
                           AND r.conversation_id = inbox.conversation_id
                           AND r.variant IN ('image_original', 'video_original', 'attachment')
                           AND f.status = 'available'
                       )
                       THEN json_set(payload, '$.local_file', json('true')) ELSE payload END AS payload
                FROM inbox
                UNION ALL SELECT -id, conversation_id, NULL, draft FROM outbox WHERE draft IS NOT NULL
                  AND NOT EXISTS (SELECT 1 FROM local_suppressed_sends s WHERE s.kind = 'text' AND s.id = outbox.nonce);
             UPDATE transfers SET payload = json_set(payload, '$.status', 'queued', '$.retry_at', 0)
                WHERE json_extract(payload, '$.status') IN ('running', 'queued');";
        for statement in statements.split_terminator(';').map(str::trim) {
            // Recreating identical views on every login churns SQLite schema
            // pages and changes the reported WAL size between idle restarts.
            if let Some(view) = statement.strip_prefix("CREATE VIEW ") {
                let (name, _) = view.split_once(" AS").context("Invalid local view definition")?;
                let previous: Option<String> = sqlx::query_scalar(
                    "SELECT sql FROM sqlite_master WHERE type='view' AND name=?",
                ).bind(name).fetch_optional(&mut *tx).await?;
                if previous.as_deref() == Some(statement) { continue; }
                if previous.is_some() {
                    let drop_view = match name {
                        "preview_eligible" => "DROP VIEW preview_eligible",
                        "timeline" => "DROP VIEW timeline",
                        _ => bail!("Unknown local view"),
                    };
                    sqlx::query(drop_view).execute(&mut *tx).await?;
                }
            }
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        let has_reply_deleted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ai_local_prompts') WHERE name = 'reply_deleted')",
        ).fetch_one(&mut *tx).await?;
        if !has_reply_deleted {
            sqlx::query("ALTER TABLE ai_local_prompts ADD COLUMN reply_deleted INTEGER NOT NULL DEFAULT 0")
                .execute(&mut *tx).await?;
        }
        sqlx::Executor::execute(&mut *tx, include_str!("ai_threads.sql")).await?;
        super::ai_prompts::ensure_web_source_column(&mut tx).await?;
        let saved: Option<String> =
            sqlx::query_scalar("SELECT device_id FROM sync_checkpoint WHERE id = 1")
                .fetch_optional(&mut *tx)
                .await?;
        let device_id = session.device_id.to_string();
        let re_registered = saved
            .as_ref()
            .is_some_and(|previous| *previous != device_id);
        let previous_device_id = saved.clone();
        if saved.as_deref() != Some(&device_id) {
            ensure!(
                !restore,
                OnlineError::Rejected {
                    status: StatusCode::UNAUTHORIZED,
                    message:
                        "This local profile no longer matches the saved device. Sign in again."
                            .into(),
                }
            );
            sqlx::query(
                "INSERT INTO sync_checkpoint (id, device_id, cursor, reconcile_after) VALUES (1,?,?,?)
                 ON CONFLICT (id) DO UPDATE SET device_id = excluded.device_id, cursor = excluded.cursor,
                    reconcile_after = excluded.reconcile_after, pending_ack = NULL",
            ).bind(&device_id).bind(session.cursor.to_string()).bind(saved.map(|_| 0_i64))
                .execute(&mut *tx).await?;
        }
        super::ai_access::initialize(&mut tx, session).await?;
        #[cfg(full_client)]
        initialize_ai_search(&mut tx).await?;
        tx.commit().await?;
        Ok((re_registered, previous_device_id))
    }

    pub(super) async fn is_locally_deleted(&self, seq: i64) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?)")
            .bind(seq).fetch_one(&self.db).await?)
    }

    pub(super) async fn is_suppressed_upload(&self, id: uuid::Uuid) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_suppressed_sends WHERE kind = 'upload' AND id = ?)")
            .bind(id.to_string()).fetch_one(&self.db).await?)
    }

    pub async fn take_send_failure_notices(&self) -> Result<usize> {
        let ids: Vec<String> = sqlx::query_scalar("DELETE FROM send_failure_notices RETURNING id")
            .fetch_all(&self.db).await?;
        Ok(ids.len())
    }

    pub fn history_revision(&self) -> i64 {
        self.history_revision.load(Ordering::Relaxed)
    }

    pub(super) fn history_changed(&self) {
        self.history_revision.fetch_add(1, Ordering::Relaxed);
    }

    pub async fn sync(self: &Arc<Self>) -> Result<Directory> {
        Ok(self.sync_updates().await?.directory)
    }

    pub async fn sync_updates(self: &Arc<Self>) -> Result<SyncUpdate> {
        self.flush_pending_messages().await?;
        self.sync_inbox().await
    }

    pub async fn sync_inbox(self: &Arc<Self>) -> Result<SyncUpdate> {
        let _gate = self.sync_gate.lock().await;
        self.ensure_open()?;
        self.reconcile_history().await?;
        self.resume_queued().await?;
        self.flush_content_acks().await?;
        self.flush_sync_ack().await?;
        let mut queued_files = false;
        loop {
            self.ensure_open()?;
            let cursor: String =
                sqlx::query_scalar("SELECT cursor FROM sync_checkpoint WHERE id = 1")
                    .fetch_one(&self.db)
                    .await?;
            let started = unix_millis();
            let page: SyncPage = self
                .api
                .json(
                    self.api
                        .request(Method::GET, "/v2/sync")
                        .query(&[("cursor", cursor)]),
                )
                .await?;
            let elapsed = unix_millis().saturating_sub(started);
            self.server_clock_offset.store(
                page.server_time.saturating_sub(started + elapsed / 2),
                Ordering::Relaxed,
            );
            let more = page.has_more;
            if let Some(handle) = page.directory.own_handle.as_deref() {
                self.remember_authenticated_handle(handle)?;
            }
            queued_files |= self.commit_page(page).await?;
            self.flush_sync_ack().await?;
            if !more {
                if queued_files {
                    self.resume_queued().await?;
                }
                return self.local_update().await;
            }
        }
    }

    async fn commit_page(&self, page: SyncPage) -> Result<bool> {
        ensure!(
            page.events.len() <= SYNC_PAGE_SIZE,
            OnlineError::InvalidResponse
        );
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let mut ack = SyncAck {
            page_id: page.page_id,
            metadata_received: Vec::new(),
        };
        let mut last = 0;
        let mut changed = false;
        let mut recalled = RecallCleanup::default();
        let mut incoming = Vec::new();
        let auto = self.auto_downloads.load(Ordering::Relaxed);
        let bootstrap = if auto {
            initial_download_boundary(&mut tx, page.server_time, page.has_more).await?
        } else {
            None
        };
        for event in page.events {
            match event {
                SyncEvent::Published(mut message) => {
                    ensure!(
                        message.seq > last
                            && message.pending.is_none()
                            && message.attachment.as_ref().is_none_or(Attachment::is_valid),
                        OnlineError::InvalidResponse
                    );
                    last = message.seq;
                    if message.expired.is_none() && !message.recalled {
                        ack.metadata_received.push(message.seq);
                    }
                    // Replayed publications may already be redacted. Cancel using the old
                    // attachment ID before persist_message replaces it with NULL.
                    if message.recalled {
                        changed |=
                            clear_recalled_content(&mut tx, message.seq, &mut recalled).await?;
                    }
                    if message.sender.id == self.user.id {
                        if let Some(id) = page.own_attachment_keys.get(&message.seq).copied()
                            .or_else(|| message.attachment.as_ref().map(|file| file.id))
                        {
                            let suppressed: bool = sqlx::query_scalar(
                                "SELECT EXISTS(SELECT 1 FROM local_suppressed_sends WHERE kind IN ('upload', 'forward') AND id = ? AND conversation_id = ?)",
                            ).bind(id.to_string()).bind(message.conversation_id.to_string()).fetch_one(&mut *tx).await?;
                            if suppressed {
                                sqlx::query("INSERT OR IGNORE INTO local_deleted_messages (seq, conversation_id, attachment_id) VALUES (?,?,?)")
                                    .bind(message.seq).bind(message.conversation_id.to_string()).bind(id.to_string())
                                    .execute(&mut *tx).await?;
                                changed = true;
                                continue;
                            }
                        }
                        if let Some(nonce) = message.nonce {
                            self.merge_outbox(&mut tx, nonce, &mut message).await?;
                        }
                    }
                    if auto
                        && bootstrap.is_none_or(|start| message.created_at > start)
                        && self.should_auto_download(&message, page.server_time)
                        && !sqlx::query_scalar::<_, bool>(
                            "SELECT EXISTS(SELECT 1 FROM inbox WHERE seq = ?)",
                        )
                        .bind(message.seq)
                        .fetch_one(&mut *tx)
                        .await?
                    {
                        incoming.push(message.clone());
                    }
                    changed |= persist_message(&mut tx, message).await?;
                }
                SyncEvent::Recalled(recall) => {
                    ensure!(
                        recall.seq > last
                            && recall.seq > recall.message_seq
                            && recall.message_seq > 0,
                        OnlineError::InvalidResponse
                    );
                    last = recall.seq;
                    apply_recall(&mut tx, recall, &mut recalled).await?;
                    changed = true;
                }
            }
        }
        let directory_changed = sqlx::query(
            "INSERT INTO directory (id, payload) VALUES (1,?)
             ON CONFLICT (id) DO UPDATE SET payload = excluded.payload
             WHERE directory.payload <> excluded.payload",
        )
        .bind(serde_json::to_string(&page.directory)?)
        .execute(&mut *tx)
        .await?
        .rows_affected() > 0;
        let removed_public = if directory_changed {
            self.prune_profile_cache(&mut tx).await?
        } else {
            Vec::new()
        };
        let mut queued_files = false;
        for message in incoming {
            queued_files |= Self::queue_incoming_file(&mut tx, message).await?;
        }
        sqlx::query("UPDATE sync_checkpoint SET pending_ack = ? WHERE id = 1")
            .bind(serde_json::to_string(&ack)?)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        if changed || directory_changed {
            self.history_changed();
        }
        recalled.finish(self).await;
        self.remove_rel_paths(removed_public).await;
        Ok(queued_files)
    }

    async fn flush_sync_ack(&self) -> Result<()> {
        let pending: Option<String> =
            sqlx::query_scalar("SELECT pending_ack FROM sync_checkpoint WHERE id = 1")
                .fetch_one(&self.db)
                .await?;
        if let Some(pending) = pending {
            let ack: SyncAck = serde_json::from_str(&pending)?;
            let position: SyncPosition = self
                .api
                .json(self.api.request(Method::POST, "/v2/sync/ack").json(&ack))
                .await?;
            ensure!(position.cursor == ack.page_id, OnlineError::InvalidResponse);
            sqlx::query("UPDATE sync_checkpoint SET cursor = ?, pending_ack = NULL WHERE id = 1")
                .bind(position.cursor.to_string())
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn reconcile_history(&self) -> Result<()> {
        while let Some(after) = sqlx::query_scalar::<_, Option<i64>>(
            "SELECT reconcile_after FROM sync_checkpoint WHERE id = 1",
        )
        .fetch_one(&self.db)
        .await?
        {
            self.ensure_open()?;
            let known: Vec<i64> =
                sqlx::query_scalar("SELECT seq FROM inbox WHERE seq > ? ORDER BY seq LIMIT ?")
                    .bind(after)
                    .bind(SYNC_PAGE_SIZE as i64)
                    .fetch_all(&self.db)
                    .await?;
            let mut recalled = RecallCleanup::default();
            let recalls: Vec<MessageRecall> = if known.is_empty() {
                Vec::new()
            } else {
                self.api
                    .json(
                        self.api
                            .request(Method::POST, "/v2/history/status")
                            .json(&known),
                    )
                    .await?
            };
            let mut tx = self.db.begin().await?;
            for recall in recalls {
                ensure!(
                    known.contains(&recall.message_seq) && recall.seq > recall.message_seq,
                    OnlineError::InvalidResponse
                );
                apply_recall(&mut tx, recall, &mut recalled).await?;
            }
            sqlx::query("UPDATE sync_checkpoint SET reconcile_after = ? WHERE id = 1")
                .bind(known.last())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            self.history_changed();
            recalled.finish(self).await;
        }
        Ok(())
    }

    pub async fn local_update(&self) -> Result<SyncUpdate> {
        let recalled = sqlx::query_scalar(
            "SELECT message_seq FROM recall_tombstones
             UNION SELECT seq FROM inbox WHERE json_extract(payload, '$.recalled') = 1 ORDER BY 1",
        )
        .fetch_all(&self.db)
        .await?;
        let last_seq = sqlx::query_scalar("SELECT coalesce(max(seq), 0) FROM inbox")
            .fetch_one(&self.db)
            .await?;
        let latest_ai_seq = sqlx::query_scalar(
            "SELECT coalesce(max(seq), 0) FROM inbox WHERE json_type(payload, '$.ai_provider') = 'text'",
        ).fetch_one(&self.db).await?;
        // Read the revision before loading the directory so a concurrent write is visible on the next tick.
        let revision = self.history_revision();
        Ok(SyncUpdate {
            directory: self.directory().await?,
            #[cfg(full_client)]
            assistant_chat: self.zibblu_assistant_chat().await?,
            recalled,
            deleted: sqlx::query_scalar("SELECT seq FROM local_deleted_messages
                UNION SELECT -o.id FROM outbox o JOIN local_suppressed_sends s
                  ON s.kind = 'text' AND s.id = o.nonce ORDER BY 1").fetch_all(&self.db).await?,
            server_now: self.server_now(),
            last_seq,
            revision,
            latest_ai_seq,
        })
    }

    pub async fn membership_directory(&self) -> Result<Directory> {
        let json: Option<String> = sqlx::query_scalar("SELECT payload FROM directory WHERE id = 1")
            .fetch_optional(&self.db)
            .await?;
        Ok(json.map(|value| serde_json::from_str(&value)).transpose()?.unwrap_or_default())
    }

    #[cfg(full_client)]
    async fn zibblu_assistant_chat(&self) -> Result<crate::Conversation> {
        let id = super::ZIBBLU_ASSISTANT;
        let (activity_at, preview) = self.latest_ai_activity(id).await?
            .map_or((0, None), |(time, body)| (time, Some(body)));
        let pinned: Option<i64> = sqlx::query_scalar(
            "SELECT pinned_at FROM conversation_prefs WHERE conversation_id = ?",
        ).bind(id.to_string()).fetch_optional(&self.db).await?.flatten();
        Ok(crate::Conversation {
            id, title: None, members: Vec::new(), joined_after: None, activity_at, preview,
            preview_attachment_kind: None, preview_seq: None, latest_seq: 0, unread: 0, read_through: 0,
            pinned: pinned.is_some(), manual_unread: false, muted: false,
        })
    }

    pub async fn directory(&self) -> Result<Directory> {
        let mut directory = self.membership_directory().await?;
        let deleted_chats: Vec<String> = sqlx::query_scalar("SELECT conversation_id FROM local_deleted_chats")
            .fetch_all(&self.db).await?;
        directory.conversations.retain(|chat| !deleted_chats.contains(&chat.id.to_string()));
        let prefs = super::chat_prefs::load_prefs_map(&self.db).await?;
        let mut visible_conversations = Vec::with_capacity(directory.conversations.len());
        for mut chat in directory.conversations {
            let id = chat.id.to_string();
            let pref = prefs.get(&id).cloned().unwrap_or_default();
            let max_inbox_seq: i64 = sqlx::query_scalar(
                "SELECT coalesce(max(seq), 0) FROM inbox WHERE conversation_id = ?",
            )
            .bind(&id)
            .fetch_one(&self.db)
            .await?;
            if super::chat_prefs::is_conversation_hidden(pref.hidden_at_seq, max_inbox_seq) {
                continue;
            }
            chat.pinned = pref.pinned_at.is_some();
            chat.manual_unread = pref.manual_unread;
            chat.muted = pref.muted;
            let latest: Option<(i64, String, i64, Option<String>)> = sqlx::query_as(
                "SELECT seq,
                    CASE WHEN json_extract(payload, '$.recalled') = 1 THEN 'Message recalled'
                         WHEN json_extract(payload, '$.expired') = 'file' THEN 'File expired'
                         WHEN json_extract(payload, '$.expired') = 'text' THEN 'Message expired'
                         ELSE coalesce(substr(json_extract(payload, '$.text'), 1, 100),
                                       json_extract(payload, '$.attachment.name'), '') END,
                    json_extract(payload, '$.created_at'),
                    CASE WHEN json_extract(payload, '$.recalled') IS NOT 1
                              AND json_extract(payload, '$.expired') IS NULL
                              AND json_extract(payload, '$.text') IS NULL
                         THEN json_extract(payload, '$.attachment.kind') END
                 FROM timeline WHERE conversation_id = ? AND seq NOT IN (SELECT seq FROM hidden_messages)
                 ORDER BY json_extract(payload, '$.created_at') DESC, seq DESC LIMIT 1",
            ).bind(&id).fetch_optional(&self.db).await?;
            #[cfg(full_client)]
            let ordinary_time = latest.as_ref().map(|(_, _, time, _)| *time);
            chat.preview_attachment_kind = None;
            if let Some((seq, preview, time, kind)) = latest {
                chat.preview_seq = Some(seq);
                chat.preview = Some(preview);
                chat.preview_attachment_kind = match kind.as_deref() {
                    Some("file") => Some(crate::AttachmentKind::File),
                    Some("folder") => Some(crate::AttachmentKind::Folder),
                    _ => None,
                };
                chat.activity_at = time;
            } else {
                chat.preview_seq = None;
                chat.preview = None;
            }
            #[cfg(full_client)]
            if let Some((time, preview)) = self.latest_ai_activity(chat.id).await?
                && ordinary_time.is_none_or(|ordinary| time >= ordinary)
            {
                chat.preview = Some(preview);
                chat.preview_attachment_kind = None;
                chat.activity_at = time;
            }
            chat.read_through = sqlx::query_scalar::<_, i64>(
                "SELECT read_through FROM local_read_positions WHERE conversation_id = ?",
            )
            .bind(&id)
            .fetch_optional(&self.db)
            .await?
            .unwrap_or_default();
            (chat.latest_seq, chat.unread) = sqlx::query_as(
                "SELECT coalesce(max(seq), 0), count(*) FILTER (
                     WHERE seq > ? AND json_extract(payload, '$.recalled') IS NOT 1
                       AND json_extract(payload, '$.expired') IS NULL)
                 FROM inbox WHERE json_extract(payload, '$.sender.id') <> ?
                   AND conversation_id = ? AND seq NOT IN (SELECT seq FROM hidden_messages)",
            )
            .bind(chat.read_through)
            .bind(self.user.id.to_string())
            .bind(id)
            .fetch_one(&self.db)
            .await?;
            visible_conversations.push(chat);
        }
        directory.conversations = visible_conversations;
        super::chat_prefs::sort_conversations(&mut directory.conversations);
        Ok(directory)
    }
}

#[cfg(full_client)]
async fn initialize_ai_search(db: &mut SqliteConnection) -> Result<()> {
    let current: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'ai_search_permissions' AND type = 'trigger')",
    ).fetch_one(&mut *db).await?;
    if current { return Ok(()); }
    // Only the derived, contentless index changes. The inbox, files and
    // regular search keep their existing state, including on upgrades.
    for statement in [
        "CREATE VIRTUAL TABLE IF NOT EXISTS ai_search_fts USING fts5(message, filename, content='', contentless_delete=1, tokenize='trigram')",
        "CREATE VIEW ai_search_allowed AS
            SELECT seq,
                CASE WHEN a.messages THEN json_extract(payload, '$.text') END AS message,
                CASE WHEN a.attachments THEN json_extract(payload, '$.attachment.name') END AS filename
            FROM inbox JOIN ai_data_access a ON a.id = 1
            WHERE (a.messages OR a.attachments) AND json_extract(payload, '$.recalled') IS NOT 1
              AND NOT EXISTS (SELECT 1 FROM hidden_messages WHERE seq = inbox.seq)
              AND NOT EXISTS (SELECT 1 FROM local_deleted_messages WHERE seq = inbox.seq)",
        "INSERT INTO ai_search_fts(ai_search_fts) VALUES('delete-all')",
        "INSERT INTO ai_search_fts(rowid, message, filename) SELECT seq, message, filename FROM ai_search_allowed",
        "CREATE TRIGGER ai_search_permissions AFTER UPDATE OF messages, attachments ON ai_data_access
         WHEN new.messages <> old.messages OR new.attachments <> old.attachments
         BEGIN
            INSERT INTO ai_search_fts(ai_search_fts) VALUES('delete-all');
            INSERT INTO ai_search_fts(rowid, message, filename) SELECT seq, message, filename FROM ai_search_allowed;
         END",
        "DROP TRIGGER IF EXISTS ai_search_insert",
        "DROP TRIGGER IF EXISTS ai_search_update",
        "CREATE TRIGGER ai_search_insert AFTER INSERT ON inbox
         BEGIN
            INSERT INTO ai_search_fts(rowid, message, filename)
            SELECT seq, message, filename FROM ai_search_allowed WHERE seq = new.seq;
         END",
        "CREATE TRIGGER ai_search_update AFTER UPDATE OF payload ON inbox
         BEGIN
            DELETE FROM ai_search_fts WHERE rowid = old.seq;
            INSERT INTO ai_search_fts(rowid, message, filename)
            SELECT seq, message, filename FROM ai_search_allowed WHERE seq = new.seq;
         END",
        "CREATE TRIGGER IF NOT EXISTS ai_search_remove AFTER DELETE ON inbox BEGIN
            DELETE FROM ai_search_fts WHERE rowid = old.seq;
         END",
        "CREATE TRIGGER IF NOT EXISTS ai_search_hide AFTER INSERT ON hidden_messages BEGIN
            DELETE FROM ai_search_fts WHERE rowid = new.seq;
         END",
        "CREATE TRIGGER IF NOT EXISTS ai_search_forget AFTER INSERT ON local_deleted_messages BEGIN
            DELETE FROM ai_search_fts WHERE rowid = new.seq;
         END",
    ] {
        sqlx::query(statement).execute(&mut *db).await?;
    }
    Ok(())
}

// The first directory snapshot can precede the last history page by many syncs.
// Keep its server time through restarts, then accept offline arrivals even for an empty inbox.
async fn initial_download_boundary(
    db: &mut SqliteConnection,
    server_time: i64,
    more: bool,
) -> Result<Option<i64>> {
    let boundary: Option<i64> = sqlx::query_scalar(
        "SELECT coalesce((SELECT CAST(value AS INTEGER) FROM media_meta WHERE key = 'initial_download_boundary'),
            CASE WHEN NOT EXISTS (SELECT 1 FROM directory) THEN ? END)",
    )
    .bind(server_time)
    .fetch_one(&mut *db)
    .await?;
    if let Some(start) = boundary {
        if more {
            sqlx::query("INSERT OR IGNORE INTO media_meta (key, value) VALUES ('initial_download_boundary', ?)")
                .bind(start.to_string()).execute(db).await?;
        } else {
            sqlx::query("DELETE FROM media_meta WHERE key = 'initial_download_boundary'")
                .execute(db)
                .await?;
        }
    }
    Ok(boundary)
}

pub(super) async fn persist_message(
    db: &mut SqliteConnection,
    mut message: Message,
) -> Result<bool> {
    let deleted: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_deleted_messages WHERE seq = ?)")
            .bind(message.seq)
            .fetch_one(&mut *db)
            .await?;
    if deleted {
        return Ok(false);
    }
    let suppressed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM local_suppressed_sends WHERE conversation_id = ?1
            AND ((kind = 'text' AND id = ?2) OR (kind IN ('upload', 'forward') AND id = ?3)))",
    ).bind(message.conversation_id.to_string())
        .bind(message.nonce.map(|id| id.to_string()))
        .bind(message.attachment.as_ref().map(|file| file.id.to_string()))
        .fetch_one(&mut *db).await?;
    if suppressed {
        sqlx::query("INSERT OR IGNORE INTO local_deleted_messages (seq, conversation_id, attachment_id) VALUES (?,?,?)")
            .bind(message.seq).bind(message.conversation_id.to_string())
            .bind(message.attachment.as_ref().map(|file| file.id.to_string()))
            .execute(&mut *db).await?;
        return Ok(false);
    }
    let recalled: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recall_tombstones WHERE message_seq = ?)")
            .bind(message.seq)
            .fetch_one(&mut *db)
            .await?;
    if recalled || message.recalled {
        message.recalled = true;
        message.expired = None;
        message.text = None;
        message.attachment = None;
        message.reply_to = None;
    }
    let changed = sqlx::query(
        "INSERT INTO inbox (seq, conversation_id, payload, attachment_id) VALUES (?,?,?,?)
         ON CONFLICT (seq) DO UPDATE SET payload = excluded.payload, attachment_id = excluded.attachment_id
         WHERE inbox.payload <> excluded.payload AND (
            json_extract(excluded.payload, '$.recalled') = 1 OR (
                json_extract(inbox.payload, '$.recalled') IS NOT 1 AND
                (json_extract(excluded.payload, '$.expired') IS NULL OR json_extract(inbox.payload, '$.expired') IS NOT NULL)
            )
         )",
    ).bind(message.seq).bind(message.conversation_id.to_string())
        .bind(serde_json::to_string(&message)?)
        .bind(message.attachment.as_ref().map(|f| f.id.to_string()))
        .execute(&mut *db).await?;
    if !message.recalled
        && let Some(ref attachment) = message.attachment
    {
        media_store::bind_message_to_existing_media_in_tx(
            &mut *db,
            message.conversation_id,
            message.seq,
            attachment,
        )
        .await?;
    }
    if changed.rows_affected() != 0 {
        let conv = message.conversation_id.to_string();
        sqlx::query("DELETE FROM local_deleted_chats WHERE conversation_id = ?")
            .bind(&conv).execute(&mut *db).await?;
        if !message.recalled {
            sqlx::query(
                "UPDATE conversation_prefs SET hidden_at_seq = NULL
                 WHERE conversation_id = ?1 AND hidden_at_seq IS NOT NULL AND ?2 > hidden_at_seq",
            )
            .bind(&conv)
            .bind(message.seq)
            .execute(&mut *db)
            .await?;
        }
    }
    Ok(changed.rows_affected() != 0)
}

#[derive(Default)]
struct RecallCleanup {
    files: Vec<String>,
    media_paths: Vec<String>,
    downloads: Vec<uuid::Uuid>,
}

impl RecallCleanup {
    async fn finish(self, client: &Client) {
        if !self.downloads.is_empty() {
            let workers = client.workers.lock().await;
            client
                .finish_cancelled_downloads(&workers, self.downloads)
                .await;
        }
        client.remove_rel_paths(self.media_paths).await;
        for id in self.files {
            if let Ok(id) = uuid::Uuid::parse_str(&id) {
                let _ = tokio::fs::remove_file(client.managed_files.join(id.to_string())).await;
            }
        }
    }
}

async fn apply_recall(
    db: &mut SqliteConnection,
    recall: MessageRecall,
    cleanup: &mut RecallCleanup,
) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO recall_tombstones (message_seq, event_seq) VALUES (?,?)")
        .bind(recall.message_seq)
        .bind(recall.seq)
        .execute(&mut *db)
        .await?;
    clear_recalled_content(db, recall.message_seq, cleanup).await?;
    Ok(())
}

async fn clear_recalled_content(
    db: &mut SqliteConnection,
    message_seq: i64,
    cleanup: &mut RecallCleanup,
) -> Result<bool> {
    let RecallCleanup {
        files,
        media_paths,
        downloads,
    } = cleanup;
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT attachment_id, conversation_id FROM inbox WHERE seq = ?1 AND attachment_id IS NOT NULL
         UNION SELECT attachment_id, conversation_id FROM local_deleted_messages WHERE seq = ?1 AND attachment_id IS NOT NULL",
    ).bind(message_seq).fetch_optional(&mut *db).await?;
    let (attachment_id, conv_id) = row.unwrap_or((None, None));
    if let Some(id) = attachment_id {
        Client::cancel_message_download(db, &id, true, downloads).await?;
        media_paths.extend(media_store::release_media_refs_in_tx(&mut *db, "download", &id).await?);
    }
    media_paths.extend(
        media_store::release_media_refs_in_tx(&mut *db, "message", &message_seq.to_string())
            .await?,
    );
    sqlx::query("DELETE FROM media_previews WHERE message_seq = ?")
        .bind(message_seq)
        .execute(&mut *db)
        .await?;
    let file: Option<String> =
        sqlx::query_scalar("DELETE FROM local_files WHERE message_seq = ? RETURNING id")
            .bind(message_seq)
            .fetch_optional(&mut *db)
            .await?;
    if let Some(id) = file {
        sqlx::query(
            "DELETE FROM transfers WHERE id = ? AND json_extract(payload, '$.status') = 'complete'",
        )
        .bind(&id)
        .execute(&mut *db)
        .await?;
        files.push(id);
    }
    let update = sqlx::query(
        "UPDATE inbox SET attachment_id = NULL,
            payload = json_remove(json_set(payload, '$.text', NULL, '$.attachment', NULL, '$.recalled', json('true')),
                                 '$.reply_to', '$.expired')
         WHERE seq = ? AND json_extract(payload, '$.recalled') IS NOT 1",
    ).bind(message_seq).execute(&mut *db).await?;
    if let Some(conv) = conv_id {
        media_store::cleanup_unreferenced_video_partials_in_tx(&mut *db, &conv, media_paths).await?;
    }
    Ok(update.rows_affected() > 0)
}

#[cfg(test)]
mod managed_download_tests {
    use super::*;
    use crate::{AttachmentKind, CHUNK_SIZE, Direction, TransferStatus, User, client::Api};
    use sha2::{Digest, Sha256};
    use std::{path::Path, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        time::timeout,
    };
    use uuid::Uuid;

    async fn open(root: &Path, url: &str) -> Result<Arc<Client>> {
        Client::open(
            root,
            Api::new(url)?,
            DeviceSession {
                user: User {
                    id: Uuid::nil(),
                    handle: "local".into(),
                },
                device_id: Uuid::nil(),
                cursor: Uuid::nil(),
            },
            false,
        )
        .await
    }

    fn incoming(chat: Uuid, seq: i64, name: &str, bytes: &[u8]) -> Message {
        Message {
            seq,
            conversation_id: chat,
            created_at: seq,
            text: None,
            sender: User {
                id: Uuid::new_v4(),
                handle: "peer".into(),
            },
            attachment: Some(Attachment {
                id: Uuid::new_v4(),
                name: name.into(),
                kind: AttachmentKind::File,
                size: bytes.len() as u64,
                sha256: format!("{:x}", Sha256::digest(bytes)),
            }),
            ai_provider: None,
            ai_sources: Vec::new(),
            published_at: None,
            recalled: false,
            reply_to: None,
            nonce: None,
            expires_at: None,
            expired: None,
            pending: None,
            local_file: false,
        }
    }

    fn page(chat: Uuid, time: i64, messages: Vec<Message>) -> SyncPage {
        SyncPage {
            directory: serde_json::from_value(serde_json::json!({
                "contacts": [], "conversations": [{ "id": chat, "members": [], "activity_at": 1, "joined_after": 0 }]
            })).unwrap(),
            events: messages.into_iter().map(SyncEvent::Published).collect(),
            own_attachment_keys: Default::default(), page_id: Uuid::new_v4(), server_time: time, has_more: false,
        }
    }

    #[tokio::test]
    async fn first_sync_skips_history_across_restart_but_keeps_new_and_offline_arrivals()
    -> Result<()> {
        let root = tempfile::tempdir()?;
        let url = "http://127.0.0.1:7841";
        let chat = Uuid::new_v4();
        let client = open(root.path(), url).await?;
        client.enable_auto_downloads();
        let mut first = page(chat, 10, vec![incoming(chat, 1, "old.txt", b"a")]);
        first.has_more = true;
        assert!(!client.commit_page(first).await?);
        drop(client);
        let client = open(root.path(), url).await?;
        client.enable_auto_downloads();
        assert!(
            client
                .commit_page(page(
                    chat,
                    20,
                    vec![
                        incoming(chat, 2, "history.zip", b"b"),
                        incoming(chat, 11, "new.pdf", b"c"),
                    ]
                ))
                .await?
        );
        assert_eq!(client.transfers().await?.len(), 1);
        assert_eq!(client.transfers().await?[0].attachment.name, "new.pdf");
        drop(client);
        let client = open(root.path(), url).await?;
        client.enable_auto_downloads();
        let offline = incoming(chat, 22, "offline.pdf", b"d");
        let id = offline.attachment.as_ref().unwrap().id;
        assert!(
            client
                .commit_page(page(chat, 90, vec![offline.clone()]))
                .await?
        );
        client.discard(id, Direction::Download).await?;
        let mut replay = offline;
        replay.expires_at = Some(120);
        assert!(!client.commit_page(page(chat, 91, vec![replay])).await?);
        assert_eq!(client.transfers().await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn empty_first_sync_and_eligibility_preserve_visibility_and_pending_work() -> Result<()> {
        let root = tempfile::tempdir()?;
        let client = open(root.path(), "http://127.0.0.1:7841").await?;
        let chat = Uuid::new_v4();
        client.enable_auto_downloads();
        assert!(!client.commit_page(page(chat, 5, vec![])).await?);
        let mut own = incoming(chat, 6, "own.txt", b"a");
        own.sender = client.user.clone();
        let mut expired = incoming(chat, 7, "expired.txt", b"a");
        expired.expires_at = Some(9);
        let mut batch = page(
            chat,
            30,
            vec![
                own,
                expired,
                incoming(chat, 8, "p.PNG", b"a"),
                incoming(chat, 9, "large.MKV", b"a"),
                incoming(Uuid::new_v4(), 10, "inaccessible.pdf", b"a"),
                incoming(chat, 11, "same-page-recall.txt", b"a"),
                incoming(chat, 12, "ok.pdf", b"b"),
                incoming(chat, 13, "pending.pdf", b"c"),
            ],
        );
        batch.events.push(SyncEvent::Recalled(MessageRecall {
            seq: 14,
            message_seq: 11,
        }));
        assert!(client.commit_page(batch).await?);
        assert_eq!(client.transfers().await?.len(), 2);
        let id = client.transfers().await?[0].attachment.id;
        let spool = client.staging.join(format!("download-{id}.part"));
        tokio::fs::write(&spool, b"partial").await?;
        client.hide_message(chat, 13).await?;
        assert!(!spool.exists());
        assert!(client.queue_managed_download(id).await.is_err());
        let mut recall = page(chat, 31, vec![]);
        recall.events.push(SyncEvent::Recalled(MessageRecall {
            seq: 15,
            message_seq: 12,
        }));
        client.commit_page(recall).await?;
        assert!(client.transfers().await?.is_empty());
        Ok(())
    }

    async fn respond(listener: &TcpListener, method_path: &str, content: &[u8]) -> Result<()> {
        let (socket, _) = timeout(Duration::from_secs(5), listener.accept()).await??;
        let mut stream = BufReader::new(socket);
        let mut line = String::new();
        stream.read_line(&mut line).await?;
        assert_eq!(line.trim_end(), format!("{method_path} HTTP/1.1"));
        let mut size = 0;
        loop {
            line.clear();
            if stream.read_line(&mut line).await? == 0 || line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = value.trim().parse()?;
            }
        }
        stream.read_exact(&mut vec![0; size]).await?;
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    content.len()
                )
                .as_bytes(),
            )
            .await?;
        stream.write_all(content).await?;
        Ok(())
    }

    async fn completed(client: &Client, id: Uuid) -> Result<()> {
        timeout(Duration::from_secs(5), async {
            while client
                .workers
                .lock()
                .await
                .contains_key(&(id, Direction::Download))
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        let transfer = client
            .transfers()
            .await?
            .into_iter()
            .find(|t| t.attachment.id == id)
            .unwrap();
        assert_eq!(
            transfer.status,
            TransferStatus::Complete,
            "{:?}",
            transfer.error
        );
        assert_eq!(transfer.received, transfer.attachment.size);
        Ok(())
    }

    #[tokio::test]
    async fn managed_download_resumes_verifies_repairs_and_exports_from_local_storage() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = open(root.path(), &format!("http://{}", listener.local_addr()?)).await?;
        let chat = Uuid::new_v4();
        client.commit_page(page(chat, 1, vec![])).await?;
        let bytes = vec![b'x'; CHUNK_SIZE as usize + 30];
        let message = incoming(chat, 2, "notes.txt", &bytes);
        let id = message.attachment.as_ref().unwrap().id;
        assert!(!client.commit_page(page(chat, 3, vec![message])).await?);
        assert!(client.transfers().await?.is_empty(), "no desktop opt-in");
        let spool = client.staging.join(format!("download-{id}.part"));
        tokio::fs::write(&spool, &bytes[..CHUNK_SIZE as usize + 3]).await?;
        for repair in [false, true] {
            client.queue_managed_download(id).await?;
            respond(&listener, &format!("POST /v2/files/{id}/download"), b"").await?;
            if repair {
                respond(
                    &listener,
                    &format!("GET /v1/files/{id}/chunks/0"),
                    &bytes[..CHUNK_SIZE as usize],
                )
                .await?;
            }
            respond(
                &listener,
                &format!("GET /v1/files/{id}/chunks/{CHUNK_SIZE}"),
                &bytes[CHUNK_SIZE as usize..],
            )
            .await?;
            completed(&client, id).await?;
            assert!(!spool.exists());
            assert!(client.transfers_for_ui().await?.is_empty());
            assert!(client.attachment(id).await?.local_file);
            assert!(client.saved_destination(id).await?.is_none());
            let path = client.verified_attachment_path(id).await?.unwrap();
            assert!(
                path.canonicalize()?
                    .starts_with(client.media_root().canonicalize()?)
            );
            assert_eq!(tokio::fs::read(&path).await?, bytes);
            if !repair {
                tokio::fs::write(&path, vec![b'y'; bytes.len()]).await?;
                assert!(client.verified_attachment_path(id).await?.is_none());
            }
        }
        client.enable_auto_downloads();
        let copy = incoming(chat, 4, "identical.txt", &bytes);
        assert!(
            !client.commit_page(page(chat, 5, vec![copy])).await?,
            "already cached"
        );
        let export = root.path().join("export.txt");
        client.queue_download(id, export.clone()).await?;
        completed(&client, id).await?;
        assert_eq!(client.transfers_for_ui().await?[0].attachment.id, id);
        assert_eq!(client.saved_destination(id).await?, Some(export.clone()));
        client.hide_message(chat, 2).await?;
        assert!(client.verified_attachment_path(id).await.is_err());
        assert_eq!(tokio::fs::read(export).await?, bytes);
        Ok(())
    }

    #[tokio::test]
    async fn automatic_jobs_leave_room_for_manual_downloads() -> Result<()> {
        let root = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = open(root.path(), &format!("http://{}", listener.local_addr()?)).await?;
        let chat = Uuid::new_v4();
        client.enable_auto_downloads();
        client.commit_page(page(chat, 1, vec![])).await?;
        let mut messages: Vec<_> = (2..12)
            .map(|seq| incoming(chat, seq, "incoming.txt", b"a"))
            .collect();
        let automatic = messages[0].attachment.as_ref().unwrap().id;
        let mut manual = incoming(chat, 12, "own.txt", b"b");
        manual.sender = client.user.clone();
        let id = manual.attachment.as_ref().unwrap().id;
        messages.push(manual);
        assert!(client.commit_page(page(chat, 20, messages)).await?);
        client.resume_queued().await?;
        assert_eq!(client.transfers_for_ui().await?.len(), 10);
        assert_eq!(client.workers.lock().await.len(), 1);
        assert!(
            client
                .workers
                .lock()
                .await
                .contains_key(&(automatic, Direction::Download))
        );
        assert_eq!(
            client.queue_managed_download(id).await?.status,
            TransferStatus::Running
        );
        assert_eq!(client.workers.lock().await.len(), 2);
        drop(listener);
        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn sync_starts_managed_download_and_allows_save_as_during_transfer() -> Result<()> {
        let root = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = open(root.path(), &format!("http://{}", listener.local_addr()?)).await?;
        client.enable_auto_downloads();
        let chat = Uuid::new_v4();
        let first = incoming(chat, 2, "first.txt", b"a");
        let second = incoming(chat, 3, "second.txt", b"b");
        let a = first.attachment.as_ref().unwrap().id;
        let b = second.attachment.as_ref().unwrap().id;
        let serve_sync = async {
            let mut cursor = Uuid::nil();
            for page in [page(chat, 1, vec![]), page(chat, 4, vec![first, second])] {
                respond(
                    &listener,
                    &format!("GET /v2/sync?cursor={cursor}"),
                    &serde_json::to_vec(&page)?,
                )
                .await?;
                cursor = page.page_id;
                respond(
                    &listener,
                    "POST /v2/sync/ack",
                    &serde_json::to_vec(&SyncPosition { cursor })?,
                )
                .await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let sync = async {
            assert_eq!(client.sync_inbox().await?.last_seq, 0);
            assert_eq!(client.sync_inbox().await?.last_seq, 3);
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(serve_sync, sync)?;
        respond(&listener, &format!("POST /v2/files/{a}/download"), b"").await?;
        respond(&listener, &format!("GET /v1/files/{a}/chunks/0"), b"a").await?;
        completed(&client, a).await?;
        assert!(client.verified_attachment_path(a).await?.is_some());
        assert!(client.saved_destination(a).await?.is_none());
        let ack: bool = sqlx::query_scalar("SELECT ack_pending FROM local_files WHERE id = ?")
            .bind(a.to_string())
            .fetch_one(&client.db)
            .await?;
        assert!(ack);
        timeout(Duration::from_secs(5), async {
            while !client
                .workers
                .lock()
                .await
                .contains_key(&(b, Direction::Download))
            {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let export = root.path().join("second-export.txt");
        let prepare = {
            let client = client.clone();
            let path = export.clone();
            tokio::spawn(async move { client.queue_download(b, path).await })
        };
        timeout(Duration::from_secs(5), async {
            while !client.workers.lock().await.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        respond(&listener, &format!("POST /v2/files/{b}/download"), b"").await?;
        prepare.await??;
        // A managed request must not overwrite the user's in-progress external export.
        assert_eq!(
            client.queue_managed_download(b).await?.status,
            TransferStatus::Running
        );
        respond(&listener, &format!("POST /v2/files/{b}/download"), b"").await?;
        respond(&listener, &format!("GET /v1/files/{b}/chunks/0"), b"b").await?;
        completed(&client, b).await?;
        assert_eq!(client.saved_destination(b).await?, Some(export.clone()));
        assert_eq!(tokio::fs::read(&export).await?, b"b");
        assert!(client.verified_attachment_path(b).await?.is_some());
        let mut recall = page(chat, 6, vec![]);
        recall.events.push(SyncEvent::Recalled(MessageRecall {
            seq: 5,
            message_seq: 3,
        }));
        client.commit_page(recall).await?;
        assert!(client.verified_attachment_path(b).await.is_err());
        assert_eq!(tokio::fs::read(&export).await?, b"b");
        Ok(())
    }

    #[tokio::test]
    async fn recall_cancels_pending_exports_even_after_local_deletion_or_redacted_replay()
    -> Result<()> {
        let root = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = open(root.path(), &format!("http://{}", listener.local_addr()?)).await?;
        let chat = Uuid::new_v4();
        let messages: Vec<_> = (1..=3)
            .map(|seq| incoming(chat, seq, "report.txt", b"original"))
            .collect();
        client.commit_page(page(chat, 4, messages.clone())).await?;
        let mut paths = Vec::new();
        for message in &messages {
            let id = message.attachment.as_ref().unwrap().id;
            let export = root.path().join(format!("{id}.txt"));
            client.queue_download(id, export.clone()).await?;
            client.pause(id, Direction::Download).await?;
            respond(&listener, &format!("POST /v2/files/{id}/download"), b"").await?;
            timeout(Duration::from_secs(5), async {
                while client
                    .workers
                    .lock()
                    .await
                    .contains_key(&(id, Direction::Download))
                {
                    tokio::task::yield_now().await;
                }
            })
            .await?;
            assert_eq!(
                client.transfers_for_ui().await?[0].status,
                TransferStatus::Paused
            );
            let spool = client.staging.join(format!("download-{id}.part"));
            tokio::fs::write(&spool, b"part").await?;
            tokio::fs::write(&export, b"unrelated").await?;
            paths.push((id, spool, export));
        }
        client.hide_message(chat, 3).await?;
        assert_eq!(
            client.transfers_for_ui().await?.len(),
            3,
            "local deletion preserves a pending explicit export"
        );
        let mut replay = messages[1].clone();
        replay.recalled = true;
        replay.attachment = None;
        let mut update = page(chat, 7, vec![replay]);
        update.events.push(SyncEvent::Recalled(MessageRecall {
            seq: 5,
            message_seq: 1,
        }));
        update.events.push(SyncEvent::Recalled(MessageRecall {
            seq: 6,
            message_seq: 3,
        }));
        client.commit_page(update).await?;
        assert!(client.transfers().await?.is_empty());
        for (id, spool, export) in paths {
            assert!(!spool.exists());
            assert!(client.resume(id, Direction::Download).await.is_err());
            assert_eq!(tokio::fs::read(export).await?, b"unrelated");
        }
        Ok(())
    }

    #[tokio::test]
    async fn ui_poll_keeps_completed_media_downloads() -> Result<()> {
        let root = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = open(root.path(), &format!("http://{}", listener.local_addr()?)).await?;
        let chat = Uuid::new_v4();
        for (seq, name) in [(1, "image.jpg"), (2, "movie.mp4")] {
            let message = incoming(chat, seq, name, b"sample");
            let id = message.attachment.as_ref().unwrap().id;
            client.commit_page(page(chat, seq, vec![message])).await?;
            client.queue_managed_download(id).await?;
            respond(&listener, &format!("POST /v2/files/{id}/download"), b"").await?;
            respond(
                &listener,
                &format!("GET /v1/files/{id}/chunks/0"),
                b"sample",
            )
            .await?;
            completed(&client, id).await?;
        }
        let shown = client.transfers_for_ui().await?;
        assert_eq!(shown.len(), 2);
        assert!(
            shown
                .iter()
                .all(|transfer| transfer.status == TransferStatus::Complete)
        );
        Ok(())
    }
}
