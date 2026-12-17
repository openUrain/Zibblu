import { useEffect, useLayoutEffect, useState } from "react";
import type { RefObject } from "react";
import type { Conversation, Message, Page } from "./api";
import { PersonAvatar } from "./common";
import { LoaderCircle } from "./icons";
import { t } from "./locale";
import { captureUnread, currentUnread, unreadTarget } from "./unread-target";

function JumpGlyph() {
  return <svg aria-hidden="true" viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor"
    strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
    <path d="M5.4 11.7 11 6.1q1-1 2 0l5.6 5.6M12 6v8.4" />
    <path d="M12 18v1.6" strokeWidth="2.6" />
  </svg>;
}

export function LatestJump({ viewport, onReachEnd }: { viewport: RefObject<HTMLDivElement | null>; onReachEnd: () => void }) {
  function jump() {
    const view = viewport.current;
    if (!view) return;
    view.scrollTop = view.scrollHeight;
    view.querySelector<HTMLElement>(".message-row:last-child")?.focus({ preventScroll: true });
    onReachEnd();
  }
  const label = t("Jump to latest message", "回到最新消息");
  return <button type="button" className="timeline-jump jump-bottom" title={label} aria-label={label} onClick={jump}>
    <span className="jump-surface"><JumpGlyph /></span>
  </button>;
}

export function UnreadJump({ viewport, chat, own, page, latestAiSeq, hidden, recalled, expandOlder, loading, onJump }: {
  viewport: RefObject<HTMLDivElement | null>; chat: Conversation; own: string; page: Page; latestAiSeq: number;
  hidden: ReadonlySet<number>; recalled: ReadonlySet<number>;
  expandOlder: (until: (items: Message[]) => boolean) => Promise<boolean>; loading: boolean;
  onJump: (row: HTMLElement) => void;
}) {
  // Opening at the latest message advances the local counter. Keep the original range
  // until the first unread actually enters view or the user leaves the conversation.
  const [snapshot] = useState(() => captureUnread(chat, page, own, latestAiSeq));
  const [dismissed, setDismissed] = useState(false);
  const entry = dismissed ? snapshot.entry : currentUnread(snapshot, page, hidden, recalled);
  const [above, setAbove] = useState(false);
  const [locating, setLocating] = useState(false);
  const [requested, setRequested] = useState(false);
  const active = !dismissed && entry.unread > 0;
  const { first, portraits, remaining, count } = active ? unreadTarget(page, entry, own)
    : { first: undefined, portraits: [], remaining: 0, count: 0 };
  const [retry, setRetry] = useState(false);

  function dismiss() {
    setDismissed(true);
    setAbove(false);
  }

  useEffect(() => {
    if (!active || requested || locating) return;
    const view = viewport.current;
    if (!view) return;
    if (remaining) {
      setAbove(true);
      return;
    }
    const target = view.querySelector<HTMLElement>(`[data-seq="${first}"] .message-content`);
    if (!target) {
      setAbove(false);
      return;
    }
    const observer = new IntersectionObserver(([item]) => {
      if (!item.rootBounds?.height || !item.boundingClientRect.height) return;
      if (item.intersectionRect.height > 0) dismiss();
      else setAbove(item.boundingClientRect.bottom <= item.rootBounds.top);
    }, { root: view });
    observer.observe(target);
    return () => observer.disconnect();
  }, [viewport, first, active, remaining, requested, locating]);

  useLayoutEffect(() => {
    if (!requested) return;
    setRequested(false);
    const view = viewport.current;
    if (!view?.getClientRects().length || remaining) return;
    const row = view.querySelector<HTMLElement>(`.message-row[data-seq="${first}"]`);
    if (row) onJump(row);
    dismiss();
  }, [requested, first, remaining, viewport, onJump]);

  async function jump() {
    if (remaining) {
      setLocating(true);
      let missing = remaining;
      const loaded = await expandOlder(items => {
        missing = unreadTarget({ items, has_more: true }, { ...entry, unread: missing }, own).remaining;
        return !missing;
      });
      setLocating(false);
      setRetry(!loaded);
      if (!loaded) return;
    }
    setRequested(true);
  }

  if (!active || !above || !count) return null;
  const label = locating ? t("Finding first unread message", "正在定位首条未读消息")
    : retry ? t("Retry finding first unread message", "重试定位首条未读消息")
    : t(`Jump to first unread message (${count} unread)`, `跳到首条未读消息（${count} 条未读）`);
  return <button type="button" className="timeline-jump jump-unread" title={label} aria-label={label}
    aria-busy={locating} disabled={locating || (remaining > 0 && loading)} onClick={() => void jump()}>
    <span className="jump-surface" aria-hidden="true">
      <span className={"jump-senders" + (!chat.muted && count >= 10 ? " jump-many" : "")}>
        {portraits.map(person => <PersonAvatar key={person.id} user={person} />)}
        {chat.muted ? <span className="unread-dot" /> : <span className="unread-count">{count > 99 ? "99+" : count}</span>}
      </span>
      {locating ? <LoaderCircle size={20} className="preview-spinner" /> : <JumpGlyph />}
    </span>
  </button>;
}
