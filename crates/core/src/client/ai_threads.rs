//! Built-in assistant only. Old, ungrouped rows remain display-only.
use super::{Client, ZIBBLU_ASSISTANT};
use anyhow::{Result, ensure};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

#[derive(Serialize)]
pub struct AssistantThread {
    pub id: Uuid,
    pub title: String,
    pub prompts: Vec<Uuid>,
}

#[derive(Clone, Default, Serialize)]
pub struct PriorTurn {
    #[serde(skip)]
    pub seq: i64,
    pub question: String,
    pub answer: String,
    pub files: Vec<String>,
}

#[derive(Default)]
pub struct ThreadContext {
    pub summary: String,
    pub turns: Vec<PriorTurn>,
    pub epoch: i64,
    pub image: Option<(Uuid, Uuid, String)>,
}

impl Client {
    pub async fn assistant_threads(&self) -> Result<Vec<AssistantThread>> {
        self.ensure_open()?;
        let rows = sqlx::query(
            "SELECT t.seq,t.thread,t.title,t.prompt_id,substr(p.prompt_text,1,36) AS question
            FROM ai_thread_turns t JOIN ai_local_prompts p ON p.id=t.prompt_id
            WHERE p.conversation_id=? ORDER BY t.seq",
        )
        .bind(ZIBBLU_ASSISTANT.to_string())
        .fetch_all(&self.db)
        .await?;
        let mut threads = std::collections::HashMap::new();
        for row in rows {
            let id = Uuid::parse_str(row.try_get("thread")?)?;
            let title: Option<String> = row.try_get("title")?;
            let question: String = row.try_get("question")?;
            let (last, item) = threads.entry(id).or_insert_with(|| {
                (
                    0,
                    AssistantThread {
                        id,
                        title: String::new(),
                        prompts: vec![],
                    },
                )
            });
            if item.title.is_empty() {
                item.title = title.unwrap_or(question);
            }
            item.prompts
                .push(Uuid::parse_str(row.try_get("prompt_id")?)?);
            *last = row.try_get::<i64, _>("seq")?;
        }
        let mut ordered: Vec<_> = threads.into_values().collect();
        ordered.sort_by_key(|(seq, _)| std::cmp::Reverse(*seq));
        Ok(ordered.into_iter().map(|(_, thread)| thread).collect())
    }

    pub async fn edit_assistant_thread(&self, id: Uuid, title: Option<String>) -> Result<()> {
        self.ensure_open()?;
        if let Some(title) = title {
            let title = title.trim();
            ensure!(
                !title.is_empty()
                    && title.chars().count() <= 80
                    && !title.chars().any(char::is_control),
                "Invalid title"
            );
            sqlx::query("UPDATE ai_thread_turns SET title=? WHERE thread=?")
                .bind(title)
                .bind(id.to_string())
                .execute(&self.db)
                .await?;
        } else {
            sqlx::query(
                "DELETE FROM ai_local_prompts WHERE conversation_id=? AND id IN
                (SELECT prompt_id FROM ai_thread_turns WHERE thread=?)",
            )
            .bind(ZIBBLU_ASSISTANT.to_string())
            .bind(id.to_string())
            .execute(&self.db)
            .await?;
            let _ = self.reclaim_ai_prompt_files().await;
        }
        self.history_changed();
        Ok(())
    }

