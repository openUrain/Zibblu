use crate::{
    AiProvider, Attachment, AttachmentKind, TempFileGuard,
    assistant::{AiFile, AiInputPart, AiMessage, AiSnapshot},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{fs::File, io::Read, path::{Path, PathBuf}, time::Duration};
use serde::Deserialize;
use crate::{PlatformModel,assistant::{gateway, limited_body, provider_client}};

pub const MAX_AI_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_AI_DOC_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_AI_CHUNKS: usize = 8;
const MAX_PLATFORM_MEDIA_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CHUNK_TEXT_BYTES: usize = 160 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("Unsupported file format: {0}")]
    UnsupportedFileFormat(String),
    #[error("当前模型提供商不支持直接读取图片，请换用支持视觉能力的模型")]
    VisionUnsupported,
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

pub enum AuthorizedAiAttachment {
    Cached(PathBuf),
    Temporary {
        path: PathBuf,
        _temp_guard: TempFileGuard,
    },
}

impl AuthorizedAiAttachment {
    pub fn path(&self) -> &Path {
        match self {
            Self::Cached(path) | Self::Temporary { path, .. } => path,
        }
    }

    pub fn is_cached(&self) -> bool {
        matches!(self, Self::Cached(_))
    }
}

impl Drop for AuthorizedAiAttachment {
    fn drop(&mut self) {
        if let Self::Temporary { path, .. } = self {
            let _ = std::fs::remove_file(&*path);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportedAttachmentKind {
    ImageJpeg,
    ImagePng,
    ImageWebp,
    Wav,
    Mp3,
    Pdf,
    Docx,
    Txt,
    Markdown,
    Xlsx,
    Pptx,
    Csv,
}

impl SupportedAttachmentKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::ImageJpeg => "JPEG",
            Self::ImagePng => "PNG",
            Self::ImageWebp => "WebP",
            Self::Wav => "WAV",
            Self::Mp3 => "MP3",
            Self::Pdf => "PDF",
            Self::Docx => "DOCX",
            Self::Txt => "TXT",
            Self::Markdown => "Markdown",
            Self::Xlsx => "XLSX",
            Self::Pptx => "PPTX",
            Self::Csv => "CSV",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::ImageJpeg => "image/jpeg",
            Self::ImagePng => "image/png",
            Self::ImageWebp => "image/webp",
            Self::Wav => "audio/wav",
            Self::Mp3 => "audio/mpeg",
            Self::Pdf => "application/pdf",
            Self::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Self::Txt => "text/plain",
            Self::Markdown => "text/markdown",
            Self::Pptx => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Self::Csv => "text/csv",
        }
    }
}

pub fn classify_attachment(attachment: &Attachment) -> Result<SupportedAttachmentKind, ExtractError> {
    if attachment.kind != AttachmentKind::File {
        return Err(ExtractError::UnsupportedFileFormat(format!(
            "{} (folder)",
            attachment.name
        )));
    }
    let ext = attachment
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => Ok(SupportedAttachmentKind::ImageJpeg),
        "png" => Ok(SupportedAttachmentKind::ImagePng),
        "webp" => Ok(SupportedAttachmentKind::ImageWebp),
        "wav" => Ok(SupportedAttachmentKind::Wav),
        "mp3" => Ok(SupportedAttachmentKind::Mp3),
        "pdf" => Ok(SupportedAttachmentKind::Pdf),
        "docx" => Ok(SupportedAttachmentKind::Docx),
        "txt" | "json" | "jsonl" | "log" | "tsv" | "xml" | "yaml" | "yml" | "rs" | "py" | "js" | "ts" | "toml" | "html" => Ok(SupportedAttachmentKind::Txt),
        "md" | "markdown" => Ok(SupportedAttachmentKind::Markdown),
        "pptx" => Ok(SupportedAttachmentKind::Pptx),
        "xlsx" => Ok(SupportedAttachmentKind::Xlsx),
        "csv" => Ok(SupportedAttachmentKind::Csv),
        _ => Err(ExtractError::UnsupportedFileFormat(attachment.name.clone())),
    }
}

pub fn attachment_type_label(attachment: &Attachment) -> String {
    if attachment.kind == AttachmentKind::Folder {
        return "Folder".into();
    }
    if let Ok(kind) = classify_attachment(attachment) {
        return kind.label().into();
    }
    attachment
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_uppercase())
        .filter(|ext| !ext.is_empty())
        .unwrap_or_else(|| "File".into())
}

