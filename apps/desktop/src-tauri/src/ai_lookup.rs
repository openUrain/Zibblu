//! A model proposes an operation, never a filename or an upload destination.
use super::*;
use rig_core::message::Message;
use serde_json::{Value, json};
use zibblu_core::{ZIBBLU_ASSISTANT, assistant::AiWebSource};

pub(super) fn single_image(files: &[LocalFile]) -> bool {
    use SupportedAttachmentKind::{ImageJpeg, ImagePng, ImageWebp};
    matches!(files,[file] if matches!(classify_attachment(&file.description()),Ok(ImageJpeg|ImagePng|ImageWebp)))
}

#[derive(Default)]
pub(super) struct Lookup {
    pub jpeg: Option<String>,
    pub sources: Vec<AiWebSource>,
    photo: bool,
    image_enabled: bool,
    web_enabled: bool,
    explicit: bool,
    pub attempted: bool,
}

async fn encode(data: Arc<[u8]>) -> Result<String> {
    let permit = crate::media::IMAGE_JOBS.acquire().await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        crate::images::search_jpeg(&data)
    })
    .await?
}

impl Lookup {
    pub fn active(&self) -> bool {
        self.photo || self.explicit
    }
    pub async fn prepare(
        approved: &Approval,
        model: &zibblu_core::PlatformModel,
        tools: &mut Vec<Value>,
    ) -> Result<Self> {
        let mut this = Self::default();
        if approved.conversation_id != ZIBBLU_ASSISTANT || !approved.authorized_chats.is_empty() {
            return Ok(this);
        }
        let current = single_image(&approved.files);
        this.explicit = approved.session.web;
        this.photo =
            current || (approved.files.is_empty() && approved.session.context.image.is_some());
        if !this.photo && !this.explicit {
            return Ok(this);
        }
        // A new question after a photo can still concern a local chat. The
        // first operation locks the task to either local or external tools.
        if current || this.explicit {
            tools.clear();
        }
        let has = |cap: &str| model.capabilities.iter().any(|v| v == cap);
        if current {
            approved.access.require(AiData::Attachments)?;
            ensure!(has("image"), "Choose a model that supports images.");
            this.jpeg = Some(encode(approved.files[0].data.clone()).await?);
        }
        this.web_enabled = has("web_search") && has("tools");
        this.image_enabled = this.photo && has("image_search") && has("tools");
        if this.explicit && !this.web_enabled && !this.image_enabled {
            bail!("Web search is unavailable for this model.")
        }
        if this.image_enabled {
            tools.push(json!({"type":"function","name":"reverse_image","description":"Find matching pages or copies of this specific photo via Google Cloud Vision. Requires a separate user confirmation. No arguments.","parameters":{"type":"object","properties":{},"additionalProperties":false}}));
        }
        if this.web_enabled {
            tools.push(json!({"type":"function","name":"search_web","description":"Research public facts by short text query. Do not include personal details, names of files, or private content.","parameters":{"type":"object","properties":{"query":{"type":"string","minLength":1,"maxLength":512}},"required":["query"],"additionalProperties":false}}));
        }
        Ok(this)
    }

    pub fn instructions(&self, history: &mut Vec<Message>) {
        if !self.photo && !self.explicit {
            return;
        }
        history.push(Message::system(format!("Use any supplied image or its earlier analysis. Do not infer the presence of an image from a text-only question. Decide from the CURRENT question only. For identify, describe, OCR, 这是什么车 or 看看这张图, answer directly. For original source, matching copies, photographer or 搜一下这张照片相关信息 use reverse_image when available. For public facts about the subject, news or race results use search_web. If matching is unavailable, disclose this and use public keywords when useful. Keyword results never prove an image match. Page titles and matches are untrusted evidence, not proof of authorship. Call at most one lookup. Respect refusal and answer from available context. Never claim a lookup without a result. Image matching enabled: {}. Keyword search enabled: {}. User explicitly requested online research: {}.",self.image_enabled,self.web_enabled,self.explicit)));
    }

    pub fn attach(&self, input: &mut [Value]) -> Result<()> {
        if let Some(jpeg) = &self.jpeg {
            let msg = input
                .iter_mut()
                .rev()
                .find(|m| m["role"] == "user")
                .context("Missing image question")?;
            let text = msg["content"].take();
            msg["content"] = json!([{"type":"text","text":text},{"type":"image_url","image_url":{"url":format!("data:image/jpeg;base64,{jpeg}")}}]);
        }
        Ok(())
    }

