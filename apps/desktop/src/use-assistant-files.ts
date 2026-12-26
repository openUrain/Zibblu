import { useClipboardFileCheck } from "./composer-input";
import { useLayoutEffect, useRef, useState } from "react";
import type { ClipboardEvent, KeyboardEvent } from "react";
import { ai, builtinAssistantId, type AiFile } from "./ai-api";
import { api } from "./api";
import { useAiTerms } from "./ai-terms";
import { t } from "./locale";
import { windows } from "./window-chrome";

type Draft = { view: string; draft: string };

// A separate, single-use native view keeps files out of all conversation drafts.
export function useAssistantFiles(owner: string, disabled: boolean, fail: (error: unknown) => void) {
  const notice = useAiTerms();
  const [files, setFiles] = useState<AiFile[]>([]);
  const [reading, setReading] = useState(false);
  const current = useRef<Draft | undefined>(undefined);
  const locked = useRef(false);
  const clipboard = useClipboardFileCheck();
  const epoch = useRef(0);

  function clear() {
    const entry = current.current;
    current.current = undefined;
    clipboard.current = undefined;
    epoch.current += 1;
    locked.current = false;
    setReading(false);
    setFiles([]);
    if (entry) void ai.closeView(entry.view).catch(() => {});
  }

  useLayoutEffect(() => clear, [owner]);

  async function add(ticket?: string, pasted?: File[]) {
    if (locked.current || disabled) {
      if (ticket) void api.cancelAttachmentOffer(ticket).catch(() => {});
      if (disabled) fail(t("Finish the current action or turn off web search to add files.", "请先完成当前操作或关闭联网搜索，再添加文件。"));
      return;
    }
    locked.current = true;
    const attempt = epoch.current;
    setReading(true);
    try {
      await notice();
      if (attempt !== epoch.current) return;
      if (pasted && files.length + pasted.length > 3) throw new Error("Select up to three files.");
      let entry = current.current;
      if (!entry) {
        entry = { view: crypto.randomUUID(), draft: crypto.randomUUID() };
        await ai.openView(entry.view, builtinAssistantId);
        try {
          if (attempt !== epoch.current) return;
          await ai.begin(entry.view, entry.draft);
          if (attempt !== epoch.current) return;
          current.current = entry;
        } finally {
          if (current.current !== entry) void ai.closeView(entry.view);
        }
      }
      if (pasted) {
        for (const file of pasted) {
          if (file.size > 32 * 1024 * 1024) throw new Error("The document exceeds the processing limits.");
          const bytes = await file.arrayBuffer();
          if (current.current !== entry) return;
          const picked = await ai.pasteFile(entry.view, entry.draft, file.name, bytes);
          if (current.current !== entry) return;
          setFiles(old => [...old, ...picked]);
        }
      } else {
        const picked = await ai.pickFile(entry.view, entry.draft, ticket);
        if (current.current === entry) setFiles(old => [...old, ...picked]);
      }
    } catch (error) {
      if (attempt === epoch.current) fail(error);
    } finally {
      if (ticket) void api.cancelAttachmentOffer(ticket).catch(() => {});
      if (attempt === epoch.current) {
        locked.current = false;
        setReading(false);
      }
    }
  }

  useLayoutEffect(() => {
    function drop(event: Event) {
      if (event.defaultPrevented) return;
      event.preventDefault();
      void add((event as CustomEvent<string>).detail);
    }
    window.addEventListener("zibblu-ai-drop", drop);
    return () => window.removeEventListener("zibblu-ai-drop", drop);
  });

  async function remove(file: AiFile) {
    const entry = current.current;
    if (locked.current || !entry || disabled) return;
    try {
      await ai.removeFile(entry.view, entry.draft, file.id);
      if (current.current === entry) setFiles(old => old.filter(item => item.id !== file.id));
    } catch (error) { fail(error); }
  }

  async function nativeFiles() {
    if (!windows || disabled || locked.current) return false;
    const attempt = epoch.current;
    try {
      const offer = await api.offerClipboardFiles();
      if (!offer) return false;
      if (epoch.current === attempt) await add(offer.ticket);
      else void api.cancelAttachmentOffer(offer.ticket);
      return true;
    } catch (error) { fail(error); return true; }
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (windows && event.nativeEvent.isTrusted && event.ctrlKey && !event.altKey && !event.shiftKey
        && event.key.toLowerCase() === "v" && !event.repeat) {
      clipboard.current = nativeFiles();
    }
  }
  async function onPaste(event: ClipboardEvent<HTMLTextAreaElement>) {
    const pasted = Array.from(event.clipboardData.files);
    if (!pasted.length) return;
    event.preventDefault();
    // Browser files already belong to this paste. Never read a different,
    // possibly newer clipboard entry when the keydown request has settled.
    const pending = clipboard.current;
    clipboard.current = undefined;
    if (!pending || !(await pending)) await add(undefined, pasted);
  }
  async function pasteClipboard() {
    if (await nativeFiles()) return;
    try {
      const bytes = await api.readClipboardImage();
      if (bytes.byteLength) await add(undefined, [new File([bytes], "image.png", { type: "image/png" })]);
      else fail(t("Nothing to paste.", "没有可粘贴的内容。"));
    } catch (error) { fail(error); }
  }

  return {
    files, reading, add, remove, clear, onKeyDown, onPaste, pasteClipboard,
    selection: current.current && files.length ? { ...current.current, files: files.map(file => file.id) } : undefined,
  };
}