    pub async fn thread_context(
        &self,
        id: Uuid,
        access: &crate::AiAccess,
    ) -> Result<ThreadContext> {
        self.check_ai_access(access).await?;
        let key = id.to_string();
        let mut tx = self.db.begin().await?;
        let epoch =
            sqlx::query_scalar("SELECT coalesce(max(epoch),0) FROM ai_thread_turns WHERE thread=?")
                .bind(&key)
                .fetch_one(&mut *tx)
                .await?;
        let mut context = ThreadContext {
            epoch,
            ..Default::default()
        };
        let rows=sqlx::query("SELECT t.seq,t.summary,p.id,p.prompt_text,CASE WHEN t.replay_answer THEN r.text ELSE '' END AS text
            FROM ai_thread_turns t JOIN ai_local_prompts p ON p.id=t.prompt_id
            JOIN ai_local_replies r ON r.prompt_id=p.id
            WHERE t.thread=? AND t.revision=? AND p.conversation_id=? AND p.prompt_text<>'' AND p.reply_deleted=0
            ORDER BY t.seq DESC LIMIT 41")
            .bind(&key).bind(access.revision[1].to_string()).bind(ZIBBLU_ASSISTANT.to_string())
            .fetch_all(&mut *tx).await?;
        for row in rows {
            if let Some(summary) = row.try_get::<Option<String>, _>("summary")? {
                context.summary = summary;
                break;
            }
            let prompt: &str = row.try_get("id")?;
            let files: Vec<(String, String, bool)> = sqlx::query_as(
                "SELECT id,name,thumbnail IS NOT NULL FROM ai_prompt_items
                WHERE prompt_id=? AND size IS NOT NULL ORDER BY position",
            )
            .bind(prompt)
            .fetch_all(&mut *tx)
            .await?;
            if !files.is_empty() && !access.attachments {
                continue;
            }
            // Newest first. An intervening text reply does not revoke the
            // latest single image. Never infer which of multiple images to use.
            if context.image.is_none()
                && context.turns.iter().all(|t| t.files.is_empty())
                && let [(file, name, true)] = files.as_slice()
            {
                context.image = Some((
                    Uuid::parse_str(prompt)?,
                    Uuid::parse_str(file)?,
                    name.clone(),
                ));
            }
            context.turns.push(PriorTurn {
                seq: row.try_get("seq")?,
                question: row.try_get("prompt_text")?,
                answer: row.try_get("text")?,
                files: files.into_iter().map(|(_, name, _)| name).collect(),
            });
        }
        context.turns.reverse();
        Ok(context)
    }

    pub async fn check_thread(&self, id: Uuid, prompt: Uuid, epoch: i64) -> Result<()> {
        let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_thread_turns WHERE thread=? AND prompt_id=? AND epoch=?)")
            .bind(id.to_string()).bind(prompt.to_string()).bind(epoch).fetch_one(&self.db).await?;
        ensure!(exists, "Assistant history changed. Ask again.");
        Ok(())
    }

    pub async fn save_thread_summary(
        &self,
        id: Uuid,
        seq: i64,
        epoch: i64,
        summary: &str,
    ) -> Result<()> {
        sqlx::query("UPDATE ai_thread_turns SET summary=? WHERE thread=? AND seq=? AND epoch=? AND revision IS NOT NULL")
            .bind(summary).bind(id.to_string()).bind(seq).bind(epoch).execute(&self.db).await?;
        Ok(())
    }
}

