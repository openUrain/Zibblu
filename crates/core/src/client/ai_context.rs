use super::*;
use crate::assistant::AiMessage;
pub use crate::assistant::AiContextMessage;
pub use crate::assistant_extract::AuthorizedAiAttachment;
use aho_corasick::AhoCorasickBuilder;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::collections::HashSet;
use tokio::{io::AsyncWriteExt, sync::Notify};

const MAX_MESSAGES: usize = 60;
const MAX_SEARCH_RESULTS: usize = 8;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AiScope {
    Prompt,
    Selected { sequences: Vec<i64> },
    Recent { limit: usize },
    #[serde(skip)]
    Search(AiSearch),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, schemars::JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum AiDirection {
    #[default]
    Any,
    Sent,
    Received,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, schemars::JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum AiMedia {
    #[default]
    Any,
    Image,
    Video,
    File,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSearch {
    #[serde(default)]
    pub query: String,
    pub sender: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub near: Option<i64>,
    #[serde(default)]
    pub direction: AiDirection,
    #[serde(default)]
    pub kind: AiMedia,
    pub limit: Option<usize>,
    #[serde(skip)]
    pub files_only: bool,
}

impl AiSearch {
    pub const NAME_QUOTES: [(char, char); 6] =
        [('"', '"'), ('“', '”'), ('‘', '’'), ('「', '」'), ('『', '』'), ('《', '》')];

    pub fn limit(&self) -> usize {
        self.limit.unwrap_or(MAX_SEARCH_RESULTS)
    }

    pub fn is_filtered_media(&self) -> bool {
        self.kind != AiMedia::Any
    }

    pub fn media_kind(attachment: &Attachment) -> &'static str {
        match attachment.preview_mime() {
            Some(mime) if mime.starts_with("image/") => "image",
            Some(mime) if mime.starts_with("video/") => "video",
            _ => "file",
        }
    }

    // Apply the same rules as Attachment::preview_mime in both query passes,
    // before LIMIT. A page of newer videos must not hide an older photo.
    fn filter_media(&self, query: &mut sqlx::QueryBuilder<'static, sqlx::Sqlite>) -> Result<()> {
        let patterns: Vec<_> = Attachment::PREVIEW_FORMATS.iter()
            .filter(|(_, mime)| match self.kind {
                AiMedia::Image => mime.starts_with("image/"),
                AiMedia::Video => mime.starts_with("video/"),
                AiMedia::File => mime.starts_with("image/") || mime.starts_with("video/"),
                AiMedia::Any => unreachable!(),
            })
            .map(|(suffix, _)| format!("*.{suffix}"))
            .collect();
        query.push(if self.kind == AiMedia::File { " AND NOT (" } else { " AND (" })
            .push("json_extract(payload, '$.attachment.kind') = 'file'
                   AND json_extract(payload, '$.attachment.size') > 0
                   AND EXISTS (SELECT 1 FROM json_each(")
            .push_bind(serde_json::to_string(&patterns)?)
            .push(") ext WHERE lower(json_extract(payload, '$.attachment.name')) GLOB ext.value))");
        Ok(())
    }

    pub(super) fn valid_chat_name(name: &str) -> bool {
        !name.is_empty() && name.trim() == name && name.len() <= 256 && !name.chars().any(char::is_control)
    }

    /// Require a literal name in the current question. The model cannot
    /// derive lookup authority from previous turns, files or other chats.
    pub fn prompt_names_chat(prompt: &str, name: &str) -> bool {
        if !Self::valid_chat_name(name) {
            return false;
        }
        let Ok(matcher) = AhoCorasickBuilder::new().ascii_case_insensitive(true).build([name]) else {
            return false;
        };
        // Handle characters belong to one token, but Chinese text may
        // directly adjoin a handle (e.g. "我给dell发的图片").
        let token = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-');
        let unquoted = |text: &str| {
            let bytes = text.as_bytes();
            matcher.find_overlapping_iter(text).any(|m| {
                let left = m.start() > 0 && token(bytes[m.start() - 1]) && token(bytes[m.start()]);
                let right = m.end() < bytes.len() && token(bytes[m.end()]) && token(bytes[m.end() - 1]);
                !left && !right
            })
        };
        // An explicitly quoted span names one object. A model must not
        // shorten 「Project Alpha」 to a different chat called Project.
        let mut rest = prompt;
        while let Some((index, open, close)) = rest.char_indices().find_map(|(i, c)| {
            Self::NAME_QUOTES.iter().find(|(open, _)| c == *open)
                .map(|&(open, close)| (i, open, close))
        }) {
            let (text, quoted) = rest.split_at(index);
            if unquoted(text) {
                return true;
            }
            let Some((target, tail)) = quoted[open.len_utf8()..].split_once(close) else {
                return false;
            };
            if target.trim().eq_ignore_ascii_case(name) {
                return true;
            }
            rest = tail;
        }
        unquoted(rest)
    }
}

struct TempCleanupGuard {
    path: Option<PathBuf>,
}

impl TempCleanupGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) -> Option<PathBuf> {
        self.path.take()
    }
}

impl Drop for TempCleanupGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Client {
    pub fn profile_dir(&self) -> &Path {
        self.staging.parent().expect("profile staging directory")
    }

    pub async fn ai_messages(&self, conversation: Uuid, scope: AiScope) -> Result<Vec<AiMessage>> {
        let context = self.ai_context_messages(conversation, scope).await?;
        Ok(context
            .into_iter()
            .filter_map(|message| {
                let text = match (message.text, message.attachment) {
                    (Some(text), _) if !text.is_empty() => text,
                    (_, Some(att)) => format!("[Attachment: {}]", att.name),
                    _ => return None,
                };
                Some(AiMessage {
                    sender: message.sender,
                    text,
                })
            })
            .collect())
    }

    pub async fn ai_context_messages(
        &self,
        conversation: Uuid,
        scope: AiScope,
    ) -> Result<Vec<AiContextMessage>> {
        self.ensure_open()?;
        let access = self.ai_access().await?;
        self.read_ai_context(&access, conversation, scope).await
    }

    pub async fn read_ai_context(&self, expected: &AiAccess, conversation: Uuid, scope: AiScope) -> Result<Vec<AiContextMessage>> {
        let now = self.server_now();
        let mut tx = self.db.begin().await?;
        let access = self.ai_access_in_tx(&mut tx).await?;
        ensure!(access == *expected, "AI data access changed. Ask again.");
        let joined_after = ensure_normal_chat(&mut tx, self.user.id, conversation).await?;
        // Do not load stale content into AI while waiting for a remote recall
        // or membership change to sync. Only local, visible sequence IDs go
        // to the owning service. Never hold a SQLite transaction over HTTP.
        let candidates = context_candidates(self.user.id, &access, &mut tx, conversation, joined_after, &scope, now).await?;
        tx.commit().await?;
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        self.check_ai_context(expected, &[conversation], &candidates, &[]).await?;

        let mut tx = self.db.begin().await?;
        ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, "AI data access changed. Ask again.");
        ensure!(ensure_normal_chat(&mut tx, self.user.id, conversation).await? == joined_after,
            "Conversation access changed. Ask again.");
        let messages = checked_context_messages(
            self.user.id, &access, &mut tx, &[(conversation,joined_after)], &scope, self.server_now(), &candidates,
        ).await?;
        tx.commit().await?;
        self.check_ai_access(expected).await?;
        Ok(messages)
    }

    /// A single bounded page across ordinary chats, with only IDs crossing
    /// the authorization gate. No chat names, list or directory go to a model.
    pub async fn search_ai_context(
        &self, expected: &AiAccess, search: AiSearch, restrict: Option<&[Uuid]>,
        ordinary: impl Fn(Uuid) -> bool, mut track: impl FnMut(Uuid) -> Result<()>,
    ) -> Result<Vec<AiContextMessage>> {
        let scope = AiScope::Search(search);
        let mut tx = self.db.begin().await?;
        ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, "AI data access changed. Ask again.");
        let targets = search_targets(&mut tx, self.user.id, restrict, &ordinary).await?;
        if targets.is_empty() { return Ok(Vec::new()); }
        let (mut query, _) = context_query(self.user.id, expected, &targets, &scope, self.server_now(), None)?;
        let rows: Vec<(i64,String)> = query.build_query_as().fetch_all(&mut *tx).await?;
        tx.commit().await?;
        if rows.is_empty() { return Ok(Vec::new()); }
        let mut chats = Vec::new();
        let mut seqs = Vec::new();
        for (seq,id) in rows {
            let id = Uuid::parse_str(&id)?;
            if !chats.contains(&id) {
                track(id)?;
                ensure!(ordinary(id), "Private chats cannot be used with AI.");
                chats.push(id);
            }
            seqs.push(seq);
        }
        self.check_ai_context(expected,&chats,&seqs,&[]).await?;
        let mut tx = self.db.begin().await?;
        ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, "AI data access changed. Ask again.");
        let mut checked = Vec::new();
        for id in chats {
            let cutoff = ensure_normal_chat(&mut tx,self.user.id,id).await?;
            ensure!(ordinary(id) && targets.contains(&(id,cutoff)), "Conversation access changed. Ask again.");
            checked.push((id,cutoff));
        }
        let messages = checked_context_messages(self.user.id,expected,&mut tx,&checked,&scope,self.server_now(),&seqs).await?;
        tx.commit().await?;
        self.check_ai_access(expected).await?;
        Ok(messages)
    }

    pub async fn is_attachment_cached_for_ai(
        &self,
        expected: &AiAccess,
        conversation: Uuid,
        seq: i64,
        attachment: &Attachment,
    ) -> Result<bool> {
        self.ensure_open()?;
        if !media_store::is_valid_sha256(&attachment.sha256) {
            return Ok(false);
        }
        let mut tx = self.db.begin().await?;
        let joined_after = ensure_normal_chat(&mut tx, self.user.id, conversation).await?;
        ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, "AI data access changed. Ask again.");
        expected.require(AiData::Attachments)?;
        let ok = verify_message_attachment_in_tx(
            &mut tx,
            conversation,
            joined_after,
            seq,
            attachment,
            self.server_now(),
        )
        .await
        .is_ok();
        tx.commit().await?;
        if !ok {
            return Ok(false);
        }
        let cached = self.has_verified_media(
            conversation,
            seq,
            Some(attachment.id),
            MediaVariant::for_attachment(attachment),
            &attachment.sha256,
            false,
        )
        .await?;
        self.check_ai_access(expected).await?;
        Ok(cached)
    }

    pub async fn fetch_authorized_attachment_for_ai(
        &self,
        expected: &AiAccess,
        conversation: Uuid,
        seq: i64,
        attachment: &Attachment,
        cancel: Arc<Notify>,
        progress: impl Fn(u64, u64) + Send + Sync,
    ) -> Result<AuthorizedAiAttachment> {
        self.ensure_open()?;
        ensure!(
            media_store::is_valid_sha256(&attachment.sha256) && attachment.is_valid(),
            "This attachment has no valid integrity digest"
        );
        expected.require(AiData::Attachments)?;
        let cancel_fut = cancel.notified();
        tokio::pin!(cancel_fut);

        // 1. Re-verify authorization, visibility, recall/deletion state, expiry, and attachment identity.
        {
            let mut tx = self.db.begin().await?;
            ensure!(self.ai_access_in_tx(&mut tx).await? == *expected, "AI data access changed. Ask again.");
            let joined_after = ensure_normal_chat(&mut tx, self.user.id, conversation).await?;
            verify_message_attachment_in_tx(
                &mut tx,
                conversation,
                joined_after,
                seq,
                attachment,
                self.server_now(),
            )
            .await?;
            tx.commit().await?;
        }

        // 2. Use verified local cache in read-only mode if available.
        let variant = MediaVariant::for_attachment(attachment);
        if let Some((_, path, size)) = self
            .verified_media_path(
                conversation,
                seq,
                Some(attachment.id),
                variant,
                &attachment.sha256,
                true,
            )
            .await?
            && size == attachment.size
        {
            self.check_ai_access(expected).await?;
            let path_check = path.clone();
            let opened = tokio::task::spawn_blocking(move || -> Result<()> {
                let meta = std::fs::symlink_metadata(&path_check)?;
                ensure!(
                    meta.is_file() && !staging::is_link(&meta) && meta.len() == size,
                    "Cached attachment is unavailable"
                );
                let _ = std::fs::File::open(&path_check)?;
                Ok(())
            })
            .await?;
            if opened.is_ok() {
                self.check_ai_access(expected).await?;
                progress(attachment.size, attachment.size);
                return Ok(AuthorizedAiAttachment::Cached(path));
            }
        }

        // 3. Download on demand into media_root/tmp with RAII cleanup and cancellation.
        let tmp_dir = media_store::fs_path(&self.media_root().join("tmp"));
        tokio::fs::create_dir_all(&tmp_dir).await?;
        let prefix = format!("ai-att-{}-", Uuid::new_v4().simple());
        let temp_guard = self.track_temp_prefix(&prefix);
        let temp_path = tmp_dir.join(format!("{prefix}part"));
        let mut cleanup = TempCleanupGuard::new(temp_path.clone());

        {
            let mut file = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .await?;
            let mut hasher = Sha256::new();
            let mut offset = 0u64;
            progress(0, attachment.size);

            while offset < attachment.size {
                self.check_ai_access(expected).await?;
                let expected = (attachment.size - offset).min(CHUNK_SIZE) as usize;
                let chunk = tokio::select! {
                    biased;
                    _ = &mut cancel_fut => bail!("Cancelled"),
                    res = self.read_attachment_chunk(attachment.id, offset, expected) => res?,
                };
                ensure!(
                    chunk.len() == expected,
                    "Attachment chunk length mismatch"
                );
                tokio::select! {
                    biased;
                    _ = &mut cancel_fut => bail!("Cancelled"),
                    res = file.write_all(&chunk) => res?,
                }
                hasher.update(&chunk);
                offset += chunk.len() as u64;
                progress(offset, attachment.size);
            }
            file.flush().await?;
            file.sync_all().await?;

            ensure!(
                offset == attachment.size,
                "Attachment download size mismatch"
            );
            let actual_sha = format!("{:x}", hasher.finalize());
            ensure!(
                actual_sha == attachment.sha256,
                "Attachment SHA-256 verification failed"
            );
        }

        // Re-check DB authorization in case the message was recalled or deleted mid-download.
        self.ensure_ai_authorized(conversation, &[seq], &[(seq, attachment.clone())])
            .await?;

        self.check_ai_access(expected).await?;
        let path = cleanup.disarm().expect("disarmed temp path");
        Ok(AuthorizedAiAttachment::Temporary {
            path,
            _temp_guard: temp_guard,
        })
    }

    /// Final gate before any content leaves for the AI provider.
    pub async fn ensure_ai_authorized(
        &self,
        conversation: Uuid,
        message_seqs: &[i64],
        attachments: &[(i64, Attachment)],
    ) -> Result<()> {
        self.ensure_open()?;
        let now = self.server_now();
        let mut tx = self.db.begin().await?;
        let joined_after = ensure_normal_chat(&mut tx, self.user.id, conversation).await?;
        let access = self.ai_access_in_tx(&mut tx).await?;
        if !attachments.is_empty() { access.require(AiData::Attachments)?; }
        if message_seqs.iter().any(|seq| !attachments.iter().any(|(file_seq, _)| file_seq == seq)) {
            access.require(AiData::Messages)?;
        }
        for &seq in message_seqs {
            verify_visible_message_in_tx(&mut tx, conversation, joined_after, seq, now, false).await?;
        }
        for (seq, attachment) in attachments {
            verify_message_attachment_in_tx(
                &mut tx,
                conversation,
                joined_after,
                *seq,
                attachment,
                now,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

pub(super) async fn ensure_normal_chat(
    db: &mut SqliteConnection,
    user: Uuid,
    conversation: Uuid,
) -> Result<Option<i64>> {
    let cutoff: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT json_extract(chat.value, '$.joined_after')
         FROM directory,
             json_each(directory.payload, '$.conversations') AS chat,
             json_each(chat.value, '$.members') AS member
         WHERE directory.id = 1
           AND json_extract(chat.value, '$.id') = ?1
           AND NOT EXISTS (SELECT 1 FROM local_deleted_chats WHERE conversation_id = ?1)
           AND json_extract(member.value, '$.id') = ?2
         LIMIT 1",
    )
    .bind(conversation.to_string())
    .bind(user.to_string())
    .fetch_optional(db)
    .await?;
    match cutoff {
        Some(joined_after) => Ok(joined_after),
        None => bail!("AI is only available in your normal chats"),
    }
}

async fn verify_visible_message_in_tx(
    db: &mut SqliteConnection,
    conversation: Uuid,
    joined_after: Option<i64>,
    seq: i64,
    now: i64,
    attachment: bool,
) -> Result<Option<Attachment>> {
    // An authorization recheck needs only existence or the attachment's
    // identity. Never hydrate text, sender, or previews to compare metadata.
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(if attachment {
        "SELECT json_extract(payload, '$.attachment') FROM inbox WHERE seq = "
    } else {
        "SELECT NULL FROM inbox WHERE seq = "
    });
    query.push_bind(seq);
    query
        .push(" AND conversation_id = ")
        .push_bind(conversation.to_string());
    if let Some(cutoff) = joined_after {
        query.push(" AND seq > ").push_bind(cutoff);
    }
    query
        .push(
            " AND seq NOT IN (SELECT seq FROM hidden_messages)
              AND seq NOT IN (SELECT seq FROM local_deleted_messages)
              AND coalesce(json_extract(payload, '$.recalled'), 0) = 0
              AND json_extract(payload, '$.expired') IS NULL
              AND (json_extract(payload, '$.expires_at') IS NULL OR json_extract(payload, '$.expires_at') > ",
        )
        .push_bind(now)
        .push(")");

    let payload: Option<String> = query.build_query_scalar().fetch_optional(db).await?
        .context("Some authorized messages are no longer available in the chat")?;
    payload.as_deref().map(serde_json::from_str).transpose().context("Could not check the attachment")
}

async fn verify_message_attachment_in_tx(
    db: &mut SqliteConnection,
    conversation: Uuid,
    joined_after: Option<i64>,
    seq: i64,
    attachment: &Attachment,
    now: i64,
) -> Result<()> {
    let current = verify_visible_message_in_tx(db, conversation, joined_after, seq, now, true).await?;
    ensure!(
        current.as_ref() == Some(attachment),
        "Attachment metadata does not match the authorized message"
    );
    Ok(())
}

async fn search_targets(
    db: &mut SqliteConnection, user: Uuid, restrict: Option<&[Uuid]>, ordinary: impl Fn(Uuid) -> bool,
) -> Result<Vec<(Uuid,Option<i64>)>> {
    let rows: Vec<(String,i64)> = sqlx::query_as(
        "SELECT json_extract(chat.value, '$.id'), json_extract(chat.value, '$.joined_after')
         FROM directory, json_each(directory.payload, '$.conversations') AS chat
         WHERE directory.id=1 AND json_type(chat.value, '$.joined_after')='integer'
           AND EXISTS (SELECT 1 FROM json_each(chat.value, '$.members') AS member
                       WHERE json_extract(member.value, '$.id')=?1)
           AND NOT EXISTS (SELECT 1 FROM local_deleted_chats WHERE conversation_id=json_extract(chat.value,'$.id'))")
        .bind(user.to_string()).fetch_all(db).await?;
    let mut targets = Vec::new();
    for (id,cutoff) in rows {
        let id = Uuid::parse_str(&id)?;
        if !id.is_nil() && restrict.is_none_or(|allowed|allowed.contains(&id)) && ordinary(id) {
            targets.push((id,Some(cutoff)));
        }
    }
    Ok(targets)
}

fn context_query(
    owner: Uuid,
    access: &AiAccess,
    targets: &[(Uuid, Option<i64>)],
    scope: &AiScope,
    now: i64,
    verified: Option<&[i64]>,
) -> Result<(sqlx::QueryBuilder<'static, sqlx::Sqlite>, Option<usize>)> {
    if let AiScope::Search(search) = scope {
        access.require(if search.files_only { AiData::Attachments } else { AiData::Messages })?;
        if search.sender.is_some() { access.require(AiData::Contacts)?; }
    }
    // Filter and project in SQLite so that a mixed source cannot carry a
    // denied attachment name or caption into search, preview or extraction.
    let included = match scope {
        // Search limits apply to the tool's own category. A page of recent
        // files must not crowd out the latest text, even when both are on.
        AiScope::Search(search) => (!search.files_only, search.files_only),
        _ => (access.messages, access.attachments),
    };
    let (mut payload, available) = match included {
        (true, true) => ("payload".to_owned(), "(json_type(payload, '$.text') = 'text' OR attachment_id IS NOT NULL)"),
        (true, false) => ("json_remove(payload, '$.attachment')".to_owned(), "json_type(payload, '$.text') = 'text' AND length(json_extract(payload, '$.text')) > 0"),
        (false, true) => ("json_remove(payload, '$.text')".to_owned(), "attachment_id IS NOT NULL"),
        (false, false) => bail!("AI access to this data is off. Review AI data access in Settings."),
    };
    if !access.contacts { payload = format!("json_set({payload}, '$.sender.handle', '')"); }
    let projection = if verified.is_some() { &payload } else { "seq, conversation_id" };
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT {projection} FROM inbox"));
    if targets.len() != 1 {
        query.push(" JOIN json_each(").push_bind(serde_json::to_string(targets)?)
            .push(") AS allowed ON conversation_id=json_extract(allowed.value,'$[0]') AND seq>json_extract(allowed.value,'$[1]')");
    }
    query.push(" WHERE seq > 0 AND ").push(available);
    if let Some(sequences) = verified {
        query.push(" AND seq IN (SELECT value FROM json_each(")
            .push_bind(serde_json::to_string(sequences)?).push("))");
    }
    query.push(
        " AND coalesce(json_extract(payload, '$.recalled'), 0) = 0
           AND json_extract(payload, '$.expired') IS NULL
           AND (json_extract(payload, '$.expires_at') IS NULL OR json_extract(payload, '$.expires_at') > ",
    );
    query.push_bind(now);
    query.push(
        ")
           AND seq NOT IN (SELECT seq FROM hidden_messages)
           AND seq NOT IN (SELECT seq FROM local_deleted_messages)",
    );
    if let [(conversation, joined_after)] = targets {
        query.push(" AND conversation_id = ").push_bind(conversation.to_string());
        if let Some(cutoff) = joined_after {
            query.push(" AND seq > ").push_bind(*cutoff);
        }
    }

    let expected = match scope {
        AiScope::Prompt => unreachable!(),
        AiScope::Selected { sequences } => {
            let count = sequences.len();
            ensure!(
                (1..=MAX_MESSAGES).contains(&count),
                "Select between 1 and 60 messages"
            );
            let unique: HashSet<i64> = sequences.iter().copied().collect();
            ensure!(
                unique.len() == count,
                "Some selected messages are unavailable in this chat"
            );
            query.push(" AND seq IN (");
            let mut ids = query.separated(", ");
            for sequence in sequences {
                ids.push_bind(*sequence);
            }
            ids.push_unseparated(") ORDER BY json_extract(payload, '$.created_at'), seq");
            Some(count)
        }
        AiScope::Recent { limit } => {
            ensure!(
                (1..=MAX_MESSAGES).contains(limit),
                "Choose up to 60 recent messages"
            );
            query
                .push(" ORDER BY json_extract(payload, '$.created_at') DESC, seq DESC LIMIT ")
                .push_bind(*limit as i64);
            None
        }
        AiScope::Search(search) => {
            ensure!(search.query.len() <= MAX_AI_PROMPT_BYTES, "Search keyword is too long");
            ensure!((1..=MAX_SEARCH_RESULTS).contains(&search.limit()), "Choose up to 8 results");
            if search.direction != AiDirection::Any {
                query.push(" AND json_extract(payload, '$.sender.id')")
                    .push(if search.direction == AiDirection::Sent { " = " } else { " <> " })
                    .push_bind(owner.to_string());
            }
            if search.is_filtered_media() {
                ensure!(search.files_only, "Media filters require a file search");
                search.filter_media(&mut query)?;
            }
            if let Some(sender) = &search.sender {
                query.push(" AND lower(json_extract(payload, '$.sender.handle')) = lower(")
                    .push_bind(sender.clone()).push(")");
            }
            if let Some(since) = search.since {
                query.push(" AND json_extract(payload, '$.created_at') >= ").push_bind(since);
            }
            if let Some(until) = search.until {
                query.push(" AND json_extract(payload, '$.created_at') <= ").push_bind(until);
            }
            for word in search.query.split_whitespace().take(8) {
                if cfg!(full_client) && word.chars().count() >= 3 {
                    let field = if search.files_only { "filename" } else { "message" };
                    query.push(" AND seq IN (SELECT rowid FROM ai_search_fts WHERE ai_search_fts MATCH ")
                        .push_bind(format!("{field}:\"{}\"", word.replace('"', "\"\""))).push(")");
                } else {
                    query.push(" AND instr(lower(coalesce(json_extract(payload, ")
                        .push(if search.files_only { "'$.attachment.name'" } else { "'$.text'" })
                        .push("), '')), lower(").push_bind(word.to_owned()).push(")) > 0");
                }
            }
            if let Some(near) = search.near.filter(|seq| *seq > 0) {
                query.push(" ORDER BY abs(seq - ").push_bind(near).push("), seq DESC");
            } else {
                query.push(" ORDER BY json_extract(payload, '$.created_at') DESC, seq DESC");
            }
            query.push(" LIMIT ").push_bind(search.limit() as i64);
            None
        }
    };

    Ok((query, expected))
}

async fn context_candidates(
    owner: Uuid,
    access: &AiAccess,
    db: &mut SqliteConnection,
    conversation: Uuid,
    joined_after: Option<i64>,
    scope: &AiScope,
    now: i64,
) -> Result<Vec<i64>> {
    if matches!(scope, AiScope::Prompt) {
        return Ok(Vec::new());
    }
    let (mut query, expected) = context_query(owner, access, &[(conversation,joined_after)], scope, now, None)?;
    let ids: Vec<i64> = query.build_query_scalar().fetch_all(db).await?;
    ensure!(expected.is_none_or(|count| ids.len() == count),
        "Some selected messages are unavailable in this chat");
    Ok(ids)
}

async fn checked_context_messages(
    owner: Uuid,
    access: &AiAccess,
    db: &mut SqliteConnection,
    targets: &[(Uuid, Option<i64>)],
    scope: &AiScope,
    now: i64,
    verified: &[i64],
) -> Result<Vec<AiContextMessage>> {
    let (mut query, _) = context_query(owner, access, targets, scope, now, Some(verified))?;
    let mut rows: Vec<String> = query.build_query_scalar().fetch_all(db).await?;
    ensure!(rows.len() == verified.len(), "Some selected messages are unavailable in this chat");
    if matches!(scope, AiScope::Recent { .. }) {
        rows.reverse();
    }

    rows.into_iter()
        .map(|row| {
            let message: Message =
                serde_json::from_str(&row).context("Could not read a selected message")?;
            ensure!(targets.iter().any(|(id,_)| *id == message.conversation_id) && verified.contains(&message.seq),
                "The selected context changed. Ask again.");
            ensure!(
                !message.recalled && message.expired.is_none(),
                "Some selected messages are unavailable in this chat"
            );
            ensure!(
                message.expires_at.is_none_or(|expires_at| expires_at > now),
                "Some selected messages have expired"
            );
            ensure!(
                message.text.as_deref().is_some_and(|t| !t.is_empty())
                    || message.attachment.is_some(),
                "The selected message contains no readable content"
            );
            Ok(AiContextMessage {
                conversation_id:message.conversation_id,
                seq: message.seq,
                sent: message.sender.id == owner,
                sender: message.sender.handle,
                text: message.text,
                attachment: message.attachment,
                created_at: message.created_at,
                expires_at: message.expires_at,
                expired: message.expired,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise both SQLite projections. The Online integration test covers
    // fresh server authorization between these two queries.
    async fn scoped_context_messages(
        access: &AiAccess, db: &mut SqliteConnection, conversation: Uuid,
        joined_after: Option<i64>, scope: AiScope, now: i64,
    ) -> Result<Vec<AiContextMessage>> {
        let ids = context_candidates(Uuid::nil(), access, db, conversation, joined_after, &scope, now).await?;
        if ids.is_empty() { return Ok(Vec::new()); }
        checked_context_messages(Uuid::nil(), access, db, &[(conversation,joined_after)], &scope, now, &ids).await
    }

    async fn setup_schema(db: &mut SqliteConnection) -> Result<()> {
        sqlx::raw_sql(
            "CREATE TABLE inbox (seq INTEGER PRIMARY KEY, conversation_id TEXT, payload TEXT, attachment_id TEXT);
             CREATE TABLE hidden_messages (seq INTEGER PRIMARY KEY);
             CREATE TABLE local_deleted_chats (conversation_id TEXT PRIMARY KEY);
             CREATE TABLE local_deleted_messages (seq INTEGER PRIMARY KEY, conversation_id TEXT, attachment_id TEXT);
             CREATE TABLE directory (id INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .execute(db)
        .await?;
        Ok(())
    }

    fn make_message(
        seq: i64,
        conversation_id: Uuid,
        sender: User,
        text: Option<&str>,
        attachment: Option<Attachment>,
        recalled: bool,
        expired: Option<ExpiredPayload>,
    ) -> Message {
        Message {
            seq,
            conversation_id,
            sender,
            created_at: seq * 1000,
            text: text.map(str::to_owned),
            attachment,
            ai_provider: None,
            published_at: None,
            ai_sources: Vec::new(),
            recalled,
            reply_to: None,
            nonce: None,
            expires_at: None,
            expired,
            pending: None,
            local_file: false,
        }
    }

    #[tokio::test]
    async fn cross_chat_page_excludes_lan_deleted_unjoined_and_revoked_sources() -> Result<()> {
        use sqlx::Connection;
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        setup_schema(&mut db).await?;
        let own = User { id: Uuid::new_v4(), handle: "account".into() };
        let ids = [();5].map(|_|Uuid::new_v4());
        let mut chats = Vec::new();
        for (i,id) in ids.iter().enumerate() {
            let sender = if i == 3 {Uuid::new_v4()} else {own.id};
            chats.push(serde_json::json!({"id":id,"members":[{"id":sender}],"joined_after":i}));
            let msg = make_message(i as i64 + 1,*id,own.clone(),Some("visible"),None,false,None);
            sqlx::query("INSERT INTO inbox VALUES (?, ?, ?, NULL)").bind(msg.seq).bind(id.to_string())
                .bind(serde_json::to_string(&msg)?).execute(&mut db).await?;
        }
        sqlx::query("INSERT INTO directory VALUES (1,?)").bind(serde_json::json!({"conversations":chats}).to_string()).execute(&mut db).await?;
        sqlx::query("INSERT INTO local_deleted_chats VALUES (?)").bind(ids[2].to_string()).execute(&mut db).await?;
        let targets = search_targets(&mut db,own.id,None,|id|id!=ids[4]).await?;
        assert_eq!(targets.len(),2);
        let mut access = AiAccess {revision:[Uuid::new_v4(),Uuid::new_v4()],messages:true,contacts:false,groups:false,attachments:false};
        let scope = AiScope::Search(serde_json::from_str("{}")?);
        let (mut query,_) = context_query(own.id,&access,&targets,&scope,6000,None)?;
        let rows:Vec<(i64,String)> = query.build_query_as().fetch_all(&mut db).await?;
        assert_eq!(rows,[(2,ids[1].to_string()),(1,ids[0].to_string())]);
        let verified = checked_context_messages(own.id,&access,&mut db,&targets,&scope,6000,&[1,2]).await?;
        assert!(verified.iter().all(|row|row.sender.is_empty()));
        assert_eq!(verified[0].conversation_id,ids[1]);
        assert_eq!(search_targets(&mut db,own.id,Some(&ids[..1]),|_|true).await?.len(),1);
        assert!(search_targets(&mut db,own.id,Some(&[]),|_|true).await?.is_empty());
        sqlx::query("INSERT INTO hidden_messages VALUES (1)").execute(&mut db).await?;
        assert!(checked_context_messages(own.id,&access,&mut db,&targets,&scope,6000,&[1,2]).await.is_err());
        access.messages=false;
        assert!(context_query(own.id,&access,&targets,&scope,6000,None).is_err());
        Ok(())
    }

    #[test]
    fn chat_names_must_be_literal_and_account_tokens_cannot_be_split() {
        for (prompt, name) in [
            ("帮我看看我给dell发了什么消息", "Dell"),
            ("我给Dell发的那张图片里面是啥", "dell"),
            ("Find @dell_1", "Dell_1"),
            ("总结「考研小组」的聊天", "考研小组"),
            ("我给张三发的消息", "张三"),
            ("查「Project Alpha」和“Dell”", "dell"),
            ("查「Project Alpha」和Project的消息", "Project"),
            ("Dell2 and Dell", "Dell"),
        ] {
            assert!(AiSearch::prompt_names_chat(prompt, name));
        }
        for name in ["", "Dell", "D", "Dell_1", "秘密", "Dell_12\n"] {
            assert!(!AiSearch::prompt_names_chat("我给dell_12和Adell发的图片", name));
        }
        for (open, close) in AiSearch::NAME_QUOTES {
            let prompt = format!("Check chat {open}Project Alpha{close}");
            assert!(AiSearch::prompt_names_chat(&prompt, "Project Alpha"));
            assert!(!AiSearch::prompt_names_chat(&prompt, "Project"));
            assert!(!AiSearch::prompt_names_chat(&prompt, "Alpha"));
        }
        assert!(!AiSearch::prompt_names_chat("查聊天「考研小组」", "考研"));
        assert!(!AiSearch::prompt_names_chat("查聊天「考研小组", "考研"));
    }

    #[tokio::test]
    async fn direction_and_media_filter_both_passes_before_the_page_limit() -> Result<()> {
        use sqlx::Connection;
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        setup_schema(&mut db).await?;
        let chat = Uuid::new_v4();
        let own = User { id: Uuid::new_v4(), handle: "alice".into() };
        let peer = User { id: Uuid::new_v4(), handle: "dell".into() };
        let access = AiAccess {
            revision: [Uuid::new_v4(), Uuid::new_v4()], messages: false,
            contacts: false, groups: false, attachments: true,
        };
        for seq in 1..=14 {
            let from = if seq == 14 { &peer } else { &own };
            let name = match seq {
                1 | 2 | 14 => "race.JPeG",
                3 => "empty.png",
                4 => "folder.jpg",
                _ => "demo.mp4",
            };
            let att = Attachment {
                id: Uuid::new_v4(), name: name.into(),
                kind: if seq == 4 { AttachmentKind::Folder } else { AttachmentKind::File },
                size: if seq == 3 { 0 } else { 128 }, sha256: "a".repeat(64),
            };
            let msg = make_message(seq, chat, from.clone(), Some("caption"), Some(att.clone()), false, None);
            sqlx::query("INSERT INTO inbox VALUES (?, ?, ?, ?)").bind(seq).bind(chat.to_string())
                .bind(serde_json::to_string(&msg)?).bind(att.id.to_string()).execute(&mut db).await?;
        }
        let targets = [(chat, None)];
        for (direction, kind, expected) in [
            ("sent", "image", 2), ("received", "image", 14), ("sent", "file", 4),
            ("sent", "video", 13), ("any", "any", 14),
        ] {
            let mut search: AiSearch = serde_json::from_value(serde_json::json!({
                "direction": direction, "kind": kind, "limit": 1
            }))?;
            search.files_only = true;
            let scope = AiScope::Search(search);
            let ids = context_candidates(own.id, &access, &mut db, chat, None, &scope, 100_000).await?;
            assert_eq!(ids, [expected]);
            let rows = checked_context_messages(own.id, &access, &mut db, &targets, &scope, 100_000, &ids).await?;
            assert_eq!(rows[0].sent, expected != 14);
            assert!(rows[0].sender.is_empty() && rows[0].text.is_none());
            if kind != "any" {
                assert_eq!(AiSearch::media_kind(rows[0].attachment.as_ref().unwrap()), kind);
            }
            if direction == "sent" && kind == "image" {
                assert!(checked_context_messages(own.id, &access, &mut db, &targets, &scope, 100_000, &[14]).await.is_err());
                assert!(checked_context_messages(own.id, &access, &mut db, &targets, &scope, 100_000, &[13]).await.is_err());
            }
        }
        let text = AiAccess { messages: true, attachments: false, ..access };
        let sent = AiScope::Search(serde_json::from_str(r#"{"direction":"sent","limit":1}"#)?);
        assert_eq!(context_candidates(own.id, &text, &mut db, chat, None, &sent, 100_000).await?, [13]);
        for input in [r#"{"kind":"image"}"#, r#"{"limit":0}"#, r#"{"limit":9}"#, r#"{"sender":"alice"}"#] {
            let scope = AiScope::Search(serde_json::from_str(input)?);
            assert!(context_query(own.id, &text, &targets, &scope, 100_000, None).is_err());
        }
        for invalid in [r#"{"direction":"someone"}"#, r#"{"kind":"raw"}"#, r#"{"files_only":true}"#] {
            assert!(serde_json::from_str::<AiSearch>(invalid).is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn search_limits_apply_after_projecting_the_requested_data_only() -> Result<()> {
        use sqlx::Connection;
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        setup_schema(&mut db).await?;
        let chat = Uuid::new_v4();
        let user = User { id: Uuid::new_v4(), handle: "alice".into() };
        let access = AiAccess {
            revision: [Uuid::new_v4(), Uuid::new_v4()], messages: true, contacts: true, groups: true, attachments: true,
        };
        for seq in 1..=10 {
            let attachment = Attachment {
                id: Uuid::new_v4(), name: format!("{seq}.pdf"), kind: AttachmentKind::File,
                size: 128, sha256: "a".repeat(64),
            };
            let caption = match seq {
                1 => Some("caption"),
                2 => Some(""),
                _ => None,
            };
            let message = make_message(seq, chat, user.clone(), caption, Some(attachment.clone()), false, None);
            sqlx::query("INSERT INTO inbox VALUES (?, ?, ?, ?)")
                .bind(seq).bind(chat.to_string()).bind(serde_json::to_string(&message)?)
                .bind(attachment.id.to_string()).execute(&mut db).await?;
        }
        let search = |files_only| AiScope::Search(AiSearch {
            files_only, ..AiSearch::default()
        });
        let text = scoped_context_messages(&access, &mut db, chat, None, search(false), 100_000).await?;
        assert_eq!(text.len(), 1);
        assert_eq!(text[0].text.as_deref(), Some("caption"));
        assert!(text[0].attachment.is_none());
        let files = scoped_context_messages(&access, &mut db, chat, None, search(true), 100_000).await?;
        assert_eq!(files.len(), 8);
        assert!(files.iter().all(|msg| msg.text.is_none() && msg.attachment.is_some()));
        // A new message arriving during the server check cannot replace a
        // checked candidate, even if it sorts ahead of every earlier row.
        let recent = AiScope::Recent { limit: 1 };
        let ids = context_candidates(user.id, &access, &mut db, chat, None, &recent, 100_000).await?;
        assert_eq!(ids, vec![10]);
        let newer = make_message(11, chat, user.clone(), Some("newer"), None, false, None);
        sqlx::query("INSERT INTO inbox VALUES (11, ?, ?, NULL)")
            .bind(chat.to_string()).bind(serde_json::to_string(&newer)?).execute(&mut db).await?;
        let checked = checked_context_messages(user.id, &access, &mut db, &[(chat,None)], &recent, 100_000, &ids).await?;
        assert_eq!(checked[0].seq, 10);
        sqlx::query("INSERT INTO hidden_messages VALUES (10)").execute(&mut db).await?;
        assert!(checked_context_messages(user.id, &access, &mut db, &[(chat,None)], &recent, 100_000, &ids).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn ai_scope_is_bounded_to_normal_chat_and_exact_selection() -> Result<()> {
        use sqlx::Connection;
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        setup_schema(&mut db).await?;
        let chat = Uuid::new_v4();
        let other = Uuid::new_v4();
        let private = Uuid::new_v4();
        let user = User {
            id: Uuid::new_v4(),
            handle: "alice".into(),
        };
        let directory = serde_json::json!({
            "conversations": [
                { "id": chat, "members": [&user], "joined_after": 1 },
                { "id": other, "members": [{ "id": Uuid::new_v4() }] },
            ],
        });
        sqlx::query("INSERT INTO directory VALUES (1, ?)")
            .bind(directory.to_string())
            .execute(&mut db)
            .await?;
        let cutoff = ensure_normal_chat(&mut db, user.id, chat).await?;
        assert_eq!(cutoff, Some(1));
        assert!(ensure_normal_chat(&mut db, user.id, other).await.is_err());
        assert!(ensure_normal_chat(&mut db, user.id, private).await.is_err());

        let att = Attachment {
            id: Uuid::new_v4(),
            name: "doc.pdf".into(),
            kind: AttachmentKind::File,
            size: 128,
            sha256: "a".repeat(64),
        };
        let hidden_att = Attachment {
            id: Uuid::new_v4(),
            name: "adjacent.png".into(),
            kind: AttachmentKind::File,
            size: 64,
            sha256: "b".repeat(64),
        };

        let messages = [
            make_message(1, chat, user.clone(), Some("before-join"), None, false, None),
            make_message(2, chat, user.clone(), Some("selected"), None, false, None),
            make_message(3, other, user.clone(), Some("other chat"), None, false, None),
            make_message(4, chat, user.clone(), Some("latest"), None, false, None),
            make_message(5, chat, user.clone(), None, Some(att.clone()), false, None),
            make_message(6, chat, user.clone(), Some("adjacent text"), Some(hidden_att), false, None),
            make_message(7, chat, user.clone(), Some("recalled"), None, true, None),
            make_message(8, chat, user.clone(), Some("expired"), None, false, Some(ExpiredPayload::Text)),
            make_message(9, chat, user.clone(), Some("hidden"), None, false, None),
            make_message(10, chat, user.clone(), Some("deleted"), None, false, None),
        ];
        for msg in messages {
            let att_id = msg.attachment.as_ref().map(|a| a.id.to_string());
            let payload = serde_json::to_string(&msg)?;
            sqlx::query("INSERT INTO inbox VALUES (?, ?, ?, ?)")
                .bind(msg.seq)
                .bind(msg.conversation_id.to_string())
                .bind(payload)
                .bind(att_id)
                .execute(&mut db)
                .await?;
        }
        sqlx::query("INSERT INTO hidden_messages VALUES (9)").execute(&mut db).await?;
        sqlx::query("INSERT INTO local_deleted_messages VALUES (10, ?, NULL)")
            .bind(chat.to_string())
            .execute(&mut db)
            .await?;

        let access = AiAccess {
            revision: [Uuid::new_v4(), Uuid::new_v4()], messages: true, contacts: true, groups: true, attachments: true,
        };
        let text_only = AiAccess { contacts: false, attachments: false, ..access };
        let text = scoped_context_messages(&text_only, &mut db, chat, cutoff,
            AiScope::Selected { sequences: vec![6] }, 100_000).await?;
        assert!(text[0].attachment.is_none() && text[0].sender.is_empty());
        assert_eq!(text[0].text.as_deref(), Some("adjacent text"));
        assert!(scoped_context_messages(&text_only, &mut db, chat, cutoff,
            AiScope::Selected { sequences: vec![5] }, 100_000).await.is_err());
        let files_only = AiAccess { messages: false, ..access };
        let files = scoped_context_messages(&files_only, &mut db, chat, cutoff,
            AiScope::Selected { sequences: vec![6] }, 100_000).await?;
        assert!(files[0].text.is_none() && files[0].attachment.is_some());
        for (permissions, file_search) in [(&files_only, false), (&text_only, true)] {
            let scope = AiScope::Search(AiSearch {
                query: "hello".into(), files_only: file_search, ..AiSearch::default()
            });
            assert!(scoped_context_messages(permissions, &mut db, chat, cutoff, scope, 100_000).await.is_err());
        }

        // Selected [2] must NEVER pull in adjacent message 4 or attachment 5 or 6.
        let chosen = scoped_context_messages(
            &access,
            &mut db,
            chat,
            cutoff,
            AiScope::Selected { sequences: vec![2] },
            100_000,
        )
        .await?;
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].seq, 2);
        assert_eq!(chosen[0].text.as_deref(), Some("selected"));
        assert!(chosen[0].attachment.is_none());

        // Selecting [5] brings only attachment 5, not adjacent 6.
        let chosen_att = scoped_context_messages(
            &access,
            &mut db,
            chat,
            cutoff,
            AiScope::Selected { sequences: vec![5] },
            100_000,
        )
        .await?;
        assert_eq!(chosen_att.len(), 1);
        assert_eq!(chosen_att[0].seq, 5);
        assert_eq!(chosen_att[0].attachment.as_ref(), Some(&att));

        // Rejects pre-join (1), other chat (3), recalled (7), expired (8), hidden (9), deleted (10).
        for forbidden in [1, 3, 7, 8, 9, 10] {
            assert!(
                scoped_context_messages(
                    &access,
                    &mut db,
                    chat,
                    cutoff,
                    AiScope::Selected {
                        sequences: vec![2, forbidden]
                    },
                    100_000,
                )
                .await
                .is_err(),
                "seq {forbidden} must not be selectable"
            );
        }

        sqlx::query("UPDATE inbox SET payload = json_set(payload, '$.created_at', 5000) WHERE seq = 6")
            .execute(&mut db).await?;
        let latest = scoped_context_messages(
            &access,
            &mut db, chat, cutoff, AiScope::Search(AiSearch {
                since: Some(4000), until: Some(6000), ..AiSearch::default()
            }), 100_000,
        ).await?;
        assert_eq!(latest.iter().map(|message| message.seq).collect::<Vec<_>>(), vec![6, 4]);
        assert!(latest.iter().all(|message| message.attachment.is_none()));
        sqlx::query("UPDATE inbox SET payload = json_set(payload, '$.created_at', 4500) WHERE seq = 6")
            .execute(&mut db).await?;
        let by_time = scoped_context_messages(&access, &mut db, chat, cutoff, AiScope::Search(AiSearch {
            since: Some(4500), until: Some(5000), files_only: true, ..AiSearch::default()
        }), 100_000).await?;
        assert_eq!(by_time.iter().map(|message| message.seq).collect::<Vec<_>>(), vec![5, 6]);
        assert!(by_time.iter().all(|message| message.text.is_none()));

        // Recent respects cutoff and excludes recalled/expired/hidden/deleted while preserving attachments.
        let recent = scoped_context_messages(
            &access,
            &mut db,
            chat,
            cutoff,
            AiScope::Recent { limit: 3 },
            100_000,
        )
        .await?;
        assert_eq!(
            recent.iter().map(|m| m.seq).collect::<Vec<_>>(),
            vec![4, 6, 5]
        );
        assert!(
            scoped_context_messages(&access, &mut db, chat, cutoff, AiScope::Prompt, 100_000)
                .await?
                .is_empty()
        );
        assert!(
            scoped_context_messages(&access, &mut db, chat, cutoff, AiScope::Recent { limit: 61 }, 100_000)
                .await
                .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn cached_attachment_expires_by_server_clock_without_expired_flag() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let own = Uuid::new_v4();
        let peer = Uuid::new_v4();
        let chat = Uuid::new_v4();
        let device_id = Uuid::new_v4();
        let session = DeviceSession {
            user: User {
                id: own,
                handle: "alice".into(),
            },
            device_id,
            cursor: Uuid::new_v4(),
        };
        let client = Client::open(dir.path(), Api::new("http://127.0.0.1:1")?, session, false).await?;
        let directory = serde_json::json!({
            "contacts": [],
            "conversations": [{
                "id": chat,
                "title": null,
                "members": [{ "id": own, "handle": "alice" }, { "id": peer, "handle": "bob" }],
                "joined_after": null,
                "activity_at": 1000,
                "preview": null,
                "preview_seq": null,
                "latest_seq": 1,
                "unread": 0,
                "read_through": 1,
                "pinned": false,
                "manual_unread": false,
                "muted": false
            }],
            "pending_contacts": [],
            "remarks": {},
            "names": {},
            "avatars": {},
            "read_receipts": false,
            "server_now": client.server_now()
        });
        sqlx::query("INSERT INTO directory (id, payload) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET payload = excluded.payload")
            .bind(directory.to_string())
            .execute(&client.db)
            .await?;

        let bytes = b"cached document payload";
        let sha256 = format!("{:x}", Sha256::digest(bytes));
        let att = Attachment {
            id: Uuid::new_v4(),
            name: "ttl.txt".into(),
            kind: AttachmentKind::File,
            size: bytes.len() as u64,
            sha256: sha256.clone(),
        };
        let mut msg = make_message(
            1,
            chat,
            User { id: peer, handle: "bob".into() },
            None,
            Some(att.clone()),
            false,
            None,
        );
        let base_now = client.server_now();
        msg.expires_at = Some(base_now + 60_000);
        let mut tx = client.db.begin().await?;
        super::super::local_sync::persist_message(&mut tx, msg).await?;
        tx.commit().await?;

        let rel_path = format!("media/{device_id}/conversations/{chat}/files/{}", att.id);
        let cached_file = client.profile_dir().join(&rel_path);
        std::fs::create_dir_all(cached_file.parent().unwrap())?;
        std::fs::write(&cached_file, bytes)?;
        let variant = MediaVariant::for_attachment(&att).as_str();
        let file_id: i64 = sqlx::query_scalar(
            "INSERT INTO media_files (device_id, conversation_id, variant, content_key, sha256, size, mime, rel_path, status, created_at, updated_at)
             VALUES (?1, ?2, ?8, ?3, ?4, ?5, 'text/plain', ?6, 'available', ?7, ?7)
             RETURNING id",
        )
        .bind(device_id.to_string())
        .bind(chat.to_string())
        .bind(&sha256)
        .bind(&sha256)
        .bind(bytes.len() as i64)
        .bind(&rel_path)
        .bind(base_now)
        .bind(variant)
        .fetch_one(&client.db)
        .await?;
        sqlx::query(
            "INSERT INTO media_refs (file_id, ref_kind, ref_id, conversation_id, attachment_id, variant, created_at)
             VALUES (?1, 'message', '1', ?2, ?3, ?5, ?4)",
        )
        .bind(file_id)
        .bind(chat.to_string())
        .bind(att.id.to_string())
        .bind(base_now)
        .bind(variant)
        .execute(&client.db)
        .await?;

        let first = client.ai_access().await?;
        assert!(client.is_attachment_cached_for_ai(&first, chat, 1, &att).await?);
        let authorized = client
            .fetch_authorized_attachment_for_ai(&first, chat, 1, &att, Arc::new(Notify::new()), |_, _| {})
            .await?;
        assert!(authorized.is_cached());
        client.ensure_ai_authorized(chat, &[1], &[(1, att.clone())]).await?;

        let denied = client.change_ai_access(first.revision, AiData::Attachments, false).await?;
        assert!(client.is_attachment_cached_for_ai(&denied, chat, 1, &att).await.is_err());
        assert!(client.fetch_authorized_attachment_for_ai(&denied, chat, 1, &att, Arc::new(Notify::new()), |_, _| {}).await.is_err());
        assert!(client.ensure_ai_authorized(chat, &[1], &[(1, att.clone())]).await.is_err());
        let selected = client.ai_context_messages(chat, AiScope::Recent { limit: 3 }).await?;
        assert!(selected.iter().all(|item| item.attachment.is_none()));
        let restored = client.change_ai_access(denied.revision, AiData::Attachments, true).await?;
        assert!(client.is_attachment_cached_for_ai(&first, chat, 1, &att).await.is_err());
        assert!(client.fetch_authorized_attachment_for_ai(&first, chat, 1, &att, Arc::new(Notify::new()), |_, _| {}).await.is_err());
        assert!(client.is_attachment_cached_for_ai(&restored, chat, 1, &att).await?);

        // Advance ONLY server_clock_offset past TTL without touching inbox payload.expired.
        client
            .server_clock_offset
            .fetch_add(120_000, std::sync::atomic::Ordering::Relaxed);

        assert!(!client.is_attachment_cached_for_ai(&restored, chat, 1, &att).await?);
        assert!(
            client
                .ai_context_messages(chat, AiScope::Selected { sequences: vec![1] })
                .await
                .is_err()
        );
        assert!(
            client
                .ai_context_messages(chat, AiScope::Recent { limit: 10 })
                .await?
                .is_empty()
        );
        assert!(
            client
                .fetch_authorized_attachment_for_ai(&restored, chat, 1, &att, Arc::new(Notify::new()), |_, _| {})
                .await
                .is_err()
        );
        assert!(
            client
                .ensure_ai_authorized(chat, &[1], &[(1, att.clone())])
                .await
                .is_err()
        );
        // Ordinary cached file remains on disk untouched for offline non-AI history viewing.
        assert!(cached_file.exists());

        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn recalled_message_after_approval_stops_ai_recheck_before_send() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let own = Uuid::new_v4();
        let peer = Uuid::new_v4();
        let chat = Uuid::new_v4();
        let session = DeviceSession {
            user: User { id: own, handle: "alice".into() },
            device_id: Uuid::new_v4(),
            cursor: Uuid::new_v4(),
        };
        let client = Client::open(dir.path(), Api::new("http://127.0.0.1:1")?, session, false).await?;
        let directory = serde_json::json!({
            "contacts": [],
            "conversations": [{
                "id": chat,
                "title": null,
                "members": [{ "id": own, "handle": "alice" }, { "id": peer, "handle": "bob" }],
                "joined_after": null,
                "activity_at": 1000,
                "preview": null,
                "preview_seq": null,
                "latest_seq": 1,
                "unread": 0,
                "read_through": 1,
                "pinned": false,
                "manual_unread": false,
                "muted": false
            }],
            "pending_contacts": [],
            "remarks": {},
            "names": {},
            "avatars": {},
            "read_receipts": false,
            "server_now": client.server_now()
        });
        sqlx::query("INSERT INTO directory (id, payload) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET payload = excluded.payload")
            .bind(directory.to_string())
            .execute(&client.db)
            .await?;

        let att = Attachment {
            id: Uuid::new_v4(),
            name: "secret.txt".into(),
            kind: AttachmentKind::File,
            size: 10,
            sha256: "d".repeat(64),
        };
        let att2 = Attachment {
            id: Uuid::new_v4(),
            name: "secret2.txt".into(),
            kind: AttachmentKind::File,
            size: 10,
            sha256: "e".repeat(64),
        };
        let msg = make_message(
            1,
            chat,
            User { id: peer, handle: "bob".into() },
            Some("confidential"),
            Some(att.clone()),
            false,
            None,
        );
        let msg2 = make_message(
            2,
            chat,
            User { id: peer, handle: "bob".into() },
            Some("second chunk"),
            Some(att2.clone()),
            false,
            None,
        );
        let mut tx = client.db.begin().await?;
        super::super::local_sync::persist_message(&mut tx, msg).await?;
        super::super::local_sync::persist_message(&mut tx, msg2).await?;
        tx.commit().await?;

        // Recall before first chunk leaves -> 0 provider requests.
        client.ensure_ai_authorized(chat, &[1], &[(1, att.clone())]).await?;
        sqlx::query("UPDATE inbox SET payload = json_set(payload, '$.recalled', json('true')) WHERE seq = 1")
            .execute(&client.db)
            .await?;

        let mock_provider_requests = std::sync::atomic::AtomicUsize::new(0);
        if client.ensure_ai_authorized(chat, &[1], &[(1, att)]).await.is_ok() {
            mock_provider_requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        assert_eq!(mock_provider_requests.load(std::sync::atomic::Ordering::SeqCst), 0);

        // Multi-chunk flow: seq 2 is revoked between chunk 1 and chunk 2 -> stops at 1 request.
        mock_provider_requests.store(0, std::sync::atomic::Ordering::SeqCst);
        for chunk_idx in 0..2 {
            if client.ensure_ai_authorized(chat, &[2], &[(2, att2.clone())]).await.is_err() {
                break;
            }
            mock_provider_requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if chunk_idx == 0 {
                sqlx::query("UPDATE inbox SET payload = json_set(payload, '$.recalled', json('true')) WHERE seq = 2")
                    .execute(&client.db)
                    .await?;
            }
        }
        assert_eq!(mock_provider_requests.load(std::sync::atomic::Ordering::SeqCst), 1);

        client.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn cached_attachment_past_expires_at_is_rejected_without_expired_marker() -> Result<()> {
        use sqlx::Connection;
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        setup_schema(&mut db).await?;
        let chat = Uuid::new_v4();
        let user = User { id: Uuid::new_v4(), handle: "alice".into() };
        let att = Attachment {
            id: Uuid::new_v4(),
            name: "doc.txt".into(),
            kind: AttachmentKind::File,
            size: 8,
            sha256: "c".repeat(64),
        };
        let mut msg = make_message(5, chat, user, None, Some(att.clone()), false, None);
        msg.expires_at = Some(10_000);
        sqlx::query("INSERT INTO inbox VALUES (5, ?, ?, ?)")
            .bind(chat.to_string())
            .bind(serde_json::to_string(&msg)?)
            .bind(att.id.to_string())
            .execute(&mut db)
            .await?;

        verify_message_attachment_in_tx(&mut db, chat, None, 5, &att, 9_999).await?;
        for now in [10_000, 10_001] {
            assert!(
                verify_message_attachment_in_tx(&mut db, chat, None, 5, &att, now)
                    .await
                    .is_err(),
                "attachment must be refused once the clock reaches expires_at"
            );
        }
        Ok(())
    }

    #[test]
    fn temporary_authorized_attachment_deletes_file_on_drop() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ai-att-test.part");
        std::fs::write(&path, b"temp-payload")?;
        let active = Arc::new(std::sync::Mutex::new(HashSet::new()));
        let guard = TempFileGuard::track(Arc::clone(&active), "ai-att-test-".into());
        {
            let authorized = AuthorizedAiAttachment::Temporary {
                path: path.clone(),
                _temp_guard: guard,
            };
            assert!(authorized.path().exists());
            assert!(!authorized.is_cached());
        }
        assert!(!path.exists(), "temporary AI attachment must be removed on Drop");
        assert!(active.lock().unwrap().is_empty());
        Ok(())
    }
}
