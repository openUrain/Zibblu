import { invoke } from "@tauri-apps/api/core";
import type { Message } from "./api";
import type { AppLanguage } from "./locale";

export const managedProviders = ["managed_deepseek", "managed_grok", "managed_gemini", "managed_openai"] as const;
export type ManagedProvider = typeof managedProviders[number];
export type AiProvider = ManagedProvider;
// Old identifiers are for rendering past conversations only.
type HistoricalProvider = AiProvider | "open_ai" | "deep_seek" | "grok";
export function managed(provider: string): provider is ManagedProvider {
  return managedProviders.some(id => id === provider);
}
export type Assistant = { provider: AiProvider; model_name?: string | null; name: string; model: string };
// Rust's is_alphanumeric accepts Unicode Alphabetic and Number characters.
// A case mapping may also add a combining mark (for example dotted capital I).
const mentionStart = /^\s*@([\p{Alphabetic}\p{N}\p{M}_-]*)(?=\s|$)/u;

export function assistantMention(draft: string) {
  const mention = mentionStart.exec(draft);
  if (!mention) return undefined;
  return {
    prefix: mention[1].toLowerCase(),
    editing: mention[0].length === draft.length,
    prompt: draft.slice(mention[0].length).trim(),
  };
}

export type AiTerms = { text: string; accepted: boolean };
export type AiFile = { id: string; name: string; bytes: number; preview?: string | null; thumbnail?: string | null };
export type LocalSelection = { view: string; draft: string; files: string[] };

export function routeAiDrop(ticket: string) {
  return !window.dispatchEvent(new CustomEvent("zibblu-ai-drop", { cancelable: true, detail: ticket }));
}
export type AiScope =
  | { kind: "prompt" }
  | { kind: "selected"; sequences: number[] }
  | { kind: "recent"; limit: number };
export type AiAttachmentPreview = {
  seq: number;
  id: string;
  name: string;
  kind: "file" | "folder";
  file_type: string;
  size: number;
  cached: boolean;
};
export type AiPreview = {
  id: string;
  endpoint: string;
  assistant: Assistant;
  snapshot: {
    prompt: string;
    messages: { sender: string; text: string; attachment?: string }[];
    attachments: AiAttachmentPreview[];
    files: { name: string; text: string }[];
  };
};
export type AiPromptFile = { id: string; name: string; size: number; has_thumbnail: boolean };
export type AiPromptChat = { id: string; name: string };
export type AiPrompt = {
  files?: AiPromptFile[];
  chats?: AiPromptChat[];
  id: string;
  conversation_id: string;
  provider: AiProvider;
  prompt_text: string;
  created_at: number;
};
export type AiJob = {
  id: string;
  prompt_id: string;
  conversation_id: string;
  provider: AiProvider;
  phase: "confirm_image" | "downloading" | "preparing" | "searching" | "web_searching" | "generating" | "streaming" | "saving" | "failed";
  status_text: string;
  progress?: [number, number] | null;
  error?: string | null;
  created_at: number;
};
export type AiSource = { number: number; conversation_id: string; seq: number; attachment_id?: string | null; label: string; created_at: number };
export type WebSource = { title: string; url: string; marks?: [number, number][] };
export type AiReply = {
  id: string;
  prompt_id: string;
  conversation_id: string;
  provider: AiProvider;
  text: string;
  created_at: number;
  sources?: AiSource[];
  web_sources?: WebSource[];
};

export type AiData = "messages" | "contacts" | "groups" | "attachments";
export type AiAccess = { revision: [string, string] } & Record<AiData, boolean>;

export type PlatformQuota = {
  ai_allowed?: boolean;
  remaining_percent?: number; reservation_pending?: boolean;
  product_remaining_percent?: number; product_reservation_pending?: boolean;
  used_percent: number; reserved_percent: number; product_percent?: number | null;
  reset_at: string; paused: boolean; exhausted: boolean; default_model: string | null;
  models: { id: string; name: string; family: string; created?: number | null; capabilities: string[]; max_output: number; reasoning_efforts?: string[]; reasoning_modes?: string[]; default_reasoning_effort?: string | null; default_reasoning_mode?: string | null }[];
};

