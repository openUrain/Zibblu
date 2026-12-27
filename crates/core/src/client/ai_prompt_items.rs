//! Local presentation of attachments selected by the user. Agent results never enter this store.
use super::{AiLocalPrompt, Client, ZIBBLU_ASSISTANT, ai_context, ai_prompts, staging};
use crate::{Attachment, AttachmentKind, assistant_extract::MAX_AI_DOC_BYTES};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sqlx::Row;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use tokio::{fs, io::AsyncWriteExt};
use uuid::Uuid;

pub struct AiPromptUpload<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub sha256: &'a str,
    pub thumbnail: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AiPromptChat {
    pub id: Uuid,
    pub name: String,
}

#[derive(Serialize)]
pub struct AiPromptFile {
    pub id: Uuid,
    pub name: String,
    pub size: u64,
    pub has_thumbnail: bool,
}

#[derive(Serialize)]
pub struct AiPromptEntry {
    #[serde(flatten)]
    pub prompt: AiLocalPrompt,
    pub files: Vec<AiPromptFile>,
    pub chats: Vec<AiPromptChat>,
}

pub(super) const COPY_DIR: &str = "ai-prompt-files";

fn copy_name(id: Uuid) -> String {
    format!("prompt-{id}.bin")
}

pub(super) fn copy_id(name: &std::ffi::OsStr) -> Option<&str> {
    let stem = name.to_str()?.strip_prefix("prompt-")?.strip_suffix(".bin")?;
    let id = Uuid::parse_str(stem).ok()?;
    (id.get_version_num() == 4 && id.to_string() == stem).then_some(stem)
}

