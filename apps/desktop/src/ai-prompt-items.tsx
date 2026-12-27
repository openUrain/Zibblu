import { useContext, useEffect, useRef, useState } from "react";
import { ai, type AiPrompt, type AiPromptChat, type AiPromptFile } from "./ai-api";
import { errorMessage, type Conversation } from "./api";
import { Avatar, GroupAvatar, People, PersonAvatar, chatName } from "./common";
import { decimalSize } from "./file-labels";
import { FileIcon, FileName } from "./files";
import { MessageSquare } from "./icons";
import { t } from "./locale";

function PromptFile({ file, conversation, prompt }: { file: AiPromptFile; conversation: string; prompt: string }) {
  const node = useRef<HTMLDivElement>(null);
  const [thumbnail, setThumbnail] = useState<string | null>();
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!file.has_thumbnail || !node.current) return;
    let active = true;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      observer.disconnect();
      void ai.promptThumbnail(conversation, prompt, file.id).then(url => {
        if (active) setThumbnail(url?.startsWith("data:image/png;base64,") ? url : null);
      }, () => { if (active) setThumbnail(null); });
    }, { rootMargin: "320px" });
    observer.observe(node.current);
    return () => { active = false; observer.disconnect(); };
  }, [conversation, prompt, file.id, file.has_thumbnail]);

  async function open() {
    if (opening) return;
    setOpening(true);
    setError("");
    try { await ai.openPromptFile(conversation, prompt, file.id); }
    catch (e) { setError(errorMessage(e)); }
    finally { setOpening(false); }
  }

  const reuse = t("Select the file again to ask about it.", "再次提问时请重新选择文件。");
  const label = t("Open", "打开") + " " + file.name + " · " + decimalSize(file.size) + " · " + reuse;
  const image = file.has_thumbnail && thumbnail !== null;
  return <div ref={node} className={image ? "chat-media ai-prompt-media" : "shared-file chat-file-card"}>
    {image ? <button type="button" className="media-tile" aria-label={label} title={file.name + " · " + reuse}
      aria-busy={opening} aria-disabled={opening} onClick={open} data-fit-image="" data-ready={thumbnail ? "" : undefined}>
      {thumbnail && <img src={thumbnail} alt="" draggable={false} onError={() => setThumbnail(null)} />}
    </button> : <button type="button" className="file-main" aria-label={label} title={file.name + " · " + reuse}
      aria-busy={opening} aria-disabled={opening} onClick={open}>
      <span className="file-info">
        <FileName name={file.name} />
        <small>{decimalSize(file.size)}</small>
      </span>
      <FileIcon file={{ name: file.name, kind: "file" }} />
    </button>}
    {error && <p className="inline-error" role="alert">{error}</p>}
  </div>;
}

function ChatStack({ chats, chat, own }: { chats: AiPromptChat[]; chat?: Conversation; own: string }) {
  const { remarks } = useContext(People);
  const first = chats[0];
  const name = chat ? chatName(chat, own, remarks) : first.name;
  const peer = chat?.members.find(member => member.id !== own);
  const count = chats.length;
  const label = count === 1 ? t("Linked chat", "关联会话") : t(`${count} chats`, `${count} 个会话`);
  // Only the first chat is presented. The layers are decorative, with no tab or switch action.
  return <div className="ai-chat-stack" role="group" aria-label={label + " · " + name}>
    {count > 2 && <span className="ai-chat-back" aria-hidden="true" />}
    {count > 1 && <span className="ai-chat-back" aria-hidden="true" />}
    <div className="ai-chat-front">
      {chat?.title ? <GroupAvatar chat={chat} /> : peer ? <PersonAvatar user={peer} /> : <Avatar name={name} seed={first.id} />}
      <div>
        <bdi title={name}>{name}</bdi>
        <small><MessageSquare size={13} aria-hidden="true" />{label}</small>
      </div>
    </div>
  </div>;
}

export function PromptItems({ prompt, conversations, own }: {
  prompt: AiPrompt; conversations?: Conversation[]; own: string;
}) {
  const { files = [], chats = [] } = prompt;
  if (!files.length && !chats.length) return null;
  return <div className="ai-prompt-items">
    {files.map(file => <PromptFile key={file.id} file={file} conversation={prompt.conversation_id} prompt={prompt.id} />)}
    {!!chats.length && <ChatStack chats={chats} chat={conversations?.find(chat => chat.id === chats[0].id)} own={own} />}
  </div>;
}
