import { invoke } from "@tauri-apps/api/core";
import type { Message } from "./api";
import type { AppLanguage } from "./locale";

export const managedProviders = ["managed_deepseek", "managed_grok", "managed_gemini"] as const;
export const personalProviders = ["open_ai", "deep_seek", "grok"] as const;
export type ManagedProvider = typeof managedProviders[number];
export type AiProvider = ManagedProvider | typeof personalProviders[number];
export function managed(provider: AiProvider): provider is ManagedProvider {
  return provider.startsWith("managed_");
}
export type Assistant = { provider: AiProvider; model_name?: string | null; name: string; model: string; base_url?: string | null };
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
export type AiFile = { id: string; name: string; bytes: number };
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
export type AiPrompt = {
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
  phase: "downloading" | "preparing" | "searching" | "web_searching" | "generating" | "failed";
  status_text: string;
  progress?: [number, number] | null;
  error?: string | null;
  created_at: number;
  access?: { id: string; name: string; endpoint: string } | null;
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

export type PlatformQuota = {
  used_percent: number; reserved_percent: number; product_percent?: number | null;
  reset_at: string; paused: boolean; exhausted: boolean; default_model: string | null;
  models: { id: string; name: string; family: string; capabilities: string[]; max_output: number }[];
};

export function familyModels(quota: PlatformQuota | undefined, provider: AiProvider) {
  return quota?.models.filter(item => "managed_" + item.family === provider) ?? [];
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
  managed_gemini: { ...accountRoute, label: "Gemini", name: "gemini", icon: "gemini.svg" },
  open_ai: { label: "OpenAI", name: "openai", model: "gpt-5.4-mini", base: "https://api.openai.com/v1/", icon: "openai.svg" },
  deep_seek: { label: "DeepSeek", name: "deepseek", model: "deepseek-flash", base: "https://api.deepseek.com/", icon: "deepseek.svg" },
  grok: { label: "Grok (xAI)", name: "grok", model: "grok-4.7", base: "https://api.x.ai/v1/", icon: "grok.svg" },
} satisfies Record<AiProvider, { label: string; name: string; model: string; base: string; icon: string }>;

export const builtinAssistantId = "00000000-0000-0000-0000-000000000000";

export type BuiltinSelection = { provider: AiProvider; model: string; effort: string | null };
export type BuiltinModel = { selection: BuiltinSelection; efforts: string[]; web_search: boolean };

export const ai = {
  quota: () => invoke<PlatformQuota>("ai_platform_quota"),
  terms: (language: AppLanguage) => invoke<AiTerms>("ai_terms", { language }),
  acceptTerms: (text: string) => invoke<void>("ai_accept_terms", { text }),
  openBuiltinSettings: () => invoke<void>("ai_open_builtin_settings"),
  builtinModel: (selection?: BuiltinSelection) => invoke<BuiltinModel | null>("ai_builtin_model", { selection }),
  startBuiltin: (selection: BuiltinSelection, endpoint: string | null, prompt: string, conversations: string[] = [], webSearch = false) =>
    invoke<void>("ai_start_builtin", { selection, endpoint, prompt, conversations, ...(webSearch && { webSearch }) }),
  locateSource: (conversation: string, seq: number) => invoke<Message>("ai_locate_source", { conversation, seq }),
  deleteLocal: (conversation: string, id: string, kind: "prompt" | "reply" | "job") =>
    invoke<void>("ai_delete_local", { conversation, id, kind }),
  assistants: () => invoke<Assistant[]>("ai_assistants"),
  saveAssistant: (provider: AiProvider, name: string, model: string, baseUrl: string, key?: string) =>
    invoke<Assistant[]>("ai_save_assistant", { provider, name, model, baseUrl, key }),
  testConnection: (provider: AiProvider, baseUrl: string, key?: string) =>
    invoke<{ authenticated: boolean; models: string[] }>("ai_test_connection", { provider, baseUrl, key }),
  removeAssistant: (provider: AiProvider) =>
    invoke<Assistant[]>("ai_remove_assistant", { provider }),
  startAgent: (view: string, assistant: Assistant, prompt: string) =>
    invoke<{ id: string; created_at: number }>("ai_start_agent", {
      view, provider: assistant.provider, model: assistant.model, baseUrl: assistant.base_url, prompt,
    }),
  answerAccess: (jobId: string, requestId: string, accept: boolean) =>
    invoke<void>("ai_answer_access", { jobId, requestId, accept }),
  source: (replyId: string, number: number) => invoke<Message | null>("ai_source", { replyId, number }),
  sharedSource: (conversation: string, replySeq: number, number: number) =>
    invoke<Message | null>("ai_shared_source", { conversation, replySeq, number }),
  openView: (view: string, conversation: string) => invoke<void>("ai_open_view", { view, conversation }),
  closeView: (view: string) => invoke<void>("ai_close_view", { view }),
  begin: (view: string, draft: string) => invoke<void>("ai_begin", { view, draft }),
  cancel: (view: string, draft: string) => invoke<void>("ai_cancel", { view, draft }),
  pickFile: (view: string, draft: string) => invoke<AiFile | null>("ai_pick_file", { view, draft }),
  removeFile: (view: string, draft: string, id: string) => invoke<void>("ai_remove_file", { view, draft, id }),
  prepare: (view: string, draft: string, selection: { provider: AiProvider; prompt: string; scope: AiScope; files: string[] }) =>
    invoke<AiPreview>("ai_prepare", { view, draft, selection }),
  send: (view: string, draft: string, approval: string) =>
    invoke<{ id: string; created_at: number }>("ai_send", { view, draft, approval }),
  prompts: (conversation: string) => invoke<AiPrompt[]>("ai_prompts", { conversation }),
  jobs: (conversation: string) => invoke<AiJob[]>("ai_jobs", { conversation }),
  replies: (conversation: string) => invoke<AiReply[]>("ai_replies", { conversation }),
  cancelJob: (jobId: string) => invoke<void>("ai_cancel_job", { jobId }),
  dismissJob: (jobId: string) => invoke<void>("ai_dismiss_job", { jobId }),
  dismissReply: (id: string) => invoke<void>("ai_dismiss_reply", { id }),
};
