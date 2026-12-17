import type { Conversation, Page } from "./api";
import { reuseMessageRendering } from "./rich-markdown";

const maxConversations = 8;
const pageSize = 60;

export function historyVersion(revision: number, chat: Pick<Conversation, "latest_seq" | "preview_seq" | "joined_after">) {
  return [revision, chat.latest_seq, chat.preview_seq, chat.joined_after].join("/");
}

export class ChatHistoryCache {
  private readonly pages = new Map<string, { version: string; page: Page }>();

  get(conversation: string, version: string) {
    const entry = this.pages.get(conversation);
    return entry?.version === version ? entry.page : undefined;
  }

  save(conversation: string, version: string, page: Page) {
    const previous = this.pages.get(conversation)?.page;
    const items = page.items.slice(0, pageSize);
    if (previous) {
      const bySequence = new Map(previous.items.map(message => [message.seq, message]));
      for (const message of items) {
        const old = bySequence.get(message.seq);
        if (old) reuseMessageRendering(old, message, message.text);
      }
    }
    this.pages.delete(conversation);
    this.pages.set(conversation, {
      version,
      page: { items, has_more: page.has_more || page.items.length > pageSize },
    });
    if (this.pages.size > maxConversations) this.pages.delete(this.pages.keys().next().value!);
  }

  discard(conversation: string) {
    this.pages.delete(conversation);
  }

  retain(conversations: ReadonlySet<string>) {
    for (const id of this.pages.keys()) {
      if (!conversations.has(id)) this.pages.delete(id);
    }
  }
}