pub fn check_supported_attachment(attachment: &Attachment) -> Result<(), ExtractError> {
    let kind = classify_attachment(attachment)?;
    match kind {
        SupportedAttachmentKind::ImageJpeg
        | SupportedAttachmentKind::ImagePng
        | SupportedAttachmentKind::ImageWebp => {
            if attachment.size > MAX_AI_IMAGE_BYTES {
                return Err(ExtractError::Other(anyhow::anyhow!(
                    "Image '{}' exceeds the 16 MiB limit for AI requests",
                    attachment.name
                )));
            }
        }
        _ => {
            if attachment.size > MAX_AI_DOC_BYTES {
                return Err(ExtractError::Other(anyhow::anyhow!(
                    "File '{}' exceeds the 32 MiB extraction limit",
                    attachment.name
                )));
            }
        }
    }
    Ok(())
}

pub fn check_supported_attachment_for_provider(
    attachment: &Attachment,
    provider: AiProvider,
) -> Result<(), ExtractError> {
    check_supported_attachment(attachment)?;
    let kind = classify_attachment(attachment)?;
    let audio = matches!(kind, SupportedAttachmentKind::Mp3 | SupportedAttachmentKind::Wav);
    if audio && !provider.is_managed() {
        return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone()));
    }
    if provider.is_managed()
        && (audio || kind.mime().starts_with("image/"))
        && attachment.size > MAX_PLATFORM_MEDIA_BYTES {
        return Err(ExtractError::Other(anyhow::anyhow!("openUrain AI accepts images and audio up to 8 MiB.")));
    }
    if matches!(
        kind,
        SupportedAttachmentKind::ImageJpeg
            | SupportedAttachmentKind::ImagePng
            | SupportedAttachmentKind::ImageWebp
    ) && !provider.supports_image_input()
    {
        return Err(ExtractError::VisionUnsupported);
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum ExtractedAttachment {
    Image {
        name: String,
        image_url: String,
    },
    Audio {
        format: String,
        data: String,
    },
    Document {
        name: String,
        kind: SupportedAttachmentKind,
        bytes: Vec<u8>,
    },
    Coverage { name: String, note: String },
    NativePdf {
        name: String,
        file_data: String,
    },
    TextChunks {
        name: String,
        chunks: Vec<String>,
    },
}

#[derive(Clone, Debug)]
pub struct ChunkedAiRequests {
    pub warnings: Vec<String>,
    pub requests: Vec<Vec<AiInputPart>>,
}

pub fn extract_attachment(
    path: &Path,
    attachment: &Attachment,
    provider: AiProvider,
) -> Result<ExtractedAttachment, ExtractError> {
    check_supported_attachment_for_provider(attachment, provider)?;

    let file = File::open(path).with_context(|| format!("Could not open '{}'", attachment.name))?;
    let meta = file
        .metadata()
        .with_context(|| format!("Could not inspect '{}'", attachment.name))?;
    if !meta.is_file() {
        return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone()));
    }

    extract_open_file(file, attachment, provider)
}

