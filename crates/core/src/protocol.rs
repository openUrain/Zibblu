use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub const CHUNK_SIZE: u64 = 1024 * 1024;
pub const MAX_ATTACHMENT_SIZE: u64 = 256 * CHUNK_SIZE;
pub const MAX_PASTED_IMAGE_BYTES: usize = 16 * CHUNK_SIZE as usize;
pub const SYNC_PAGE_SIZE: usize = 100;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_AI_PROMPT_BYTES: usize = 8 * 1024;
pub const MAX_AI_REPLY_BYTES: usize = 24 * 1024;
pub const RECALL_WINDOW_MS: i64 = 5 * 60 * 1000;
pub const MAX_GROUP_MEMBERS: usize = 16;
pub const MAX_PROFILE_IMAGE_BYTES: usize = 2 * CHUNK_SIZE as usize;
pub const MAX_RECEIPT_QUERY: usize = 200;
pub const LAN_NEARBY_NAME: &str = "nearby.zibblu.invalid";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub handle: String,
}

#[derive(Serialize, Deserialize)]
pub struct Credentials {
    pub handle: String,
    pub password: String,
}

#[derive(Serialize, Deserialize)]
pub struct DeviceLogin {
    #[serde(flatten)]
    pub credentials: Credentials,
    pub device_key: String,
    /// Previous owner of this local installation. A hint, never authentication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_account: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<ClientPlatform>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientPlatform {
    Windows,
    Linux,
    Android,
    Ios,
}

impl ClientPlatform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }

    pub const fn account_callback(self) -> &'static str {
        match self {
            Self::Windows | Self::Linux => "http://127.0.0.1:18712/callback",
            Self::Ios => "https://zibblu-api.openurain.com/openurain/callback/ios",
            Self::Android => "https://zibblu-api.openurain.com/openurain/callback/android",
        }
    }

    pub const fn is_mobile(self) -> bool {
        matches!(self, Self::Android | Self::Ios)
    }
}

#[derive(Serialize, Deserialize)]
pub struct QrLoginChallenge {
    pub id: Uuid,
    pub approve_key: String,
    pub poll_key: String,
    pub expires_in: u64,
}

