import type { Conversation, Message, Page, User } from "./api";

export type Entry = Pick<Conversation, "latest_seq" | "read_through" | "unread"> & { latestAiSeq: number };

function incoming(message: Message, entry: Entry, own: string) {
  return message.seq > entry.read_through && message.seq <= entry.latest_seq && message.sender.id !== own
    && !message.pending && !message.recalled && !message.expired;
}

// Only subtract messages known to have counted at entry. Old tombstones and our own
// messages do not reduce the number that might still be on an older page.
export function captureUnread(chat: Conversation, page: Page, own: string, latestAiSeq: number) {
  const entry: Entry = { latest_seq: chat.latest_seq, read_through: chat.read_through, unread: chat.unread, latestAiSeq };
  const known = entry.unread ? page.items.filter(message => incoming(message, entry, own)).map(item => item.seq) : [];
  return { entry, known };
}

export function currentUnread(snapshot: ReturnType<typeof captureUnread>, page: Page,
  hidden: ReadonlySet<number>, recalled: ReadonlySet<number>) {
  const { entry, known } = snapshot;
  if (!known.length) return entry;
  const invalid = new Set(page.items.filter(item => item.recalled || item.expired).map(item => item.seq));
  const removed = known.filter(seq => invalid.has(seq) || hidden.has(seq) || recalled.has(seq)).length;
  return removed ? { ...entry, unread: Math.max(0, entry.unread - removed) } : entry;
}

// Local AI turns and in-flight uploads have no place in the inbox's unread count.
export function unreadTarget(page: Page, entry: Entry, own: string) {
  const portraits: User[] = [];
  let first: number | undefined;
  let count = 0;
  let reachedRead = false;
  for (const message of page.items) {
    // A shared answer keeps its original creation time. Its new sequence can be on an older page.
    if (entry.latestAiSeq <= entry.read_through && !message.pending && message.seq > 0
      && message.seq <= entry.read_through && message.sender.id !== own) reachedRead = true;
    if (!incoming(message, entry, own)) continue;
    count++;
    first = message.seq; // Pages arrive in reverse timeline order.
    if (portraits.length < 3 && !portraits.some(user => user.id === message.sender.id)) portraits.push(message.sender);
  }
  const remaining = page.has_more && !reachedRead ? Math.max(0, entry.unread - count) : 0;
  return { first, portraits, count: count + remaining, remaining };
}