pub fn extract_open_file(
    file: impl Read,
    attachment: &Attachment,
    provider: AiProvider,
) -> Result<ExtractedAttachment, ExtractError> {
    check_supported_attachment_for_provider(attachment, provider)?;
    let kind = classify_attachment(attachment)?;
    match kind {
        SupportedAttachmentKind::Wav | SupportedAttachmentKind::Mp3 => {
            let bytes = read_bounded(file, MAX_PLATFORM_MEDIA_BYTES, &attachment.name)?;
            let format = match kind {
                SupportedAttachmentKind::Wav if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") => "wav",
                SupportedAttachmentKind::Mp3 if bytes.starts_with(b"ID3")
                    || matches!(bytes.get(..2), Some([0xff, 0xfb | 0xf3 | 0xf2])) => "mp3",
                _ => return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone())),
            };
            Ok(ExtractedAttachment::Audio { format: format.to_owned(), data: STANDARD.encode(&bytes) })
        }
        SupportedAttachmentKind::ImageJpeg
        | SupportedAttachmentKind::ImagePng
        | SupportedAttachmentKind::ImageWebp => {
            let max = if provider.is_managed() { MAX_PLATFORM_MEDIA_BYTES } else { MAX_AI_IMAGE_BYTES };
            let bytes = read_bounded(file, max, &attachment.name)?;
            validate_image_magic(kind, &bytes, &attachment.name)?;
            let mime = kind.mime();
            Ok(ExtractedAttachment::Image {
                name: attachment.name.clone(),
                image_url: format!("data:{mime};base64,{}", STANDARD.encode(&bytes)),
            })
        }
        SupportedAttachmentKind::Txt
        | SupportedAttachmentKind::Markdown
        | SupportedAttachmentKind::Csv => {
            let bytes = read_bounded(file, MAX_AI_DOC_BYTES, &attachment.name)?;
            if bytes.contains(&0) {
                return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone()));
            }
            let text = String::from_utf8(bytes).map_err(|_| {
                ExtractError::Other(anyhow::anyhow!(
                    "File '{}' is not valid UTF-8 text",
                    attachment.name
                ))
            })?;
            let chunks = split_text_chunks(&text, MAX_CHUNK_TEXT_BYTES)?;
            Ok(ExtractedAttachment::TextChunks {
                name: attachment.name.clone(),
                chunks,
            })
        }
        SupportedAttachmentKind::Docx | SupportedAttachmentKind::Pptx | SupportedAttachmentKind::Xlsx | SupportedAttachmentKind::Pdf => {
            let bytes = read_bounded(file, MAX_AI_DOC_BYTES, &attachment.name)?;
            let magic = if kind == SupportedAttachmentKind::Pdf { b"%PDF-".as_slice() } else { b"PK\x03\x04" };
            if provider.is_managed() && !bytes.starts_with(magic) {
                let reason = if bytes.starts_with(b"\xd0\xcf\x11\xe0") {
                    "受保护或旧版 Office 文件，请另存为未加密的新版格式"
                } else { "文件损坏或格式不符" };
                return Ok(ExtractedAttachment::Coverage { name:attachment.name.clone(), note:reason.into() });
            }
            if !provider.is_managed() {
                return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone()));
            }
            Ok(ExtractedAttachment::Document {name:attachment.name.clone(),kind,bytes})
        }
    }
}

#[derive(Deserialize)]
struct Pages {
    #[serde(default)]
    warnings: Vec<String>,
    sections: Vec<String>,
    images: Vec<RenderedPage>,
}

#[derive(Deserialize)]
struct RenderedPage {page:u32, data:String}

// Keep the locations, but include each omission only once in the answer and each request.
fn coverage_note(warnings: &[String]) -> String {
    let mut groups = std::collections::BTreeMap::<(&str, &str), Vec<u32>>::new();
    for warning in warnings {
        let location = ["§", "PDF p.", "幻灯片 "].into_iter().find_map(|prefix| {
            let (number, reason) = warning.strip_prefix(prefix)?.split_once(' ')?;
            Some((prefix, number.parse::<u32>().ok()?, reason))
        });
        if let Some((prefix, number, reason)) = location {
            groups.entry((prefix, reason)).or_default().push(number);
        } else {
            groups.entry(("", warning)).or_default();
        }
    }
    groups.into_iter().map(|((prefix, reason), mut positions)| {
        if positions.is_empty() {
            return reason.to_owned();
        }
        positions.sort_unstable();
        positions.dedup();
        let ranges = positions.chunk_by(|a, b| b - a == 1).map(|run| {
            if run.len() == 1 { run[0].to_string() }
            else { format!("{}–{}", run[0], run[run.len() - 1]) }
        }).collect::<Vec<_>>();
        format!("{prefix}{} {reason}", ranges.join("、"))
    }).collect::<Vec<_>>().join("；")
}

