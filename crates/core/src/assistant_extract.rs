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
        SupportedAttachmentKind::Docx | SupportedAttachmentKind::Xlsx | SupportedAttachmentKind::Pdf => {
            let bytes = read_bounded(file, MAX_AI_DOC_BYTES, &attachment.name)?;
            let magic = if kind == SupportedAttachmentKind::Pdf { b"%PDF-".as_slice() } else { b"PK\x03\x04" };
            if !provider.is_managed() || !bytes.starts_with(magic) {
                return Err(ExtractError::UnsupportedFileFormat(attachment.name.clone()));
            }
            Ok(ExtractedAttachment::Document {name:attachment.name.clone(),kind,bytes})
        }
    }
}

#[derive(Deserialize)]
struct Pages {
    sections: Vec<String>,
    images: Vec<RenderedPage>,
}

#[derive(Deserialize)]
struct RenderedPage {page:u32, data:String}

impl Pages {
    fn parts(self, name:String) -> Result<Vec<ExtractedAttachment>> {
        let mut parts = Vec::new();
        if self.sections.iter().any(|s| !s.trim().is_empty()) {
            let chunks = pack_sections_into_chunks(&self.sections, MAX_CHUNK_TEXT_BYTES)?;
            parts.push(ExtractedAttachment::TextChunks { name:name.clone(), chunks });
        }
        ensure!(self.images.len() <= 8, "The document exceeds the processing limits.");
        for image in self.images {
            ensure!((1..=512).contains(&image.page) && image.data.starts_with("iVBORw0KGgo"),
                "This document cannot be opened.");
            parts.push(ExtractedAttachment::Image {
                name:format!("{name} [page {}]",image.page),
                image_url:format!("data:image/png;base64,{}",image.data),
            });
        }
        ensure!(!parts.is_empty(), "No readable content was found in the document.");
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
            .timeout(Duration::from_secs(60)).body(bytes).send().await
            .map_err(|_|anyhow::anyhow!("Could not reach openUrain AI"))?;
        let payload = limited_body(response,8 * 1024 * 1024).await?;
        let pages:Pages = serde_json::from_slice(&payload).context("This document cannot be opened.")?;
        pages.parts(name)
    }
}