impl Client {
    async fn prompt_folder(&self, create: bool) -> Result<Option<PathBuf>> {
        let dir = self.profile_dir().join(COPY_DIR);
        if create {
            fs::create_dir_all(&dir).await?;
        }
        let meta = match fs::symlink_metadata(&dir).await {
            Err(e) if !create && e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        ensure!(
            !staging::is_link(&meta) && meta.is_dir(),
            "Invalid attachment folder"
        );
        Ok(Some(dir))
    }

    pub async fn insert_ai_prompt_with_items(
        &self,
        prompt: &AiLocalPrompt,
        files: &[AiPromptUpload<'_>],
        chats: &[AiPromptChat],
    ) -> Result<()> {
        self.insert_thread_prompt(prompt,files,chats,None).await
    }

    pub async fn insert_thread_prompt(&self, prompt:&AiLocalPrompt, files:&[AiPromptUpload<'_>], chats:&[AiPromptChat], thread:Option<(Uuid,i64)>) -> Result<()> {
        if thread.is_none() && files.is_empty() && chats.is_empty() {
            return self.insert_ai_prompt(prompt).await;
        }
        self.ensure_open()?;
        ensure!(files.len() <= 3 && chats.len() <= 8, "Too many attachments");
        ensure!(
            chats.is_empty() || prompt.conversation_id == ZIBBLU_ASSISTANT,
            "Invalid conversation"
        );
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        ai_prompts::ensure_ai_history(&mut tx, self.user.id, prompt.conversation_id).await?;
        if !ai_prompts::insert_ai_prompt_in_tx(&mut tx, prompt).await? {
            return Ok(());
        }
        let key = prompt.id.to_string();
        if let Some((id,epoch))=thread {
            ensure!(prompt.conversation_id==ZIBBLU_ASSISTANT && !id.is_nil(),"Invalid assistant thread");
            let inserted=sqlx::query("INSERT INTO ai_thread_turns(prompt_id,thread,title,epoch)
                SELECT ?1,?2,(SELECT title FROM ai_thread_turns WHERE thread=?2 LIMIT 1),?3
                WHERE coalesce((SELECT max(epoch) FROM ai_thread_turns WHERE thread=?2),0)=?3")
                .bind(&key).bind(id.to_string()).bind(epoch).execute(&mut *tx).await?;
            ensure!(inserted.rows_affected()==1,"Assistant history changed. Ask again.");
        }
        for (position, chat) in chats.iter().enumerate() {
            ai_context::ensure_normal_chat(&mut tx, self.user.id, chat.id).await?;
            sqlx::query("INSERT INTO ai_prompt_items (prompt_id,position,id,name) VALUES (?,?,?,?)")
                .bind(&key)
                .bind((files.len() + position) as i64)
                .bind(chat.id.to_string())
                .bind(&chat.name)
                .execute(&mut *tx)
                .await?;
        }
        // The writer transaction serializes staging with reclamation. Only native snapshots
        // enter here. Never follow a filename supplied by the renderer or use an original path.
        let mut staged = Vec::new();
        let result: Result<()> = async {
            for (position, file) in files.iter().enumerate() {
                let id = Uuid::new_v4();
                let size = file.data.len() as u64;
                ensure!(
                    size > 0
                        && size <= MAX_AI_DOC_BYTES
                        && crate::safe_filename(file.name)
                        && super::media_store::is_valid_sha256(file.sha256),
                    "Invalid attachment"
                );
                let dir = self
                    .prompt_folder(true)
                    .await?
                    .context("Invalid attachment folder")?;
                let path = dir.join(copy_name(id));
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                options.mode(0o600);
                let mut copy = options.open(&path).await?;
                staged.push(path);
                copy.write_all(file.data).await?;
                copy.sync_all().await?;
                sqlx::query(
                    "INSERT INTO ai_prompt_items (prompt_id,position,id,name,size,sha256,thumbnail)
                            VALUES (?,?,?,?,?,?,?)",
                )
                .bind(&key)
                .bind(position as i64)
                .bind(id.to_string())
                .bind(file.name)
                .bind(size as i64)
                .bind(file.sha256)
                .bind(file.thumbnail)
                .execute(&mut *tx)
                .await?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            for path in staged {
                let _ = fs::remove_file(path).await;
            }
            return Err(error);
        }
        tx.commit().await?;
        self.history_changed();
        Ok(())
    }

    pub async fn ai_prompt_history(&self, conversation: Uuid) -> Result<Vec<AiPromptEntry>> {
        self.ensure_open()?;
        let mut tx = self.db.begin().await?;
        ai_prompts::ensure_ai_history(&mut tx, self.user.id, conversation).await?;
        let mut entries: Vec<_> = ai_prompts::list_ai_prompts_in_tx(&mut tx, conversation)
            .await?
            .into_iter()
            .map(|prompt| AiPromptEntry {
                prompt,
                files: vec![],
                chats: vec![],
            })
            .collect();
        let mut by_id: HashMap<_, _> = entries.iter_mut().map(|entry| (entry.prompt.id, entry)).collect();
        let rows = sqlx::query(
            "SELECT i.prompt_id,i.id,i.name,i.size,i.thumbnail IS NOT NULL AS preview
             FROM ai_prompt_items i JOIN ai_local_prompts p ON p.id=i.prompt_id
             WHERE p.conversation_id=? AND p.prompt_text<>'' ORDER BY i.prompt_id,i.position",
        )
        .bind(conversation.to_string())
        .fetch_all(&mut *tx)
        .await?;
        for row in rows {
            let entry = by_id
                .get_mut(&Uuid::parse_str(row.try_get("prompt_id")?)?)
                .context("Missing prompt")?;
            let id = Uuid::parse_str(row.try_get("id")?)?;
            let name = row.try_get("name")?;
            if let Some(size) = row.try_get::<Option<i64>, _>("size")? {
                entry.files.push(AiPromptFile {
                    id,
                    name,
                    size: size as u64,
                    has_thumbnail: row.try_get("preview")?,
                });
            } else {
                entry.chats.push(AiPromptChat { id, name });
            }
        }
        Ok(entries)
    }

    pub async fn ai_prompt_thumbnail(
        &self,
        conversation: Uuid,
        prompt: Uuid,
        file: Uuid,
    ) -> Result<Option<String>> {
        self.ensure_open()?;
        let mut tx = self.db.begin().await?;
        ai_prompts::ensure_ai_history(&mut tx, self.user.id, conversation).await?;
        Ok(sqlx::query_scalar(
            "SELECT i.thumbnail FROM ai_prompt_items i JOIN ai_local_prompts p ON p.id=i.prompt_id
             WHERE p.conversation_id=? AND p.id=? AND p.prompt_text<>'' AND i.id=? AND i.thumbnail IS NOT NULL",
        ).bind(conversation.to_string()).bind(prompt.to_string()).bind(file.to_string())
            .fetch_optional(&mut *tx).await?)
    }

    pub async fn ai_prompt_file(
        &self,
        conversation: Uuid,
        prompt: Uuid,
        file: Uuid,
    ) -> Result<(Attachment, PathBuf)> {
        self.ensure_open()?;
        let mut tx = self.db.begin().await?;
        ai_prompts::ensure_ai_history(&mut tx, self.user.id, conversation).await?;
        let (name, size, sha256): (String, i64, String) = sqlx::query_as(
            "SELECT i.name,i.size,i.sha256 FROM ai_prompt_items i JOIN ai_local_prompts p ON p.id=i.prompt_id
             WHERE p.conversation_id=? AND p.id=? AND p.prompt_text<>'' AND i.id=? AND i.size IS NOT NULL",
        )
        .bind(conversation.to_string())
        .bind(prompt.to_string())
        .bind(file.to_string())
        .fetch_optional(&mut *tx)
        .await?
        .context("This attachment is unavailable")?;
        let dir = self
            .prompt_folder(false)
            .await?
            .context("This attachment is unavailable")?;
        let path = dir.join(copy_name(file));
        let meta = fs::symlink_metadata(&path)
            .await
            .context("This attachment is unavailable")?;
        ensure!(
            !staging::is_link(&meta) && meta.is_file() && meta.len() == size as u64,
            "This attachment is unavailable"
        );
        // ReadOnlyCopy verifies the size and digest again before handing anything to a viewer.
        Ok((
            Attachment {
                id: file,
                name,
                kind: AttachmentKind::File,
                size: size as u64,
                sha256,
            },
            path,
        ))
    }

    pub async fn clear_ai_prompt_items(&self) -> Result<()> {
        self.ensure_open()?;
        sqlx::query("DELETE FROM ai_prompt_items")
            .execute(&self.db)
            .await?;
        self.history_changed();
        self.reclaim_ai_prompt_files()
            .await
            .context("Some AI attachment copies could not be cleared. Close open files and try again.")
    }

    // A crash between writing and commit, or after a delete, may leave an unreferenced copy.
    // Only reclaim our generated filenames. Never traverse subfolders, links or original paths.
    pub(super) async fn reclaim_ai_prompt_files(&self) -> Result<()> {
        let Some(dir) = self.prompt_folder(false).await? else {
            return Ok(());
        };
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let live: HashSet<String> =
            sqlx::query_scalar::<_, String>("SELECT id FROM ai_prompt_items WHERE size IS NOT NULL")
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
        let mut entries = fs::read_dir(&dir).await?;
        let mut failure = None;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            let Some(id) = copy_id(&name) else {
                continue;
            };
            if live.contains(id) {
                continue;
            }
            match entry.metadata().await {
                Ok(meta) if !staging::is_link(&meta) && meta.is_file() => {
                    if let Err(err) = fs::remove_file(entry.path()).await {
                        failure = Some(err);
                    }
                }
                Ok(_) => {}
                Err(err) => failure = Some(err),
            }
        }
        if let Some(err) = failure {
            return Err(err.into());
        }
        Ok(())
    }
}