impl Pages {
    fn parts(self, name:String) -> Result<Vec<ExtractedAttachment>> {
        let mut parts = Vec::new();
        ensure!(self.warnings.len() <= 257 && self.warnings.iter().all(|w| w.len() <= 1024),
            "The document exceeds the processing limits.");
        if self.sections.iter().any(|s| !s.trim().is_empty()) {
            // A single packing pass in plan_requests accounts for JSON, media and model limits.
            let chunks = vec![self.sections.join("\n\n")];
            parts.push(ExtractedAttachment::TextChunks { name:name.clone(), chunks });
        }
        ensure!(self.images.len() <= 8, "The document exceeds the processing limits.");
        for image in self.images {
            ensure!((1..=512).contains(&image.page) && image.data.starts_with("iVBORw0KGgo"),
                "This document cannot be opened.");
            parts.push(ExtractedAttachment::Image {
                name:if name.to_ascii_lowercase().ends_with(".docx") {
                    format!("{name} [image {}]",image.page)
                } else if name.to_ascii_lowercase().ends_with(".pptx") {
                    format!("{name} [slide {}]",image.page)
                } else {format!("{name} [page {}]",image.page)},
                image_url:format!("data:image/png;base64,{}",image.data),
            });
        }
        ensure!(!parts.is_empty(), "No readable content was found in the document.");
        if !self.warnings.is_empty() {
            parts.push(ExtractedAttachment::Coverage { name, note: coverage_note(&self.warnings) });
        }
        Ok(parts)
    }
}

impl ExtractedAttachment {
    // Call only after the same scope and source recheck used for model dispatch.
    pub async fn resolve(self, model:&PlatformModel, key:&str) -> Result<Vec<Self>> {
        let Self::Document{name,kind,bytes} = self else {return Ok(vec![self])};
        let size = model.max_attachment_bytes.unwrap_or(MAX_PLATFORM_MEDIA_BYTES).min(MAX_PLATFORM_MEDIA_BYTES);
        if kind == SupportedAttachmentKind::Pdf && bytes.len() as u64 <= size
            && model.capabilities.iter().any(|s|s == "document") {
            return Ok(vec![Self::NativePdf{name,file_data:format!("data:application/pdf;base64,{}",STANDARD.encode(bytes))}]);
        }
        let format = match kind {
            SupportedAttachmentKind::Pdf => "pdf",
            SupportedAttachmentKind::Xlsx => "xlsx",
            SupportedAttachmentKind::Pptx => "pptx",
            SupportedAttachmentKind::Docx => "docx",
            _ => bail!("This document cannot be opened."),
        };
        let base = reqwest::Url::parse(AiProvider::MANAGED_BASE)?;
        gateway::validate(&base,key)?;
        ensure!(!model.id.is_empty() && model.id.len() <= 48 &&
            model.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b,b'-'|b'_')),
            "This model is no longer available. Refresh the model list.");
        let url = base.join(&format!("documents/{format}/{}",model.id))?;
        let response = provider_client(Duration::from_secs(120))?.post(url)
            .bearer_auth(key).header("Content-Type", "application/octet-stream")
            .header("X-Zibblu-Coverage", "1")
            .timeout(Duration::from_secs(60)).body(bytes).send().await
            .map_err(|_|anyhow::anyhow!("Could not reach openUrain AI"))?;
        let status = response.status();
        let payload = match limited_body(response, 8 * 1024 * 1024).await {
            Ok(bytes) => bytes,
            Err(err) => {
                // Only known, file-local failures may leave other attachments usable.
                // A lost grant, a transport failure or an unknown response stops the job.
                let reason = match err.to_string().as_str() {
                    "This document requires a vision model." => "需要支持视觉的模型或 OCR",
                    "No readable content was found in the document." => "没有可读取的内容",
                    "The document exceeds the processing limits." => "超出文档处理上限",
                    "This document cannot be opened." => "文件损坏或格式不符",
                    "This document is protected." => "文件受保护，请先解除保护",
                    "This document contains unsupported content." => "包含不支持的内容或服务版本不兼容",
                    _ if status.as_u16() == 404 && err.to_string() == "openUrain AI is unavailable." =>
                        bail!("Document reading is unavailable on this server version."),
                    _ => return Err(err),
                };
                return Ok(vec![Self::Coverage { name, note: reason.into() }]);
            }
        };
        let pages: Pages = serde_json::from_slice(&payload)
            .context("Document reading is unavailable on this server version.")?;
        pages.parts(name)
    }
}

#[cfg(test)]
fn build_chunked_requests(
    prompt: &str,
    messages: &[AiMessage],
    local_files: &[AiFile],
    extracted: &[ExtractedAttachment],
) -> Result<ChunkedAiRequests> {
    plan_requests(None, prompt, messages, local_files, extracted)
}

