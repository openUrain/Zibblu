import { createContext, Fragment, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import { ClipboardPaste, Copy, TextCursorInput } from "./icons";
import { api, errorMessage } from "./api";
import { useMobileBack } from "./ios";
import { mobile } from "./platform";
import { LanguageContext, t } from "./locale";

const windows = navigator.userAgent.includes("Windows");

export function copyText(text: string) {
  return mobile || windows ? api.copyText(text) : navigator.clipboard.writeText(text);
}

export type MenuItem = { id?: string; label: string; detail?: string; action: () => void; disabled?: boolean; checked?: boolean; icon?: ReactNode; divider?: boolean; danger?: boolean };
export function menuItemName({ label, detail }: Pick<MenuItem, "label" | "detail">) {
  return detail ? label + " · " + detail : label;
}

export function moveMenuFocus(panel: HTMLElement, key: string) {
  const items = Array.from(panel.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
  if (!items.length) return;
  const index = items.indexOf(panel.ownerDocument.activeElement as HTMLButtonElement);
  const last = items.length - 1;
  let next: number;
  switch (key) {
    case "Home": next = 0; break;
    case "End": next = last; break;
    case "ArrowDown": next = index === last ? 0 : index + 1; break;
    case "ArrowUp": next = index <= 0 ? last : index - 1; break;
    default: return;
  }
  const item = items[next];
  // Only scroll the menu. Its anchor can be inside another scrollable dialog or timeline.
  item.focus({ preventScroll: true });
  if (panel.scrollHeight <= panel.clientHeight) return;
  const top = item.offsetTop;
  const bottom = top + item.offsetHeight;
  if (top < panel.scrollTop) panel.scrollTop = top;
  else if (bottom > panel.scrollTop + panel.clientHeight) panel.scrollTop = Math.min(top, bottom - panel.clientHeight);
}

export function MenuItems({ items, choose }: { items: MenuItem[]; choose: (item: MenuItem) => void }) {
  return items.map((item, index) => <Fragment key={item.id ?? index}>
    {item.divider && <div className="menu-separator" role="separator" />}
    <button type="button" role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={item.checked}
      aria-label={item.detail ? menuItemName(item) : undefined}
      className={item.danger ? "danger" : undefined} disabled={item.disabled} onClick={() => choose(item)}>
      {item.icon}{item.detail ? <span className="app-menu-detail"><bdi>{item.label}</bdi><small dir="auto">{item.detail}</small></span> : item.label}
    </button>
  </Fragment>);
}

type Menu = { x: number; y: number; anchorTop?: number; anchor: HTMLElement; items: MenuItem[]; restoreFocus: HTMLElement | null; isCurrent: () => boolean };

// A row can stay mounted after a recall or a transfer update. A menu belongs
// to the exact set of actions available when the user first pressed the row.
export function captureMenuTarget(anchor: HTMLElement) {
  const row = anchor.closest<HTMLElement>("[data-menu-state]");
  const snapshot = row?.dataset.menuState;
  return () => anchor.isConnected && (!row || (row.contains(anchor) && row.dataset.menuState === snapshot));
}
const OpenMenu = createContext<(anchor: HTMLElement, items: MenuItem[], point?: { x: number; y: number }) => void>(() => {});
const OpenEditMenu = createContext<(event: MouseEvent<HTMLElement>, pasteAttachment: () => Promise<void>) => void>(() => {});
const MenuAnchor = createContext<HTMLElement | undefined>(undefined);
export const useMenu = () => useContext(OpenMenu);
export const useEditMenu = () => useContext(OpenEditMenu);
export const useMenuAnchor = () => useContext(MenuAnchor);

export function clearMessageSelectionOnBlank(event: React.PointerEvent<HTMLElement>) {
  if (!windows || event.button !== 0 || !event.isPrimary || !(event.target instanceof Element)
    || !event.target.matches(".timeline, .messages, .message-row, .message-body, .message-content, .message-meta")) return;
  const selection = window.getSelection();
  if (selection && !selection.isCollapsed && event.currentTarget.contains(selection.anchorNode)
    && event.currentTarget.contains(selection.focusNode)) selection.removeAllRanges();
}

export function useRowMenu<T extends HTMLElement = HTMLButtonElement>() {
  const open = useMenu();
  const press = useRef<{ target: HTMLElement; x: number; y: number; timer: number; opened: boolean }>(undefined);
  const release = () => { window.clearTimeout(press.current?.timer); };
  useEffect(() => release, []);

  return (items: MenuItem[] | ((anchor: T) => MenuItem[])): React.HTMLAttributes<T> => ({
    onContextMenu(event) {
      event.preventDefault();
      event.stopPropagation();
      if (press.current?.opened && press.current.target === event.currentTarget) return;
      open(event.currentTarget, typeof items === "function" ? items(event.currentTarget) : items,
        event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
    },
    onPointerDown(event) {
      release();
      press.current = undefined;
      if (event.pointerType !== "touch") return;
      const target = event.currentTarget;
      const isCurrent = captureMenuTarget(target);
      const x = event.clientX;
      const y = event.clientY;
      const timer = window.setTimeout(() => {
        if (!press.current || !isCurrent()) return;
        press.current.opened = true;
        open(target, typeof items === "function" ? items(target) : items, { x, y });
      }, 480);
      press.current = { target, x, y, timer, opened: false };
    },
    onPointerMove(event) {
      const active = press.current;
      if (active && Math.hypot(active.x - event.clientX, active.y - event.clientY) > 10) release();
    },
    onPointerUp: release,
    onPointerCancel: release,
    onPointerLeave: release,
    onClickCapture(event) {
      if (event.detail && press.current?.opened && press.current.target === event.currentTarget) {
        event.preventDefault();
        event.stopPropagation();
        press.current = undefined;
      }
    },
  });
}

export function DesktopMenus({ children }: { children: ReactNode }) {
  const [menu, setMenu] = useState<Menu>();
  const [navigation, setNavigation] = useState<"pointer" | "keyboard">();
  const [failure, setFailure] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const language = useContext(LanguageContext);
  useEffect(() => { setMenu(undefined); }, [language]);

  function open(anchor: HTMLElement, items: MenuItem[], point?: { x: number; y: number }) {
    setFailure("");
    if (menu?.anchor === anchor && !point) { close(true); return; }
    if (!items.some(item => !item.disabled)) { setMenu(undefined); return; }
    setNavigation(undefined);
    const rect = anchor.getBoundingClientRect();
    setMenu({
      x: point?.x ?? rect.left, y: point?.y ?? rect.bottom + 4,
      anchorTop: point ? undefined : rect.top, anchor, items, isCurrent: captureMenuTarget(anchor),
      restoreFocus: anchor.matches("button") ? anchor
        : document.activeElement instanceof HTMLElement ? document.activeElement : null,
    });
  }

  function close(restore = false) {
    setMenu(undefined);
    if (restore) menu?.restoreFocus?.focus({ preventScroll: true });
  }
  useMobileBack(menu ? () => close(true) : undefined, 30);

  useLayoutEffect(() => {
    const element = panel.current;
    if (!menu || !element) return;
    element.style.left = Math.max(8, Math.min(menu.x, window.innerWidth - element.offsetWidth - 8)) + "px";
    const top = menu.anchorTop !== undefined && menu.y + element.offsetHeight + 8 > window.innerHeight
      ? Math.max(8, menu.anchorTop - element.offsetHeight - 4)
      : Math.max(8, Math.min(menu.y, window.innerHeight - element.offsetHeight - 8));
    element.style.top = top + "px";
    element.scrollTop = 0;
    moveMenuFocus(element, "Home");
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const outside = (event: PointerEvent) => {
      const path = event.composedPath();
      if (panel.current && path.includes(panel.current)) return;
      // Only a toggle button can close itself on click. A message may span the
      // entire row and must never count as part of its right-click menu.
      if (menu.anchorTop !== undefined && menu.anchor.matches("button") && path.includes(menu.anchor)) return;
      setMenu(undefined);
    };
    const reposition = (event: Event) => {
      if (panel.current && event.composedPath().includes(panel.current)) return;
      if (!menu.anchor.isConnected || (event.target instanceof Node && event.target.contains(menu.anchor))) {
        setMenu(undefined);
      }
    };
    const dismiss = () => setMenu(undefined);
    const watch = new MutationObserver(() => {
      if (!menu.isCurrent()) dismiss();
    });
    watch.observe(document.body, { childList: true, subtree: true, attributeFilter: ["data-menu-state"] });
    if (!menu.isCurrent()) dismiss();
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("blur", dismiss);
    window.addEventListener("resize", dismiss);
    window.addEventListener("scroll", reposition, true);
    return () => {
      watch.disconnect();
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("scroll", reposition, true);
    };
  }, [menu]);

  function context(event: MouseEvent<HTMLElement>, pasteAttachment?: () => Promise<void>) {
    if (event.defaultPrevented || !(event.target instanceof Element)) return;
    const target = event.target instanceof HTMLElement ? event.target : event.target.parentElement ?? event.currentTarget;
    const privateChat = !!target.closest(".private-chat");
    const field = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement ? target : undefined;
    if (!windows && field && !privateChat) return;
    event.preventDefault();
    const editable = field && !field.readOnly && !field.disabled
      && (field instanceof HTMLTextAreaElement || /^(text|search|url|tel|email|password)$/.test(field.type));
    const password = field instanceof HTMLInputElement && (field.type === "password" || field.hasAttribute("data-password"));
    const start = field?.selectionStart ?? null;
    const end = field?.selectionEnd ?? null;
    const items: MenuItem[] = [];
    if (!privateChat && !password) {
      const text = field ? start !== null && end !== null ? field.value.slice(start, end) : "" : window.getSelection()?.toString();
      if (text) items.push({
        label: t("Copy", "复制"), icon: <Copy size={15} />,
        action: () => { void copyText(text).catch(error => setFailure(errorMessage(error))); },
      });
    }
    if (editable && windows) items.push({
      label: t("Paste", "粘贴"), icon: <ClipboardPaste size={15} />, action: () => {
        field.focus({ preventScroll: true });
        if (start !== null && end !== null) field.setSelectionRange(start, end);
        void api.pasteText().then(value => {
          if (!field.isConnected || document.activeElement !== field) return;
          if (value === null) {
            if (pasteAttachment) return pasteAttachment();
            setFailure(t("Use Ctrl+V to paste an image.", "按 Ctrl+V 粘贴图片。"));
            return;
          }
          document.execCommand("insertText", false, value);
        }).catch(error => setFailure(errorMessage(error)));
      },
    });
    if (editable || (field && start !== null && !privateChat)) {
      items.push({ label: t("Select all", "全选"), icon: <TextCursorInput size={15} />, action: () => field.select() });
    }
    open(target, items,
      event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
  }

  return <OpenMenu.Provider value={open}><OpenEditMenu.Provider value={context}><MenuAnchor.Provider value={menu?.anchor}><div onContextMenu={context}>
    {children}
    {failure && createPortal(<div className="clipboard-error inline-error" role="alert">
      {failure}<button type="button" className="text-button" onClick={() => setFailure("")}>{t("Dismiss", "关闭")}</button>
    </div>, document.querySelector("dialog[open], .private-chat") ?? document.body)}
    {menu && createPortal(<div className="app-menu" ref={panel} role="menu" aria-label={t("Actions", "操作")} tabIndex={-1} data-navigation={navigation}
      onPointerDownCapture={() => setNavigation("pointer")}
      onPointerEnter={() => setNavigation("pointer")} onPointerMove={() => setNavigation("pointer")}
      onContextMenu={event => { event.preventDefault(); event.stopPropagation(); }}
      onKeyDown={event => {
        if (event.key === "Escape" || event.key === "Tab") {
          if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); }
          close(true);
        }
        if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
          event.preventDefault();
          setNavigation("keyboard");
          moveMenuFocus(event.currentTarget, event.key);
        }
      }}>
      <MenuItems items={menu.items} choose={item => { close(true); if (menu.isCurrent()) item.action(); }} />
    </div>, menu.anchor.closest("dialog, .private-chat") ?? document.body)}
  </div></MenuAnchor.Provider></OpenEditMenu.Provider></OpenMenu.Provider>;
}