// Do not use opaque Gateway IDs or the active model as a freshness signal.
const versions = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
type DatedModel = { name: string; created?: number | null };
function newestFirst<T extends DatedModel>(models: T[]) {
  const dated = (item: T) => item.created != null && Number.isSafeInteger(item.created) && item.created > 0;
  const byVersion = (a: T, b: T) => versions.compare(b.name, a.name);
  const known = models.filter(dated).sort((a, b) => b.created! - a.created! || byVersion(a, b));
  const undated = models.filter(item => !dated(item)).sort(byVersion);
  // Insert undated versions into a matching series. Comparing mixed pairs
  // directly in Array.sort would break transitivity when release dates disagree.
  const series = (name: string) => name?.match(/^([^\d]*)\d/)?.[1]?.toLowerCase();
  for (const item of undated) {
    const prefix = series(item.name);
    const i = known.findIndex(other => prefix != null && prefix === series(other.name) && byVersion(item, other) < 0);
    if (i < 0) known.push(item);
    else known.splice(i, 0, item);
  }
  return known;
}

export function providerBrand(provider: HistoricalProvider) {
  if (managed(provider)) return aiProviders[provider];
  const legacy = { open_ai: "managed_openai", deep_seek: "managed_deepseek", grok: "managed_grok" } as const;
  return aiProviders[legacy[provider]];
}

export function providerLabel(assistants: Assistant[], provider: HistoricalProvider) {
  const alias = managed(provider) && assistants.find(entry => entry.provider === provider)?.name;
  const vendor = providerBrand(provider).label;
  return alias && alias.toLowerCase() !== vendor.toLowerCase() ? alias + " · " + vendor : vendor;
}

export function familyModels(quota: PlatformQuota | undefined, provider: AiProvider) {
  return newestFirst(quota?.models.filter(item => "managed_" + item.family === provider) ?? []);
}

export function familyModel(quota: PlatformQuota | undefined, provider: AiProvider, previous?: string) {
  const options = familyModels(quota, provider);
  if (previous) return options.find(item => item.id === previous);
  return options.find(item => item.id === quota?.default_model) ?? options[0];
}

const accountRoute = { model: "", base: "https://zibblu-api.openurain.com/v2/ai/" };
export function hasCatalog(server: string) {
  return server.replace(/\/+$/, "") === new URL(accountRoute.base).origin;
}
export const aiProviders = {
  managed_deepseek: { ...accountRoute, label: "DeepSeek", name: "deepseek", icon: "deepseek.svg" },
  managed_grok: { ...accountRoute, label: "Grok", name: "grok", icon: "grok.svg" },
  managed_openai: { ...accountRoute, label: "OpenAI", name: "openai", icon: "openai.svg" },
  managed_gemini: { ...accountRoute, label: "Gemini", name: "gemini", icon: "gemini.svg" },
} satisfies Record<AiProvider, { label: string; name: string; model: string; base: string; icon: string }>;

export const builtinAssistantId = "00000000-0000-0000-0000-000000000000";

export type BuiltinSelection = { provider: AiProvider; model: string };
export type BuiltinModel = { selection: BuiltinSelection };

export type Thread = { id: string; temporary: boolean };
export type ThreadList = { threads: { id: string; title: string; prompts: string[] }[]; prompts: AiPrompt[]; replies: AiReply[] };