pub fn plan_requests(
    model: Option<&PlatformModel>,
    prompt: &str,
    messages: &[AiMessage],
    local_files: &[AiFile],
    extracted: &[ExtractedAttachment],
) -> Result<ChunkedAiRequests> {
    let mut warnings = Vec::new();
    let mut docs = Vec::new();
    let mut media = Vec::new();
    for item in extracted {
        match item {
            ExtractedAttachment::Document { .. } => bail!("This document cannot be opened."),
            ExtractedAttachment::Coverage { name, note } => {
                warnings.push(format!("{name} · {note}"));
            }
            ExtractedAttachment::Image { name, image_url } => {
                media.push(vec![
                    AiInputPart::InputText { text: serde_json::json!({"image":name}).to_string() },
                    AiInputPart::InputImage { image_url: image_url.clone() },
                ]);
            }
            ExtractedAttachment::Audio { format, data } => media.push(vec![
                AiInputPart::InputAudio { format: format.clone(), data: data.clone() },
            ]),
            ExtractedAttachment::NativePdf { name, file_data } => media.push(vec![
                AiInputPart::InputFile { filename: name.clone(), file_data: file_data.clone() },
            ]),
            ExtractedAttachment::TextChunks { name, chunks } => docs.push((name, chunks)),
        }
    }
    if docs.is_empty() && media.is_empty() && local_files.is_empty() && messages.is_empty()
        && !warnings.is_empty() {
        return Ok(ChunkedAiRequests { requests: Vec::new(), warnings });
    }

    let budget = model.filter(|m| m.context > 0)
        .map(|m| m.context.saturating_sub(m.max_output.min(4096)).saturating_sub(512) as usize)
        .unwrap_or(256 * 1024).min(256 * 1024);
    let mut base = AiSnapshot {
        prompt: prompt.to_owned(),
        messages: messages.to_vec(),
        files: local_files.to_vec(),
    };
    if !warnings.is_empty() {
        base.files.push(AiFile { name: "读取范围".into(), text: warnings.join("\n") });
    }
    let initial_warnings = warnings.len();
    let overhead = base.encode()?.len();
    let available = budget.saturating_sub(overhead + 512);
    ensure!(docs.is_empty() || available >= 128, "Choose fewer messages or files. AI context is limited to 256 KiB.");
    let mut requests = Vec::new();
    let mut used = 0;
    let initial = base.files.len();
    let mut truncated = false;
    // Preserve section references across context splits and avoid re-sending media.
    'files: for (name, chunks) in docs {
        for (idx, chunk) in chunks.iter().enumerate() {
            let mut rest = chunk.as_str();
            while !rest.is_empty() {
                let mut end = rest.len().min(available);
                let label = if chunks.len() == 1 { name.clone() } else {
                    format!("{name} (chunk {}/{})", idx + 1, chunks.len())
                };
                let segment = loop {
                    while !rest.is_char_boundary(end) { end -= 1; }
                    ensure!(end > 0, "The document exceeds the processing limits.");
                    if end < rest.len() {
                        if let Some(boundary) = rest[..end].rfind("\n\n[")
                            && boundary > end / 2 {
                            end = boundary + 2;
                        }
                    }
                    let offset = chunk.len()-rest.len();
                    let prefix = &chunk[..offset];
                    let reference = if offset > 0 && !rest.starts_with('[') {
                        let start = prefix.rfind("\n\n[").map_or(0,|pos|pos+2);
                        prefix[start..].lines().next().and_then(|line| {
                            let tag = line.get(..=line.find(']')?)?;
                            (tag.len() <= 256 && tag.starts_with('[')).then_some(tag)
                        })
                    } else { None };
                    let text = match reference {
                        Some(tag) => format!("{tag}\n{}", &rest[..end]),
                        None => rest[..end].to_owned(),
                    };
                    let file = AiFile { name: label.clone(), text };
                    let size = serde_json::to_vec(&file)?.len() + 1;
                    if size <= available { break (file, size); }
                    end /= 2;
                };
                if used + segment.1 > available {
                    if requests.len() == MAX_AI_CHUNKS - 1 {
                        warnings.push(format!("达到分块上限，{label} 及后续内容未完整读取"));
                        truncated = true;
                        break 'files;
                    }
                    requests.push(vec![AiInputPart::InputText { text: base.encode()? }]);
                    base.files.truncate(initial);
                    used = 0;
                }
                used += segment.1;
                base.files.push(segment.0);
                rest = &rest[end..];
            }
        }
    }
    requests.push(vec![AiInputPart::InputText { text: base.encode()? }]);
    base.files.truncate(initial);
    let mut batch = 0;
    let mut bytes = serde_json::to_vec(&requests[batch])?.len();
    for (index, group) in media.into_iter().enumerate() {
        let size = serde_json::to_vec(&group)?.len();
        while requests[batch].len() + group.len() > 24 || bytes + size + 2048 > 12 * 1024 * 1024 {
            if batch + 1 == MAX_AI_CHUNKS {
                let name = match &group[0] {
                    AiInputPart::InputFile {filename, ..} => filename.clone(),
                    AiInputPart::InputText {text} => serde_json::from_str::<serde_json::Value>(text)?
                        ["image"].as_str().unwrap_or("图片").to_owned(),
                    _ => "音频".to_owned(),
                };
                warnings.push(format!("达到分块上限，第 {} 项媒体 {name} 及后续媒体未发送",index+1));
                truncated = true;
                break;
            }
            batch += 1;
            if batch == requests.len() {
                requests.push(vec![AiInputPart::InputText { text: base.encode()? }]);
                ensure!(size + 2048 + base.encode()?.len() < 12 * 1024 * 1024,
                    "The selection exceeds the openUrain AI request limit. Select fewer attachments.");
            }
            bytes = serde_json::to_vec(&requests[batch])?.len();
        }
        if requests[batch].len() + group.len() > 24 || bytes + size + 2048 > 12 * 1024 * 1024 {
            break;
        }
        bytes += size;
        requests[batch].extend(group);
    }
    if truncated || requests.len() > 1 {
        let count = requests.len();
        for (i, request) in requests.iter_mut().enumerate() {
            if let AiInputPart::InputText {text} = &mut request[0] {
                let mut snapshot: serde_json::Value = serde_json::from_str(text)?;
                // The snapshot already carries parser warnings. Include gaps discovered
                // during packing in every independent analysis request as well.
                snapshot["coverage"] = serde_json::json!({
                    "part":i+1, "parts":count, "truncated":truncated,
                    "omitted":&warnings[initial_warnings..],
                });
                *text = snapshot.to_string();
                ensure!(text.len() <= budget, "Choose fewer messages or files. AI context is limited to 256 KiB.");
            }
        }
    }
    if let Some(model) = model {
        model.check_chunks(&requests)?;
    }
    Ok(ChunkedAiRequests {requests, warnings})
}