/// Keep id and handle at the top level for older clients. Only an approved
/// challenge can return this account's display name.
#[derive(Serialize, Deserialize)]
pub struct QrLoginIdentity {
    #[serde(flatten)]
    pub user: User,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct QrLoginProof {
    pub key: String,
}

#[derive(Serialize, Deserialize)]
pub struct QrLoginRedeem {
    pub key: String,
    pub device_key: String,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub user: User,
    pub token: String,
    pub device_id: Uuid,
    pub cursor: Uuid,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiContextCheck {
    /// Each ordinary chat is bound to the caller's last synced membership period.
    pub chats: Vec<(Uuid, i64)>,
    pub messages: Vec<i64>,
    pub contacts: Vec<Uuid>,
}

#[derive(Serialize, Deserialize)]
pub struct DeviceSession {
    pub user: User,
    pub device_id: Uuid,
    pub cursor: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct Device {
    pub id: Uuid,
    pub last_seen_at: i64,
    pub current: bool,
}

#[derive(Serialize, Deserialize)]
pub struct LanCredentialRequest {
    pub public_key: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LanCredential {
    pub certificate: Vec<u8>,
    pub authority: Vec<u8>,
    pub expires_at: i64,
}

pub fn lan_peer_name(account: Uuid) -> String {
    format!("{}.zibblu.invalid", account.simple())
}

#[derive(Serialize, Deserialize)]
pub struct ContactRequest {
    pub user_id: Uuid,
    pub request_id: Uuid,
    #[serde(default)]
    pub greeting: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingContact {
    pub user: User,
    pub incoming: bool,
    #[serde(default)]
    pub request_id: Option<Uuid>,
    #[serde(default)]
    pub greeting: String,
}

#[derive(Serialize, Deserialize)]
pub struct ContactDecision {
    pub accept: bool,
    #[serde(default)]
    pub request_id: Option<Uuid>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileRelation {
    Own,
    Contact,
    Incoming,
    Outgoing,
    Stranger,
}

#[derive(Serialize, Deserialize)]
pub struct Profile {
    pub user: User,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_handle_change_at: Option<i64>,
    #[serde(default)]
    pub display_name: Option<String>,
    pub relation: ProfileRelation,
    pub avatar: Option<Uuid>,
    pub cover: Option<Uuid>,
    pub bio: Option<String>,
    pub notes: Option<ContactNotes>,
}

#[derive(Serialize, Deserialize)]
pub struct ContactNotes {
    pub remark: String,
    pub contact_info: String,
}

#[derive(Serialize, Deserialize)]
pub struct ProfileBio {
    pub bio: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileImage {
    Avatar,
    Cover,
}

impl ProfileImage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Avatar => "avatar",
            Self::Cover => "cover",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct ReadPreference {
    pub enabled: bool,
}

#[derive(Serialize, Deserialize)]
pub struct ReadUpdate {
    pub through: Option<i64>,
    pub sent: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewed: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    Delivered,
    Read,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReceipt {
    pub seq: i64,
    pub status: ReceiptStatus,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReadResult {
    Latest { receipt: Option<MessageReceipt> },
    Legacy(Vec<i64>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: Uuid,
    pub title: Option<String>,
    pub members: Vec<User>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_after: Option<i64>,
    pub activity_at: i64,
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_attachment_kind: Option<AttachmentKind>,
    #[serde(default)]
    pub preview_seq: Option<i64>,
    #[serde(default)]
    pub latest_seq: i64,
    #[serde(default)]
    pub unread: i64,
    #[serde(default)]
    pub read_through: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub manual_unread: bool,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConversationRequest {
    Direct {
        contact_id: Uuid,
    },
    Group {
        title: String,
        contact_ids: Vec<Uuid>,
    },
}

#[derive(Serialize, Deserialize)]
pub struct ConversationCreated {
    pub id: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct GroupInvite {
    pub code: Uuid,
    pub expires_at: i64,
}

#[derive(Serialize, Deserialize)]
pub struct GroupInviteRequest {
    pub code: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct GroupInvitePreview {
    pub id: Uuid,
    pub title: String,
    pub member_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub seq: i64,
    pub conversation_id: Uuid,
    pub sender: User,
    pub created_at: i64,
    pub text: Option<String>,
    pub attachment: Option<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_provider: Option<AiProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_sources: Vec<PublishedAiSource>,
    #[serde(default)]
    pub recalled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired: Option<ExpiredPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingSend>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_file: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpiredPayload {
    Text,
    File,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingSend {
    pub error: Option<String>,
    pub blocked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Publication {
    pub seq: i64,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub recalled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    // The last three variants are read-only identifiers for historical conversations.
    ManagedDeepseek,
    ManagedGrok,
    ManagedGemini,
    ManagedOpenai,
    OpenAi,
    DeepSeek,
    Grok,
}

impl AiProvider {
    pub const MANAGED_BASE: &'static str = "https://zibblu-api.openurain.com/v2/ai/";

    pub fn family(self) -> Option<&'static str> {
        match self {
            Self::ManagedDeepseek => Some("deepseek"),
            Self::ManagedGrok => Some("grok"),
            Self::ManagedGemini => Some("gemini"),
            Self::ManagedOpenai => Some("openai"),
            Self::OpenAi | Self::Grok | Self::DeepSeek => None,
        }
    }

    pub fn is_managed(self) -> bool {
        self.family().is_some()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ManagedDeepseek => "managed_deepseek",
            Self::ManagedGrok => "managed_grok",
            Self::ManagedGemini => "managed_gemini",
            Self::ManagedOpenai => "managed_openai",
            Self::OpenAi => "open_ai",
            Self::DeepSeek => "deep_seek",
            Self::Grok => "grok",
        }
    }
}

/// Explicit public projection. No rates, account token, provider or budget fields.
#[derive(Clone, Serialize, Deserialize)]
pub struct AiQuota {
    #[serde(default)]
    pub relay_stream: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub ai_allowed: Option<bool>,
    // The Gateway computes available percentages before rounding any usage fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation_pending: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_remaining_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_reservation_pending: Option<bool>,
    // Kept for older clients of /v2/ai/me.
    pub used_percent: f64,
    pub reserved_percent: f64,
    pub product_percent: Option<f64>,
    pub reset_at: String,
    pub default_model: Option<String>,
    pub models: Vec<PlatformModel>,
    pub paused: bool,
    pub exhausted: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PlatformModel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    pub family: String,
    pub id: String,
    pub name: String,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_modes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default)]
    pub context: u32,
    #[serde(default)]
    pub max_attachment_bytes: Option<u64>,
    pub max_output: u32,
}

#[derive(Serialize, Deserialize)]
pub struct PublishAiReply {
    pub nonce: Uuid,
    pub provider: AiProvider,
    pub text: String,
    pub created_at: i64,
    pub readers: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<AiSourceRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiSourceRef {
    pub number: usize,
    pub seq: i64,
    pub attachment_id: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishedAiSource {
    #[serde(flatten)]
    pub source: AiSourceRef,
    pub conversation_id: Uuid,
    pub label: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageRecall {
    pub seq: i64,
    pub message_seq: i64,
}

#[derive(Serialize, Deserialize)]
pub struct SendMessage {
    pub nonce: Uuid,
    pub text: String,
    #[serde(default)]
    pub reply_to: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    File,
    Folder,
}

impl AttachmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Uuid,
    pub name: String,
    pub kind: AttachmentKind,
    pub size: u64,
    pub sha256: String,
}

impl Attachment {
    pub fn is_valid(&self) -> bool {
        self.size <= MAX_ATTACHMENT_SIZE
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && safe_filename(&self.name)
    }

    // The local file search and the preview must classify the same suffixes.
    pub(crate) const PREVIEW_FORMATS: &'static [(&'static str, &'static str)] = &[
        ("png", "image/png"),
        ("apng", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("bmp", "image/bmp"),
        ("mp4", "video/mp4"),
        ("m4v", "video/mp4"),
        ("webm", "video/webm"),
        ("mov", "video/quicktime"),
    ];

    pub fn preview_mime(&self) -> Option<&'static str> {
        if self.kind != AttachmentKind::File || self.size == 0 {
            return None;
        }
        let extension = self.name.rsplit_once('.')?.1;
        Self::PREVIEW_FORMATS.iter().find_map(|&(suffix, mime)| {
            extension.eq_ignore_ascii_case(suffix).then_some(mime)
        })
    }
}

pub fn safe_filename(name: &str) -> bool {
    if name.is_empty()
        || name.encode_utf16().count() > 255
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct UploadProgress {
    pub received: u64,
    pub complete: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Directory {
    #[serde(default)]
    pub own_handle: Option<String>,
    #[serde(default, serialize_with = "serialize_directory_map")]
    pub names: std::collections::HashMap<Uuid, String>,
    pub contacts: Vec<User>,
    pub conversations: Vec<Conversation>,
    #[serde(default)]
    pub pending_contacts: Vec<PendingContact>,
    #[serde(default, serialize_with = "serialize_directory_map")]
    pub remarks: HashMap<Uuid, String>,
    #[serde(default, serialize_with = "serialize_directory_map")]
    pub avatars: HashMap<Uuid, Uuid>,
    #[serde(default)]
    pub read_receipts: bool,
}

fn serialize_directory_map<S: serde::Serializer, V: Serialize>(
    map: &HashMap<Uuid, V>, serializer: S,
) -> Result<S::Ok, S::Error> {
    map.iter().collect::<std::collections::BTreeMap<_, _>>().serialize(serializer)
}

#[derive(Serialize, Deserialize)]
pub struct SyncPage {
    pub directory: Directory,
    pub events: Vec<SyncEvent>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub own_attachment_keys: std::collections::HashMap<i64, Uuid>,
    pub server_time: i64,
    pub page_id: Uuid,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SyncEvent {
    Published(Message),
    Recalled(MessageRecall),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncAck {
    pub page_id: Uuid,
    pub metadata_received: Vec<i64>,
}

#[derive(Serialize, Deserialize)]
pub struct SyncPosition {
    pub cursor: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct ContentAck {
    pub sha256: String,
}

pub fn valid_handle(handle: &str) -> bool {
    (3..=32).contains(&handle.len())
        && handle.as_bytes()[0].is_ascii_alphabetic()
        && handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardTarget {
    pub conversation_id: Uuid,
    pub attachment_id: Uuid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardRequest {
    pub batch_id: Uuid,
    pub targets: Vec<ForwardTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_attachment_ids: Vec<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForwardResult {
    pub target: ForwardTarget,
    pub status: u16,
    pub publication: Option<Publication>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct ForwardUploadRequest {
    pub request: ForwardRequest,
    pub original: Attachment,
}

#[derive(Serialize, Deserialize)]
pub struct ForwardUploadProgress {
    pub id: Uuid,
    pub progress: UploadProgress,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoResourceMeta {
    pub id: String,
    pub status: String,
    pub mime: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoMediaMetadata {
    pub attachment_id: Uuid,
    pub cover: VideoResourceMeta,
    pub preview: VideoResourceMeta,
}