pub fn build_chunked_requests(
    prompt: &str,
    messages: &[AiMessage],
    local_files: &[AiFile],
    extracted: &[ExtractedAttachment],
) -> Result<ChunkedAiRequests> {
    let mut text_docs: Vec<(String, Vec<String>)> = Vec::new();
    let mut media_parts: Vec<AiInputPart> = Vec::new();
    for item in extracted {
        match item {
            ExtractedAttachment::Document { .. } => bail!("This document cannot be opened."),
            ExtractedAttachment::Image { name, image_url } => {
                media_parts.push(AiInputPart::InputText {text:serde_json::to_string(&serde_json::json!({"image":name}))?});
                media_parts.push(AiInputPart::InputImage {
                    image_url: image_url.clone(),
                });
            }
            ExtractedAttachment::Audio { format, data } => {
                media_parts.push(AiInputPart::InputAudio { format: format.clone(), data: data.clone() });
            }
            ExtractedAttachment::NativePdf { name, file_data } => {
                media_parts.push(AiInputPart::InputFile {
                    filename: name.clone(),
                    file_data: file_data.clone(),
                });
            }
            ExtractedAttachment::TextChunks { name, chunks } => {
                text_docs.push((name.clone(), chunks.clone()));
            }
        }
    }

    if text_docs.is_empty() {
        let input = AiSnapshot {
            prompt: prompt.to_owned(),
            messages: messages.to_vec(),
            files: local_files.to_vec(),
        }
        .encode()?;
        let mut parts = vec![AiInputPart::InputText { text: input }];
        parts.extend(media_parts);
        return Ok(ChunkedAiRequests {
            requests: vec![parts],
        });
    }

    // Try packing all extracted document text into a single snapshot first.
    let single_files: Vec<AiFile> = local_files
        .iter()
        .cloned()
        .chain(text_docs.iter().map(|(name, chunks)| AiFile {
            name: name.clone(),
            text: chunks.join("\n\n"),
        }))
        .collect();
    if let Ok(input) = (AiSnapshot {
        prompt: prompt.to_owned(),
        messages: messages.to_vec(),
        files: single_files,
    })
    .encode()
    {
        let mut parts = vec![AiInputPart::InputText { text: input }];
        parts.extend(media_parts);
        return Ok(ChunkedAiRequests {
            requests: vec![parts],
        });
    }

    // Otherwise distribute extracted document chunks sequentially, bounded by MAX_AI_CHUNKS.
    let mut segments: Vec<AiFile> = Vec::new();
    for (name, chunks) in text_docs {
        let total = chunks.len();
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let label = if total > 1 {
                format!("{name} (chunk {}/{})", idx + 1, total)
            } else {
                name.clone()
            };
            segments.push(AiFile {
                name: label,
                text: chunk,
            });
        }
    }

    let mut requests: Vec<Vec<AiInputPart>> = Vec::new();
    let mut current_batch: Vec<AiFile> = Vec::new();
    for segment in segments {
        let mut candidate: Vec<AiFile> = if requests.is_empty() {
            local_files.to_vec()
        } else {
            Vec::new()
        };
        candidate.extend(current_batch.iter().cloned());
        candidate.push(segment.clone());

        let snapshot = AiSnapshot {
            prompt: prompt.to_owned(),
            messages: messages.to_vec(),
            files: candidate,
        };
        if snapshot.encode().is_ok() {
            current_batch.push(segment);
            continue;
        }

        if current_batch.is_empty() {
            bail!(
                "Extracted content from '{}' exceeds the per-request limit even after splitting.",
                segment.name
            );
        }
        let mut flush_files = if requests.is_empty() {
            local_files.to_vec()
        } else {
            Vec::new()
        };
        flush_files.extend(std::mem::take(&mut current_batch));
        let input = AiSnapshot {
            prompt: prompt.to_owned(),
            messages: messages.to_vec(),
            files: flush_files,
        }
        .encode()?;
        let mut parts = vec![AiInputPart::InputText { text: input }];
        if requests.is_empty() {
            parts.extend(media_parts.clone());
        }
        requests.push(parts);
        ensure!(
            requests.len() < MAX_AI_CHUNKS,
            "Selected content exceeds the maximum of {MAX_AI_CHUNKS} sequential AI chunks. Choose fewer files or messages."
        );
        current_batch.push(segment);
    }

    if !current_batch.is_empty() {
        let mut flush_files = if requests.is_empty() {
            local_files.to_vec()
        } else {
            Vec::new()
        };
        flush_files.extend(current_batch);
        let input = AiSnapshot {
            prompt: prompt.to_owned(),
            messages: messages.to_vec(),
            files: flush_files,
        }
        .encode()?;
        let mut parts = vec![AiInputPart::InputText { text: input }];
        if requests.is_empty() {
            parts.extend(media_parts);
        }
        requests.push(parts);
    }

    ensure!(
        requests.len() <= MAX_AI_CHUNKS,
        "Selected content exceeds the maximum of {MAX_AI_CHUNKS} sequential AI chunks. Choose fewer files or messages."
    );
    Ok(ChunkedAiRequests { requests })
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

fn pack_sections_into_chunks(
    sections: &[String],
    max_bytes: usize,
) -> Result<Vec<String>, ExtractError> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for section in sections {
        let section = section.trim();
        if section.is_empty() {
            continue;
        }
        if section.len() > max_bytes {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            chunks.extend(split_text_chunks(section, max_bytes)?);
            continue;
        }
        let sep_len = if current.is_empty() { 0 } else { 2 };
        if current.len() + sep_len + section.len() > max_bytes && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(section);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.is_empty() {
        chunks.push(String::new());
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
        let pages = Pages { sections: vec!["[Page 1] 中文".into(), "".into(), "[Page 3] OK".into()],
            images:vec![RenderedPage{page:2,data:"iVBORw0KGgo=".into()}]};
        let parts = pages.parts("a.pdf".into())?;
        let requests = build_chunked_requests("read",&[],&[],&parts)?.requests;
        let body = serde_json::to_string(&requests)?;
        assert!(body.contains("[Page 1] 中文") && body.contains("[page 2]") && body.contains("[Page 3] OK"));
        assert_eq!(body.matches("data:image/png").count(),1);
        assert!(Pages{sections:vec!["".into()],images:vec![]}.parts("blank.pdf".into()).is_err());
        Ok(())
    }
}