fn read_bounded(file: impl Read, max_bytes: u64, name: &str) -> Result<Vec<u8>, ExtractError> {
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("Could not read '{name}'"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(ExtractError::Other(anyhow::anyhow!(
            "File '{name}' exceeds size limit"
        )));
    }
    Ok(bytes)
}

fn validate_image_magic(
    kind: SupportedAttachmentKind,
    bytes: &[u8],
    name: &str,
) -> Result<(), ExtractError> {
    let valid = match kind {
        SupportedAttachmentKind::ImageJpeg => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        SupportedAttachmentKind::ImagePng => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        SupportedAttachmentKind::ImageWebp => {
            bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
        }
        _ => false,
    };
    if !valid {
        return Err(ExtractError::UnsupportedFileFormat(name.to_owned()));
    }
    Ok(())
}

fn split_text_chunks(text: &str, max_bytes: usize) -> Result<Vec<String>, ExtractError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(vec![String::new()]);
    }
    if trimmed.len() <= max_bytes {
        return Ok(vec![trimmed.to_owned()]);
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in trimmed.split_inclusive('\n') {
        if line.len() > max_bytes {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let mut rest = line;
            while !rest.is_empty() {
                let mut end = rest.len().min(max_bytes);
                while end > 0 && !rest.is_char_boundary(end) {
                    end -= 1;
                }
                if end == 0 {
                    break;
                }
                chunks.push(rest[..end].to_owned());
                rest = &rest[end..];
            }
            continue;
        }
        if current.len() + line.len() > max_bytes && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.len() > MAX_AI_CHUNKS {
        return Err(ExtractError::Other(anyhow::anyhow!(
            "File exceeds the maximum of {MAX_AI_CHUNKS} sequential AI chunks"
        )));
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn fixture_attachment(name: &str, size: u64) -> Attachment {
        Attachment {
            id: Uuid::new_v4(),
            name: name.into(),
            kind: AttachmentKind::File,
            size,
            sha256: "a".repeat(64),
        }
    }

    #[test]
    fn reviewed_audio_is_bounded_and_platform_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for (name, bytes, expected) in [
            ("item.wav", b"RIFF\x00\x00\x00\x00WAVE".as_slice(), "wav"),
            ("item.mp3", b"ID3audio".as_slice(), "mp3"),
        ] {
            let file = fixture_attachment(name, bytes.len() as u64);
            let path = dir.path().join(name);
            std::fs::write(&path, bytes)?;
            let extracted = extract_attachment(&path, &file, AiProvider::ManagedGemini)?;
            let requests = build_chunked_requests("question", &[], &[], &[extracted])?;
            assert!(matches!(&requests.requests[0][1], AiInputPart::InputAudio { format,data }
                if format == expected && STANDARD.decode(data).unwrap() == bytes));
            assert!(extract_attachment(&path, &file, AiProvider::OpenAi).is_err());
            std::fs::write(&path, b"\x89PNG\r\n\x1a\n")?;
            assert!(extract_attachment(&path, &file, AiProvider::ManagedGemini).is_err());
            let too_big = fixture_attachment(name, MAX_PLATFORM_MEDIA_BYTES + 1);
            assert!(check_supported_attachment_for_provider(&too_big,AiProvider::ManagedGemini).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_unsupported_formats_and_magic_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["archive.zip", "tool.exe", "native.dll", "unknown.bin"] {
            let path = dir.path().join(bad);
            std::fs::write(&path, b"MZ\x90\x00").unwrap();
            let err = extract_attachment(&path, &fixture_attachment(bad, 4), AiProvider::OpenAi)
                .unwrap_err();
            assert!(
                matches!(err, ExtractError::UnsupportedFileFormat(_)),
                "expected UnsupportedFileFormat for {bad}, got {err:?}"
            );
        }

        // Disguised EXE renamed as .png must be rejected by magic bytes check.
        let fake_png = dir.path().join("fake.png");
        std::fs::write(&fake_png, b"MZ\x90\x00not-a-png").unwrap();
        let err = extract_attachment(
            &fake_png,
            &fixture_attachment("fake.png", 13),
            AiProvider::OpenAi,
        )
        .unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedFileFormat(_)));
    }

    #[test]
    fn extracts_images_for_vision_providers() -> Result<()> {
        let dir = tempfile::tempdir()?;

        // PNG succeeds for vision providers and fails explicitly for non-vision providers.
        let png_path = dir.path().join("pic.png");
        let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        std::fs::write(&png_path, png_bytes)?;
        let extracted = extract_attachment(
            &png_path,
            &fixture_attachment("pic.png", png_bytes.len() as u64),
            AiProvider::OpenAi,
        )?;
        match extracted {
            ExtractedAttachment::Image { image_url, .. } => {
                assert!(image_url.starts_with("data:image/png;base64,"));
            }
            other => panic!("expected Image, got {other:?}"),
        }
        let vision_err = extract_attachment(
            &png_path,
            &fixture_attachment("pic.png", png_bytes.len() as u64),
            AiProvider::DeepSeek,
        )
        .unwrap_err();
        assert!(matches!(vision_err, ExtractError::VisionUnsupported));

        Ok(())
    }

    #[tokio::test]
    async fn pdf_routing_depends_on_catalog_and_size_not_family() -> Result<()> {
        let mut model: PlatformModel = serde_json::from_value(serde_json::json!({
            "id":"model","family":"openai","name":"test","max_output":4096,"capabilities":["image"]
        }))?;
        let file = extract_open_file(b"%PDF-test".as_slice(),&fixture_attachment("a.pdf",9),AiProvider::ManagedOpenai)?;
        assert!(build_chunked_requests("test",&[],&[],std::slice::from_ref(&file)).is_err());
        // Without a valid session no fallback bytes may leave the device.
        assert!(file.clone().resolve(&model,"").await.is_err());
        model.capabilities.push("document".into());
        assert!(matches!(file.clone().resolve(&model,"").await?[0],ExtractedAttachment::NativePdf{..}));
        model.max_attachment_bytes = Some(8);
        assert!(file.resolve(&model,"").await.is_err());
        let pages = Pages { warnings:vec![], sections: vec!["[Page 1] 中文".into(), "".into(), "[Page 3] OK".into()],
            images:vec![RenderedPage{page:2,data:"iVBORw0KGgo=".into()}]};
        let parts = pages.parts("a.pdf".into())?;
        let requests = build_chunked_requests("read",&[],&[],&parts)?.requests;
        let body = serde_json::to_string(&requests)?;
        assert!(body.contains("[Page 1] 中文") && body.contains("[page 2]") && body.contains("[Page 3] OK"));
        assert_eq!(body.matches("data:image/png").count(),1);
        assert!(Pages{warnings:vec![],sections:vec!["".into()],images:vec![]}.parts("blank.pdf".into()).is_err());
        Ok(())
    }
    #[test]
    fn coverage_survives_extraction_and_request_packing() -> Result<()> {
        let pages: Pages = serde_json::from_value(serde_json::json!({
            "sections":["[PDF p.2] evidence"],"images":[],"warnings":["PDF p.4 图像未读取"]
        }))?;
        let parts = pages.parts("invoice.pdf".into())?;
        let request = build_chunked_requests("read", &[], &[], &parts)?;
        let body = serde_json::to_string(&request.requests)?;
        assert!(body.contains("PDF p.2") && body.contains("PDF p.4"));
        Ok(())
    }

    #[test]
    fn repeated_omissions_keep_locations_once_in_model_and_user_notes() -> Result<()> {
        let scans = [6, 1, 3, 2, 1].map(|n| format!("PDF p.{n} 图像未读取"));
        assert_eq!(coverage_note(&scans), "PDF p.1–3、6 图像未读取");
        let pages: Pages = serde_json::from_value(serde_json::json!({
            "sections":["[§1] 正文"], "images":[], "warnings":[
                "§4 图形未读取", "§14 图形未读取", "§4 图形未读取", "§230 图形未读取",
                "§14 裁剪图片未读取", "脚注未读取", "脚注未读取", "§A 其他说明"
            ]
        }))?;
        let parts = pages.parts("plan.docx".into())?;
        let plan = build_chunked_requests("read", &[], &[], &parts)?;
        let input = serde_json::to_string(&plan.requests)?;
        assert_eq!(plan.warnings.len(), 1);
        for note in [&input, &plan.warnings[0]] {
            assert!(note.contains("§4、14、230 图形未读取"));
            assert_eq!(note.matches("图形未读取").count(), 1);
            assert_eq!(note.matches("脚注未读取").count(), 1);
            assert!(note.contains("§14 裁剪图片未读取") && note.contains("§A 其他说明"));
        }
        Ok(())
    }

    #[test]
    fn mixed_files_and_coverage_limits_do_not_trigger_blind_retries() -> Result<()> {
        let model: PlatformModel = serde_json::from_value(serde_json::json!({
            "id":"m","family":"openai","name":"text","context":4096,"max_output":1024,"capabilities":[]
        }))?;
        let missing = ExtractedAttachment::Coverage { name:"bad.xlsx".into(), note:"文件受保护".into() };
        let empty=plan_requests(Some(&model),"read",&[],&[],std::slice::from_ref(&missing))?;
        assert!(empty.requests.is_empty());
        let input = ExtractedAttachment::TextChunks {
            name:"one.pptx".into(),
            chunks:vec![format!("[幻灯片 3] {}","数据".repeat(5000))],
        };
        let plan = plan_requests(Some(&model),"read",&[],&[],&[missing,input])?;
        assert_eq!(plan.requests.len(),MAX_AI_CHUNKS);
        assert_eq!(plan.warnings.len(),2);
        for request in plan.requests {
            let body = serde_json::to_string(&request)?;
            assert!(body.contains("达到分块上限"));
            assert!(body.contains("bad.xlsx") && body.contains("幻灯片 3") && body.contains("truncated"));
        }
        Ok(())
    }

    #[test]
    fn media_budget_reports_first_skipped_image_in_each_request() -> Result<()> {
        let images = (1..=90).map(|n| ExtractedAttachment::Image {
            name: format!("slides.pptx #{n}"),
            image_url: "data:image/png;base64,AAAA".into(),
        }).collect::<Vec<_>>();
        let plan = build_chunked_requests("read",&[],&[],&images)?;
        assert_eq!(plan.requests.len(), MAX_AI_CHUNKS);
        for request in plan.requests {
            let AiInputPart::InputText {text}=&request[0] else {panic!()};
            assert!(text.contains("slides.pptx #89") && text.contains("未发送"));
        }
        Ok(())
    }

}
