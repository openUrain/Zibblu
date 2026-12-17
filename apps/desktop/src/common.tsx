import { AvatarFace } from "./avatar-face";
import { ChevronLeft, X } from "./icons";
import { createContext, useContext, useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState } from "react";
import type { ComponentPropsWithoutRef, CSSProperties, KeyboardEventHandler, ReactNode } from "react";
import { api, errorMessage } from "./api";
import type { Conversation, Directory, Message, Page, User } from "./api";
import { useMobileBack } from "./ios";
import { mobile } from "./platform";
import { actions, appLanguage, t } from "./locale";
import { messageTimeLabel as formatMessageTime } from "./message-time";
import { useWorkspaceImage, WorkspaceImages } from "./workspace-image";

export const ServerClockOffset = createContext(0);

export const People = createContext<Pick<Directory, "remarks" | "avatars"> & { online?: boolean; open?: (user: User) => void }>({ remarks: {}, avatars: {} });

export function displayName(user: User, remarks: Directory["remarks"]) {
  return remarks[user.id] || user.handle;
}

export function PersonAvatar({ user, large, version }: { user: User; large?: boolean; version?: string | null }) {
  const { remarks, avatars, online } = useContext(People);
  const resources = useContext(WorkspaceImages);
  const name = displayName(user, remarks);
  const image = version === undefined ? avatars[user.id] : version;
  const cached = resources && image && image === avatars[user.id] ? { id: user.id, version: image } : undefined;
  return <Avatar name={name} seed={user.id} gender={user.gender} large={large} online={online}
    cached={cached} src={!cached && image ? api.profileImageUrl(user.id, image) : undefined} />;
}

export function GroupAvatar({ chat, large }: { chat: Conversation; large?: boolean }) {
  const members = chat.members.slice(0, 4);
  if (!members.length) return <Avatar seed={chat.id} name={chat.title ?? ""} large={large} />;
  if (members.length === 1) return <PersonAvatar user={members[0]} large={large} />;
  return <span aria-hidden="true" className={"avatar group-avatar" + (large ? " avatar-large" : "")}>
    {members.map(user => <PersonAvatar key={user.id} user={user} />)}
  </span>;
}

const brandUrl = new URL("../src-tauri/icons/icon.svg", import.meta.url).href;

export function Brand({ avatar = false }: { avatar?: boolean }) {
  return <img className={avatar ? "avatar assistant-avatar" : "brand"} src={brandUrl}
    width={42} height={42} alt={avatar ? "" : "Zibblu"} draggable={false} />;
}

export function Avatar({ name, seed, gender, large = false, src, online, cached }: {
  name: string; seed?: string; gender?: User["gender"]; large?: boolean; src?: string; online?: boolean; cached?: { id: string; version: string };
}) {
  const node = useRef<HTMLSpanElement>(null);
  const resources = useContext(WorkspaceImages);
  const [visible, setVisible] = useState(false);
  const key = cached && `avatar/${cached.id}/${cached.version}`;
  useEffect(() => {
    if (!key || !node.current) return;
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting));
    observer.observe(node.current);
    return () => observer.disconnect();
  }, [key]);
  const { url } = useWorkspaceImage(key, cached?.id ?? "", cached?.version, resources?.avatarExpires, Number(online), visible);
  src = url ?? src;
  const [failed, setFailed] = useState<{ src: string; online?: boolean }>();
  return <span ref={node} aria-hidden="true" className={large ? "avatar avatar-large" : "avatar"}>
    {src && (failed?.src !== src || failed.online !== online)
      ? <img src={src} alt="" loading="lazy" onError={() => setFailed({ src, online })} /> : <AvatarFace seed={seed ?? name} gender={gender} />}
  </span>;
}

export function chatName(chat: Conversation, ownId: string, remarks: Directory["remarks"]): string {
  const peer = chat.members.find(member => member.id !== ownId);
  return chat.title ?? (peer ? displayName(peer, remarks) : t("Direct chat", "单聊"));
}

export { startsTimeGroup } from "./message-time";

export const messageTimeLabel = (value: number) => formatMessageTime(value, new Date(), appLanguage());
export const dateTimeLabel = messageTimeLabel;

const fullTime = {
  "zh-CN": new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "short" }),
  en: new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" }),
};

export const fullTimeLabel = (value: number) => fullTime[appLanguage()].format(value);