export const ai = {
  threads: (owner: string, temporary?: string) => invoke<ThreadList>("ai_threads", { owner, temporary }),
  editThread: (owner: string, thread: Thread, title?: string) => invoke<void>("ai_edit_thread", { owner, thread, title }),
  confirmLookup: (owner: string, job: string, allow: boolean) => invoke<void>("ai_confirm_lookup", { owner, job, allow }),
  quota: (owner: string, refresh = false) => invoke<PlatformQuota>("ai_platform_quota", { owner, refresh }),
  terms: (language: AppLanguage) => invoke<AiTerms>("ai_terms", { language }),
  recordUse: (text: string) => invoke<void>("ai_record_use", { text }),
  dataAccess: () => invoke<AiAccess>("ai_data_access"),
  changeDataAccess: (revision: AiAccess["revision"], data: AiData, allow: boolean) =>
    invoke<AiAccess>("ai_change_data_access", { revision, data, allow }),
  openBuiltinSettings: () => invoke<void>("ai_open_builtin_settings"),
  builtinModel: (selection?: BuiltinSelection, owner?: string) => invoke<BuiltinModel | null>("ai_builtin_model", { selection, owner }),
  startBuiltin: (selection: BuiltinSelection, prompt: string, conversations: string[], webSearch: boolean, owner: string, thread: Thread, local?: LocalSelection) =>
    invoke<void>("ai_start_builtin", { selection, prompt, conversations, webSearch, owner, thread, local }),
  locateSource: (conversation: string, seq: number) => invoke<Message>("ai_locate_source", { conversation, seq }),
  deleteLocal: (conversation: string, id: string, kind: "prompt" | "reply" | "job") =>
    invoke<void>("ai_delete_local", { conversation, id, kind }),
  assistants: () => invoke<Assistant[]>("ai_assistants"),
  saveAssistant: (provider: AiProvider, name: string, model: string) =>
    invoke<Assistant[]>("ai_save_assistant", { provider, name, model }),
  removeAssistant: (provider: AiProvider) =>
    invoke<Assistant[]>("ai_remove_assistant", { provider }),
  startAgent: (view: string, assistant: Assistant, prompt: string) =>
    invoke<{ id: string; created_at: number }>("ai_start_agent", {
      view, provider: assistant.provider, model: assistant.model, prompt,
    }),
  source: (replyId: string, number: number) => invoke<Message | null>("ai_source", { replyId, number }),
  sharedSource: (conversation: string, replySeq: number, number: number) =>
    invoke<Message | null>("ai_shared_source", { conversation, replySeq, number }),
  openView: (view: string, conversation: string) => invoke<void>("ai_open_view", { view, conversation }),
  closeView: (view: string) => invoke<void>("ai_close_view", { view }),
  begin: (view: string, draft: string) => invoke<void>("ai_begin", { view, draft }),
  cancel: (view: string, draft: string) => invoke<void>("ai_cancel", { view, draft }),
  pickFile: (view: string, draft: string, ticket?: string) => invoke<AiFile[]>("ai_pick_file", { view, draft, ticket }),
  pasteFile: (view: string, draft: string, name: string, bytes: ArrayBuffer) =>
    invoke<AiFile[]>("ai_paste_file", bytes, { headers: {
      "zibblu-view": view, "zibblu-draft": draft, "zibblu-file": new URLSearchParams({ name }).toString(),
    } }),
  removeFile: (view: string, draft: string, id: string) => invoke<void>("ai_remove_file", { view, draft, id }),
  prepare: (view: string, draft: string, selection: { provider: AiProvider; prompt: string; scope: AiScope; files: string[] }) =>
    invoke<AiPreview>("ai_prepare", { view, draft, selection }),
  send: (view: string, draft: string, approval: string) =>
    invoke<{ id: string; created_at: number }>("ai_send", { view, draft, approval }),
  prompts: (conversation: string) => invoke<AiPrompt[]>("ai_prompts", { conversation }),
  promptThumbnail: (conversation: string, prompt: string, file: string) =>
    invoke<string | null>("ai_prompt_thumbnail", { conversation, prompt, file }),
  openPromptFile: (conversation: string, prompt: string, file: string) =>
    invoke<void>("open_ai_prompt_file", { conversation, prompt, file }),
  jobs: (conversation: string) => invoke<AiJob[]>("ai_jobs", { conversation }),
  replies: (conversation: string) => invoke<AiReply[]>("ai_replies", { conversation }),
  cancelJob: (jobId: string) => invoke<void>("ai_cancel_job", { jobId }),
  dismissJob: (jobId: string) => invoke<void>("ai_dismiss_job", { jobId }),
  dismissReply: (id: string) => invoke<void>("ai_dismiss_reply", { id }),
};
