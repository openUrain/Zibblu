import { builtinAssistantId } from "./ai-api";
import type { Conversation } from "./api";
import type { MenuItem } from "./context-menu";
import { t } from "./locale";

export type ChatListConversation = Conversation & {
  pinned?: boolean;
  manual_unread?: boolean;
  muted?: boolean;
};

export function buildChatContextMenu(
  chat: ChatListConversation,
  options: {
    desktop: boolean;
    onPin: (pinned: boolean) => void;
    onRead: (unread: boolean) => void;
    onMute: (muted: boolean) => void;
    onPopout: () => void;
    onHide: () => void;
    onDelete: () => void;
  },
): MenuItem[] {
  const pinned = Boolean(chat.pinned);
  const unread = chat.unread > 0 || Boolean(chat.manual_unread);
  const muted = Boolean(chat.muted);
  const assistant = chat.id === builtinAssistantId;

  return [
    {
      label: pinned ? t("Unpin chat", "取消置顶") : t("Pin chat", "置顶聊天"),
      action: () => options.onPin(!pinned),
    },
    ...(assistant ? [] : [{
      label: unread ? t("Mark as read", "标为已读") : t("Mark as unread", "标为未读"),
      action: () => options.onRead(!unread),
    },
    {
      label: muted ? t("Unmute chat", "取消免打扰") : t("Mute chat", "消息免打扰"),
      action: () => options.onMute(!muted),
    }]),
    ...(options.desktop ? [{
      label: t("Open in a new window", "独立窗口显示"),
      divider: true,
      action: options.onPopout,
    }] : []),
    ...(assistant ? [] : [{ label: t("Hide chat", "隐藏聊天"), divider: !options.desktop, action: options.onHide }]),
    {
      label: t("Delete chat", "删除聊天"),
      divider: true,
      danger: true,
      action: options.onDelete,
    },
  ];
}

// The search field precedes result 0. Keep Enter on a focused button native.
export function chatSearchKey(event: KeyboardEvent, count: number, index: number) {
  if (event.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  if (event.key === "Escape") return "clear";
  if (!count) return;
  if (event.key === "Enter" && index < 0 && !event.repeat) return count === 1 ? "open" : 0;
  if (event.key === "ArrowDown") return Math.min(index + 1, count - 1);
  if (event.key === "ArrowUp") return index < 0 ? count - 1 : index - 1;
}

export function sortConversationsForDisplay<T extends ChatListConversation>(chats: readonly T[]): T[] {
  return [...chats].sort((a, b) => {
    const pinnedDiff = Number(Boolean(b.pinned)) - Number(Boolean(a.pinned));
    if (pinnedDiff !== 0) return pinnedDiff;
    const activityDiff = b.activity_at - a.activity_at;
    if (activityDiff !== 0) return activityDiff;
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
}