export function ChatTime({ value, detail }: { value: number; detail?: string }) {
  const label = detail ?? fullTimeLabel(value);
  return <time dateTime={new Date(value).toISOString()} title={label} aria-label={label}>{messageTimeLabel(value)}</time>;
}

export function bytes(value: number): string {
  if (value < 1024) return value + " B";
  if (value < 1024 * 1024) return (value / 1024).toFixed(1) + " KiB";
  return (value / (1024 * 1024)).toFixed(1) + " MiB";
}

export function Blank({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) {
  return <div className="blank"><span className="blank-icon" aria-hidden="true">{icon}</span>
    <h2>{title}</h2>{children}
  </div>;
}

export type SegmentOption<T extends string> = {
  value: T;
  label: ReactNode;
  icon?: ReactNode;
  disabled?: boolean;
};

export function SegmentedControl<T extends string>({ label, value, options, onChange, disabled = false, className = "" }: {
  label: string;
  value?: T;
  options: readonly SegmentOption<T>[];
  onChange: (value: T) => void;
  disabled?: boolean;
  className?: string;
}) {
  const group = useId();
  const activeIndex = options.findIndex(option => option.value === value);
  return <fieldset className={`segmented ${className}`.trim()} disabled={disabled}
    style={{ "--segment-count": options.length, "--segment-index": Math.max(0, activeIndex) } as CSSProperties}
    data-empty={activeIndex < 0 || undefined}>
    <legend className="sr-only">{label}</legend>
    {options.map(option => {
      const active = value === option.value;
      return <label key={option.value} className={"segmented-item" + (active ? " active" : "")}>
        <input type="radio" name={group} checked={active} disabled={disabled || option.disabled}
          onChange={() => onChange(option.value)} />
        {option.icon}
        <span>{option.label}</span>
      </label>;
    })}
  </fieldset>;
}

export function Choice({ children, className = "", type = "checkbox", ...input }: {
  children: ReactNode; className?: string; type?: "checkbox" | "radio";
} & Pick<ComponentPropsWithoutRef<"input">, "checked" | "disabled" | "name" | "onChange">) {
  return <label className={`choice ${className}`}>
    <input type={type} {...input} />
    {children}
  </label>;
}

export function placeDialog(dialog: HTMLDialogElement, x: number, y: number, flip = false) {
  const bounds = document.querySelector(".shell")?.getBoundingClientRect()
    ?? new DOMRect(0, 0, innerWidth, innerHeight);
  const { width, height } = dialog.getBoundingClientRect();
  const left = flip && x + width > bounds.right ? x - width : x;
  const top = flip && y + height > bounds.bottom ? y - height : y;
  dialog.style.margin = "0";
  dialog.style.inset = "auto";
  dialog.style.left = Math.max(bounds.left, Math.min(left, bounds.right - width)) + "px";
  dialog.style.top = Math.max(bounds.top, Math.min(top, bounds.bottom - height)) + "px";
}

// Compact native windows already supply a card and a draggable title bar.
// Substeps replace the card in place and keep native window controls reachable.
export const CompactWindowBar = createContext<ReactNode>(undefined);

export function Dialog({ title, close, children, className, onKeyDown, closeDisabled, mobilePage, visible = true, inactive = false, modal = true, dismissOnBackdrop = false }: {
  title: string; close: () => void; children: ReactNode; className?: string;
  onKeyDown?: KeyboardEventHandler<HTMLDialogElement>; closeDisabled?: boolean; mobilePage?: boolean;
  visible?: boolean; inactive?: boolean; modal?: boolean; dismissOnBackdrop?: boolean;
}) {
  const element = useRef<HTMLDialogElement>(null);
  const drag = useRef<{ x: number; y: number }>(undefined);
  const bar = useContext(CompactWindowBar);
  const inWindow = modal && bar !== undefined;
  const movable = modal && !inWindow && !(mobile && mobilePage);
  useLayoutEffect(() => {
    const dialog = element.current;
    if (!movable || !dialog || !visible) return;
    const clamp = () => {
      if (!dialog.style.left) return;
      const rect = dialog.getBoundingClientRect();
      placeDialog(dialog, rect.left, rect.top);
    };
    window.addEventListener("resize", clamp);
    return () => window.removeEventListener("resize", clamp);
  }, [movable, visible]);
  useLayoutEffect(() => {
    const dialog = element.current;
    if (!dialog || !visible) return;
    if (modal) dialog.showModal();
    else dialog.show();
    return () => dialog?.close();
  }, [visible, modal]);
  useMobileBack(visible ? () => { if (!closeDisabled) close(); } : undefined, 20);
  const page = mobile && mobilePage;
  const back = page || inWindow;
  return <dialog ref={element} inert={!visible || inactive} className={(className ?? "") + (movable ? " formal-dialog" : "") + (page ? " dialog-page" : "") + (inWindow ? " window-dialog" : "")}
    onPointerDown={event => {
      if (!dismissOnBackdrop || closeDisabled || event.target !== event.currentTarget || event.button !== 0) return;
      const box = event.currentTarget.getBoundingClientRect();
      if (event.clientX < box.left || event.clientX >= box.right || event.clientY < box.top || event.clientY >= box.bottom) {
        event.preventDefault();
        close();
      }
    }}
    onCancel={event => { event.preventDefault(); if (!closeDisabled) close(); }}
    onKeyDown={onKeyDown} aria-label={title}>
    {inWindow && bar}
    <div className="dialog-head" onPointerDown={event => {
      if (!movable || event.button !== 0 || !element.current || (event.target as Element).closest("button")) return;
      const bounds = element.current.getBoundingClientRect();
      drag.current = { x: event.clientX - bounds.left, y: event.clientY - bounds.top };
      event.currentTarget.setPointerCapture(event.pointerId);
    }} onPointerMove={event => {
      if (drag.current && element.current) placeDialog(element.current, event.clientX - drag.current.x, event.clientY - drag.current.y);
    }} onLostPointerCapture={() => { drag.current = undefined; }}>
      {!back && <h2>{title}</h2>}
      <button className="icon-button" type="button" aria-label={back ? actions.back : t("Close dialog", "关闭")}
        onClick={close} disabled={closeDisabled}>{back ? <ChevronLeft size={23} /> : <X size={19} />}</button>
      {back && <h2>{title}</h2>}
    </div>
    {page ? <div className="dialog-page-body">{children}</div> : children}
  </dialog>;
}

export function usePage(read: (before?: number) => Promise<Page>, revision: number,
  recalled: ReadonlySet<number>, showRecalled = false, latestAiSeq?: number,
  hidden?: ReadonlySet<number>, revalidateByCount = false, seed?: Page, save?: (page: Page) => void) {
  const [page, setPage] = useState(seed);
  const [failure, setFailure] = useState("");
  const [loading, setLoading] = useState(false);
  const expanding = useRef(false);
  const newest = useRef(seed ? Math.max(0, ...seed.items.map(item => item.seq)) : undefined);
  const [oldestExpanded, setOldestExpanded] = useState<Message>();
  const reviewedAiSeq = useRef(latestAiSeq);
  const [loaded, setLoaded] = useState<{ read: typeof read; revision: number }>();
  const loadedRevision = loaded?.read === read ? loaded.revision : undefined;
  const requestPage = useRef<() => void>(undefined);

  const refreshPage = useEffectEvent(async (current: () => boolean) => {
    const aiChanged = reviewedAiSeq.current !== latestAiSeq;
    const oldest = oldestExpanded;
    const expandedCount = revalidateByCount && oldest ? page?.items.length ?? 0 : 0;
    const previousItems = oldest && !aiChanged && !revalidateByCount && loadedRevision !== revision ? page?.items : undefined;
    const attachments = new Map<number, Message>();
    async function refresh() {
      const next = await read();
      if (previousItems && next.items.length) {
        // Downloads and cache clearing can change local_file anywhere in an expanded history.
        // Jump past text-only ranges and reuse each page for adjacent files.
        const last = next.items.at(-1)!.seq;
        const start = previousItems.findIndex(item => item.seq === last);
        for (let i = start + 1; current() && start >= 0 && i < previousItems.length; i++) {
          const item = previousItems[i];
          if (!item.attachment || item.seq <= 0 || attachments.has(item.seq)
            || hidden?.has(item.seq) || recalled.has(item.seq)) continue;
          const older = await read(previousItems[i - 1].seq);
          for (const message of older.items) if (message.attachment) attachments.set(message.seq, message);
        }
      }
      if ((!aiChanged && !revalidateByCount) || !oldest) return next;
      // File rows can change sequence on publication. Their visible timestamp is not the sort key.
      let cursor = next.items.at(-1);
      while (current() && next.has_more && cursor
        && (revalidateByCount ? next.items.length < expandedCount
          : cursor.created_at > oldest.created_at || (cursor.created_at === oldest.created_at && cursor.seq > oldest.seq))) {
        const older = await read(cursor.seq);
        if (!older.items.length || older.items.at(-1)?.seq === cursor.seq) break;
        next.items.push(...older.items);
        next.has_more = older.has_more;
        cursor = older.items.at(-1);
      }
      return next;
    }
    try {
      const next = await refresh();
      if (!current()) return;
      save?.(next);
      setFailure("");
      setLoaded({ read, revision });
      reviewedAiSeq.current = latestAiSeq;
      if (newest.current === undefined) newest.current = Math.max(0, ...next.items.map(item => item.seq));
      if (!oldest || aiChanged || revalidateByCount) {
        setPage(next);
        return;
      }
      setPage(previous => {
        if (!previous || next.items.length === 0) return next;
        const last = next.items.at(-1)!.seq;
        const lastIndex = previous.items.findIndex(item => item.seq === last);
        return lastIndex < 0 ? next : {
          ...previous,
          items: [...next.items, ...previous.items.slice(lastIndex + 1)
            .filter(item => !item.pending && !hidden?.has(item.seq) && (showRecalled || !recalled.has(item.seq)))
            .map(item => attachments.get(item.seq) ?? item)],
        };
      });
    } catch (error) { if (current()) setFailure(errorMessage(error)); }
  });

  // A busy second conversation may change the global revision faster than SQLite can answer.
  // Complete the in-flight read and combine intervening refreshes. A new query discards it.
  useEffect(() => {
    let current = true;
    let running = false;
    let pending = false;
    requestPage.current = async () => {
      pending = true;
      if (running) return;
      running = true;
      while (current && pending) {
        pending = false;
        await refreshPage(() => current);
      }
      running = false;
    };
    return () => { current = false; requestPage.current = undefined; };
  }, [read, oldestExpanded]);
  useEffect(() => {
    requestPage.current?.();
  }, [read, revision, recalled, showRecalled, latestAiSeq, oldestExpanded, hidden, revalidateByCount, save]);

  async function expandOlder(until?: (batch: Message[]) => boolean) {
    const last = page?.items.at(-1);
    if (!last || expanding.current) return false;
    const query = requestPage.current;
    const cursor = last.seq;
    expanding.current = true;
    setLoading(true);
    try {
      const next = await read(cursor);
      let batch = next;
      const seen = new Set([cursor]);
      while (until && query === requestPage.current && batch.has_more && batch.items.length && !until(batch.items)) {
        const before = batch.items.at(-1)!.seq;
        if (seen.has(before)) break;
        seen.add(before);
        batch = await read(before);
        const lastItem = batch.items.at(-1);
        if (!lastItem || seen.has(lastItem.seq)) {
          next.has_more = false;
          break;
        }
        next.items.push(...batch.items);
        next.has_more = batch.has_more;
      }
      if (query !== requestPage.current) return false;
      setFailure("");
      setOldestExpanded(next.items.at(-1) ?? last);
      setPage(previous => previous?.items.at(-1)?.seq === cursor
        ? { items: [...previous.items, ...next.items], has_more: next.has_more } : previous);
      return true;
    } catch (error) {
      if (query === requestPage.current) setFailure(errorMessage(error));
      return false;
    }
    finally { expanding.current = false; setLoading(false); }
  }
  const visible = page && (recalled.size || hidden?.size || page.items.some(item => item.recalled || item.expired)) ? {
    ...page,
    items: showRecalled
      ? page.items.filter(item => !hidden?.has(item.seq)).map(item =>
        item.recalled || recalled.has(item.seq)
          ? { ...item, recalled: true, text: null, attachment: null, ai_sources: undefined, reply_to: undefined }
          : item.expired && item.ai_sources ? { ...item, ai_sources: undefined } : item)
      : page.items.filter(item => !item.recalled && !recalled.has(item.seq) && !hidden?.has(item.seq)),
  } : page;
  async function older() { await expandOlder(); }
  return { page: visible, failure, loading, older, expandOlder, newestAtOpen: newest.current, loadedRevision };
}
