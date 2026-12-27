import { useEffect, useRef, useState } from "react";
import type { WebSource } from "./ai-api";
import { ArrowUpRight, ChevronDown } from "./icons";
import { t } from "./locale";
import { RichLink } from "./rich-links";
import { safeWebUrl } from "./rich-markdown";
import { usePopupDismiss } from "./use-popup-dismiss";

function SearchLens({ size = 21 }: { size?: number }) {
  return <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor"
    strokeWidth="2" strokeLinecap="round" aria-hidden="true">
    <circle cx="10.35" cy="10.35" r="7.65" />
    <path d="m16 16 5.25 5.25" strokeWidth="2.5" />
    <path className="lens-glint" d="M6.4 10.1a4 4 0 0 1 3.7-3.7" strokeWidth="1.6" />
  </svg>;
}

export function WebSearchButton({ enabled, supported, attached, busy, onToggle }: {
  enabled: boolean; supported: boolean; attached: boolean; busy: boolean; onToggle: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [hint, setHint] = useState<false | "hover" | "focus" | "tap">(false);
  usePopupDismiss(!!hint, root, setHint);
  useEffect(() => {
    if (!hint) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setHint(false);
    };
    document.addEventListener("keydown", escape);
    const timer = hint === "tap" ? window.setTimeout(() => setHint(false), 3200) : undefined;
    return () => {
      document.removeEventListener("keydown", escape);
      window.clearTimeout(timer);
    };
  }, [hint]);
  const label = t("Search the web", "联网搜索");
  const reason = !supported ? t("This model doesn’t support web search.", "当前模型不支持联网搜索")
    : attached ? t("Detach chats to search the web.", "移除关联的聊天后可联网搜索")
    : t("One question · Review generated search terms before sending", "仅本次提问 · 生成的搜索词会先请你确认");
  return <div ref={root} className="search-web-tool" data-hint={hint || undefined}
    onPointerEnter={event => { if (event.pointerType === "mouse" && !busy) setHint(previous => previous || "hover"); }}
    onPointerLeave={() => setHint(previous => previous === "hover" ? false : previous)}>
    <button type="button" className="icon-button composer-tool" disabled={busy}
      aria-label={label} aria-description={reason} aria-pressed={enabled} aria-disabled={busy || !supported || attached}
      onFocus={event => { if (event.currentTarget.matches(":focus-visible")) setHint("focus"); }}
      onBlur={() => setHint(false)}
      onClick={() => {
        if (busy) return;
        if (supported && !attached) onToggle();
        setHint(enabled ? false : "tap");
      }}>
      <SearchLens />
    </button>
    <span className="web-tool-hint" aria-hidden="true"><b>{label}</b>{reason}</span>
  </div>;
}

export function WebSources({ sources }: { sources?: WebSource[] }) {
  if (!sources?.length) return null;
  const unique = new Map<string, string>();
  for (const source of sources) {
    const href = safeWebUrl(source.url);
    if (href && !unique.has(href)) unique.set(href, source.title);
  }
  if (!unique.size) return null;
  return <details className="assistant-sources">
    <summary><SearchLens size={15} />{t("Sources", "来源")} · {unique.size}<ChevronDown size={13} aria-hidden /></summary>
    <ol>{Array.from(unique, ([href, title], index) => {
      const domain = new URL(href).host;
      return <li key={href}>
        <RichLink source={href} privateRoom={false}>
          <span aria-hidden="true">{index + 1}</span>
          <span><bdi dir="auto">{title || domain}</bdi><small dir="ltr">{domain}</small></span>
          <ArrowUpRight size={14} aria-hidden="true" />
        </RichLink>
      </li>;
    })}</ol>
  </details>;
}
