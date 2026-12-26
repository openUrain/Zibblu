import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { ai } from "./ai-api";
import type { AiJob, AiPrompt, AiReply } from "./ai-api";

type Records = { prompts: AiPrompt[]; jobs: AiJob[]; replies: AiReply[] };
export type ChatAiHistory = Records & { ready: boolean; retryHistory?: () => Promise<void> };
const empty: Records = { prompts: [], jobs: [], replies: [] };

// These three commands only read local records. Retry a failed read once, never an AI request.
export async function readLocalAiHistory(id: string, current: () => boolean, source = ai) {
  async function read<T extends { conversation_id: string }>(fetch: (id: string) => Promise<T[]>) {
    for (let attempt = 0; attempt < 2 && current(); attempt++) {
      try { return (await fetch(id)).filter(row => row.conversation_id === id); }
      catch { /* A missing section must not hide the other two. */ }
    }
  }
  const [prompts, jobs, replies] = await Promise.all([read(source.prompts), read(source.jobs), read(source.replies)]);
  return {
    items: { prompts: prompts ?? [], jobs: jobs ?? [], replies: replies ?? [] },
    incomplete: !prompts || !jobs || !replies,
  };
}

export function useChatAiHistory(conversation?: string) {
  const [snapshot, setSnapshot] = useState<{ id: string; items: Records; incomplete: boolean }>();
  const pending = useRef<{ id: string }>(undefined);
  const load = useCallback(async () => {
    if (!conversation) return;
    const ticket = { id: conversation };
    pending.current = ticket;
    const result = await readLocalAiHistory(conversation, () => pending.current === ticket);
    if (pending.current === ticket) setSnapshot({ id: conversation, ...result });
  }, [conversation]);

  useEffect(() => {
    setSnapshot(undefined);
    if (!conversation) return;
    let active = true;
    const unlisten = listen<string | undefined>("zibblu-ai-changed", event => {
      if (active && (!event.payload || event.payload === conversation)) void load();
    });
    let progress = 0;
    const unlistenProgress = listen<string>("zibblu-ai-progress", event => {
      if (!active || event.payload !== conversation) return;
      const ticket = ++progress;
      const history = pending.current;
      void ai.jobs(conversation).then(rows => {
        if (!active || history !== pending.current || ticket !== progress) return;
        const jobs = rows.filter(row => row.conversation_id === conversation);
        setSnapshot(previous => previous?.id === conversation
          ? { ...previous, items: { ...previous.items, jobs } } : previous);
      }).catch(() => { /* A later progress or terminal event replaces this transient view. */ });
    });
    void load();
    return () => {
      void unlistenProgress.then(stop => stop());
      active = false;
      pending.current = undefined;
      void unlisten.then(stop => stop());
    };
  }, [conversation, load]);

  const clear = useCallback((id: string) => {
    if (pending.current?.id !== id) return;
    pending.current = undefined;
    setSnapshot({ id, items: empty, incomplete: false });
  }, []);

  const current = snapshot && snapshot.id === conversation ? snapshot : undefined;
  const history: ChatAiHistory = {
    ...(current?.items ?? empty), ready: !!current, retryHistory: current?.incomplete ? load : undefined,
  };
  return { history, clear };
}