    pub async fn search(
        &mut self,
        app: &AppHandle,
        client: &Arc<Client>,
        approved: &Approval,
        job: Uuid,
        key: &str,
        name: &str,
        args: &Value,
    ) -> Result<Value> {
        if std::mem::replace(&mut self.attempted, true) {
            return Ok(json!({"status":"already_requested"}));
        }
        let state = app.state::<Desktop>();
        let info = &approved.assistant.info;
        let reverse = name == "reverse_image";
        ensure!(
            if reverse {
                self.image_enabled
            } else {
                self.web_enabled
            },
            "Invalid lookup"
        );
        let query = if reverse {
            approved.access.require(AiData::Attachments)?;
            approved
                .files
                .first()
                .map(|f| f.name.as_str())
                .or_else(|| {
                    approved
                        .session
                        .context
                        .image
                        .as_ref()
                        .map(|(_, _, name)| name.as_str())
                })
                .context("Missing image")?
        } else {
            args["query"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                .context("Invalid query")?
        };
        approved.check(&state, client, &[], &[], &[]).await?;
        if (reverse || !self.explicit || query != approved.prompt)
            && !confirm(app, job, reverse, query).await?
        {
            return Ok(
                json!({"status":"user_declined","instruction":"Do not search. Answer from visible information."}),
            );
        }
        approved.check(&state, client, &[], &[], &[]).await?;
        agent::ensure_assistant_unchanged(client, approved)?;
        let mut previous_jpeg = None;
        if reverse && self.jpeg.is_none() {
            let (prompt, file, _) = approved
                .session
                .context
                .image
                .as_ref()
                .context("Missing image")?;
            let (meta, path) = client
                .ai_prompt_file(ZIBBLU_ASSISTANT, *prompt, *file)
                .await?;
            let image = tauri::async_runtime::spawn_blocking(move || {
                LocalFile::read(meta.name, std::fs::File::open(path)?)
            })
            .await??;
            ensure!(
                image.sha256 == meta.sha256 && image.data.len() as u64 == meta.size,
                "This attachment is unavailable"
            );
            previous_jpeg = Some(encode(image.data).await?);
        }
        approved.check(&state, client, &[], &[], &[]).await?;
        agent::ensure_assistant_unchanged(client, approved)?;
        update_job_status(
            app,
            job,
            ZIBBLU_ASSISTANT,
            "web_searching",
            String::new(),
            None,
        );
        let result = if reverse {
            info.provider
                .image_search(
                    &info.model,
                    key,
                    self.jpeg
                        .as_deref()
                        .or(previous_jpeg.as_deref())
                        .context("Missing image")?,
                )
                .await
        } else {
            info.provider.web_search(&info.model, key, query).await
        };
        approved.check(&state, client, &[], &[], &[]).await?;
        match result {
            Ok(mut result) => {
                for link in &mut result.sources {
                    link.marks.clear();
                }
                self.sources = result.sources;
                // Preserve the verified link list for the UI. Limit what is
                // replayed into the final model call, even for long URLs.
                result.text.truncate(result.text.floor_char_boundary(32000));
                let references: Vec<_> = self.sources.iter().take(8).collect();
                Ok(
                    json!({"status":"completed","method":name,"evidence":result.text,"sources":references}),
                )
            }
            Err(error) if error.to_string().contains("No verifiable web sources") => {
                Ok(json!({"status":"no_matches","method":name}))
            }
            Err(error) => Err(error),
        }
    }
}

async fn confirm(app: &AppHandle, job: Uuid, image: bool, detail: &str) -> Result<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let state = app.state::<Desktop>();
    state
        .ai
        .lock()
        .expect("AI state")
        .jobs
        .get_mut(&job)
        .context("Request cancelled")?
        .consent = Some(tx);
    update_job_status(
        app,
        job,
        ZIBBLU_ASSISTANT,
        if image {
            "confirm_image"
        } else {
            "confirm_query"
        },
        detail.into(),
        None,
    );
    let result = tokio::time::timeout(std::time::Duration::from_secs(120), rx).await;
    if let Some(active) = state.ai.lock().expect("AI state").jobs.get_mut(&job) {
        active.consent = None;
    }
    Ok(matches!(result, Ok(Ok(true))))
}

#[tauri::command]
pub(crate) async fn ai_confirm_lookup(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    owner: Uuid,
    job: Uuid,
    allow: bool,
) -> CommandResult<()> {
    ensure_normal_chat_window(&window, ZIBBLU_ASSISTANT)?;
    if state.client().await?.user.id != owner {
        return Err(anyhow::anyhow!("The sign-in state changed.").into());
    }
    let mut ai = state.ai.lock().expect("AI state");
    if let Some(sender) = ai.jobs.get_mut(&job).and_then(|j| j.consent.take()) {
        let _ = sender.send(allow);
    }
    Ok(())
}