#[cfg(all(test, full_client))]
#[tokio::test]
async fn local_threads_survive_restart_and_invalidate_dependents() -> Result<()> {
    use super::{AiLocalPrompt, AiLocalReply, Api};
    use crate::{AiProvider, DeviceSession, User};
    let root = tempfile::tempdir()?;
    let session = DeviceSession {
        user: User {
            id: Uuid::new_v4(),
            handle: "fixture".into(),
        },
        device_id: Uuid::new_v4(),
        cursor: Uuid::new_v4(),
    };
    let open = || {
        Client::open(
            root.path(),
            Api::new("http://127.0.0.1:1").unwrap(),
            DeviceSession {
                user: session.user.clone(),
                device_id: session.device_id,
                cursor: session.cursor,
            },
            false,
        )
    };
    let client = open().await?;
    let access = client.ai_access().await?;
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut prompts = vec![];
    for (i, thread) in [a, a, b].into_iter().enumerate() {
        let id = Uuid::new_v4();
        prompts.push(id);
        let p = AiLocalPrompt {
            id,
            conversation_id: ZIBBLU_ASSISTANT,
            provider: AiProvider::ManagedOpenai,
            prompt_text: format!("question {i}"),
            created_at: i as i64,
        };
        client
            .insert_thread_prompt(&p, &[], &[], Some((thread, 0)))
            .await?;
        let reply = AiLocalReply {
            id: Uuid::new_v4(),
            prompt_id: id,
            conversation_id: p.conversation_id,
            provider: p.provider,
            text: format!("reply {i}"),
            created_at: p.created_at,
            sources: vec![],
            web_sources: vec![],
        };
        assert!(
            client
                .insert_thread_reply(&access, &reply, Some((0, i != 2)))
                .await?
        );
    }
    client.edit_assistant_thread(a, Some("F1".into())).await?;
    drop(client);
    let client = open().await?;
    let access = client.ai_access().await?;
    let threads = client.assistant_threads().await?;
    assert_eq!(threads[1].title, "F1");
    assert_eq!(threads[1].prompts, prompts[..2]);
    let context = client.thread_context(a, &access).await?;
    assert_eq!(context.turns.len(), 2);
    assert_eq!(context.turns[0].answer, "reply 0");
    assert_eq!(client.thread_context(b, &access).await?.turns[0].answer, "");
    client
        .save_thread_summary(a, context.turns[0].seq, 0, "summary")
        .await?;
    assert_eq!(client.thread_context(a, &access).await?.turns.len(), 1);
    client
        .delete_ai_prompt(ZIBBLU_ASSISTANT, prompts[0])
        .await?;
    assert!(client.check_thread(a, prompts[1], 0).await.is_err());
    let cleared = client.thread_context(a, &access).await?;
    assert!(cleared.turns.is_empty() && cleared.summary.is_empty());
    client.edit_assistant_thread(a, None).await?;
    assert_eq!(client.assistant_threads().await?.len(), 1);
    let file_prompt = AiLocalPrompt {
        id: Uuid::new_v4(),
        conversation_id: ZIBBLU_ASSISTANT,
        provider: AiProvider::ManagedOpenai,
        prompt_text: "photo".into(),
        created_at: 10,
    };
    let photo = super::AiPromptUpload {
        name: "car.jpg",
        data: b"fixture",
        sha256: &"a".repeat(64),
        thumbnail: Some("image"),
    };
    client
        .insert_thread_prompt(&file_prompt, &[photo], &[], Some((b, 0)))
        .await?;
    let reply = AiLocalReply {
        id: Uuid::new_v4(),
        prompt_id: file_prompt.id,
        conversation_id: ZIBBLU_ASSISTANT,
        provider: file_prompt.provider,
        text: "car".into(),
        created_at: 11,
        sources: vec![],
        web_sources: vec![],
    };
    client
        .insert_thread_reply(&access, &reply, Some((0, true)))
        .await?;
    let follow_up = AiLocalPrompt {
        id: Uuid::new_v4(),
        prompt_text: "Which team?".into(),
        created_at: 12,
        ..file_prompt.clone()
    };
    client
        .insert_thread_prompt(&follow_up, &[], &[], Some((b, 0)))
        .await?;
    let answer = AiLocalReply {
        id: Uuid::new_v4(),
        prompt_id: follow_up.id,
        text: "Mercedes".into(),
        created_at: 13,
        ..reply
    };
    client
        .insert_thread_reply(&access, &answer, Some((0, true)))
        .await?;
    let before = client.thread_context(b, &access).await?;
    assert_eq!(before.turns.last().unwrap().answer, "Mercedes");
    assert_eq!(before.image.unwrap().0, file_prompt.id);
    client.clear_ai_prompt_items().await?;
    let after = client.thread_context(b, &access).await?;
    assert!(after.image.is_none());
    assert_eq!(after.turns.len(), 1);
    assert_ne!(before.epoch, after.epoch);
    let changed = client
        .change_ai_access(
            access.revision,
            crate::AiData::Attachments,
            !access.attachments,
        )
        .await?;
    assert!(client.thread_context(b, &access).await.is_err());
    assert!(client.thread_context(b, &changed).await?.turns.is_empty());
    Ok(())
}
