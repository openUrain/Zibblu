import { useId, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, errorMessage } from "./api";
import type { Directory, Profile, Session } from "./api";
import { Dialog, PersonAvatar } from "./common";
import { copyText } from "./context-menu";
import { FloatingField } from "./floating-field";
import { AtSign, Check, Copy, LoaderCircle, Search, X } from "./icons";
import { phone } from "./ios";
import { actions, t } from "./locale";
import { ProfileIdentity } from "./profile";
import { QrContent } from "./qr";
import { contactStatus, lookupHandle } from "./contact-request";
import "./add-contact.css";

function OwnHandle({ session }: { session: Session }) {
  const [copied, setCopied] = useState(false);
  const [failure, setFailure] = useState("");
  const { user } = session;
  const label = t("Copy my username", "复制我的账号");
  return <div className="contact-self">
    {phone
      ? <QrContent code={{ kind: "contact", name: t("My QR code", "我的二维码"), value: user.handle, accountId: user.id }} server={session.server} />
      : <div className="contact-cards" aria-hidden="true">
        <svg viewBox="0 0 208 108" fill="none">
          <g transform="rotate(-14 85 56)">
            <rect x="28" y="18" width="110" height="70" rx="12" fill="#b9dafa" />
            <path d="M39 35h30m-30 10h18" stroke="#fff" strokeWidth="4" strokeLinecap="round" />
          </g>
          <g transform="rotate(8 120 52)">
            <rect x="62" y="20" width="116" height="74" rx="13" fill="#f3f8ff" stroke="#cee3fd" strokeWidth="2" />
            <path d="M123 51h39m-39 10h24" stroke="#82b8f7" strokeWidth="5" strokeLinecap="round" />
            <path d="M171 7v16m-8-8h16" stroke="#2481ed" strokeWidth="5" strokeLinecap="round" />
          </g>
        </svg>
        <PersonAvatar user={user} />
      </div>}
    <span className="muted">{phone ? t("My QR code", "我的二维码") : t("My username", "我的账号")}</span>
    <button type="button" className="contact-copy" title={label}
      aria-label={label + " @" + user.handle} onClick={async () => {
        setFailure("");
        try { await copyText(user.handle); setCopied(true); }
        catch (error) { setCopied(false); setFailure(errorMessage(error)); }
      }}>
      <bdi>@{user.handle}</bdi>{copied ? <Check size={16} /> : <Copy size={16} />}
    </button>
    <span role="status" className="sr-only">{copied && t("Username copied", "已复制账号")}</span>
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </div>;
}

export function AddContact({ session, directory, refresh, close }: {
  session: Session; directory: Directory; refresh: () => Promise<void>; close: () => void;
}) {
  const [handle, setHandle] = useState("");
  const [profile, setProfile] = useState<Profile>();
  const [failure, setFailure] = useState("");
  const [searching, setSearching] = useState(false);
  const [sending, setSending] = useState(false);
  const [queued, setQueued] = useState<ReadonlySet<string>>(() => new Set());
  const input = useRef<HTMLInputElement>(null);
  const applicationId = useId();
  const lookup = useRef(0);
  const username = lookupHandle(handle);
  const status = profile && contactStatus(profile, directory, session.user.id, queued);
  const notice = status === "contact" ? t("Already in your contacts", "已是联系人")
    : status === "own" ? t("This is your account", "这是你的账号")
    : status === "outgoing" ? t("Request sent · Awaiting approval", "申请已发送，等待通过")
    : status === "incoming" ? t("Request received · See Contacts", "已收到对方的申请，可在联系人中处理")
    : status === "queued" ? t("Request queued", "申请等待发送") : undefined;
  function change(value: string) {
    ++lookup.current;
    setHandle(value.replace(/^@/, ""));
    setProfile(undefined);
    setFailure("");
    setSearching(false);
  }
  async function find(event: FormEvent) {
    event.preventDefault();
    if (!username || searching || sending || profile) return;
    const request = ++lookup.current;
    setSearching(true);
    setFailure("");
    try {
      const user = await api.findUser(username);
      if (request !== lookup.current) return;
      const result = await api.profile(user.id);
      if (request !== lookup.current) return;
      if (result.profile.user.id !== user.id) {
        setFailure(t("Account changed. Search again.", "账号有变动，请重新搜索。"));
        return;
      }
      setProfile(result.profile);
    } catch (error) {
      if (request === lookup.current) setFailure(errorMessage(error));
    } finally {
      if (request === lookup.current) setSearching(false);
    }
  }
  async function send(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (sending || !profile || status !== "stranger") return;
    const greeting = String(new FormData(event.currentTarget).get("greeting") ?? "");
    setSending(true);
    setFailure("");
    try {
      await api.addContact(profile.user.id, greeting);
      setQueued(previous => new Set(previous).add(profile.user.id));
      void refresh();
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setSending(false); }
  }
  const clear = t("Clear search", "清空搜索");
  const search = failure && !profile ? actions.retry : t("Search", "搜索");
  return <Dialog className="add-friend" title={t("Add contact", "添加联系人")}
    mobilePage close={close} closeDisabled={sending}>
    <form className="contact-lookup" onSubmit={find} role="search">
      <FloatingField fieldClass="search" label={t("Username", "账号")} prefixIcon={<AtSign size={17} />}
        ref={input} value={handle} autoComplete="off" spellCheck={false} autoCapitalize="none" inputMode="search" enterKeyHint="search"
        onChange={event => change(event.target.value)} maxLength={33} required readOnly={sending} autoFocus={!phone}
        trailingAction={profile || searching
          ? <button key="clear" type="button" className="icon-button" title={clear} aria-label={clear} disabled={sending}
            onClick={() => { change(""); input.current?.focus(); }}><X size={17} /></button>
          : <button key="search" type="submit" className="icon-button" title={search} aria-label={search}
            disabled={!username}><Search size={19} /></button>} />
    </form>
    <div className="contact-result" aria-busy={searching}>
      {profile ? <>
        <ProfileIdentity user={profile.user} profile={profile}
          cover={profile.cover && (status === "own" || status === "contact") ? api.profileImageUrl(profile.user.id, profile.cover) : undefined} />
        <span role="status" className="sr-only">{t("Found ", "找到 ")}@{profile.user.handle}</span>
        {notice ? <p className="contact-info" role="status">{notice}</p>
          : <form id={applicationId} onSubmit={send} className="contact-application">
            <FloatingField multiline name="greeting" label={t("Verification message", "验证消息")}
              maxLength={200} rows={2} readOnly={sending} />
          </form>}
      </> : searching
        ? <p className="contact-info" role="status"><LoaderCircle size={20} />{t("Searching…", "搜索中…")}</p>
        : failure ? <p className="inline-error" role="alert">{failure}</p>
        : <OwnHandle session={session} />}
    </div>
    {status === "stranger" && <div className="contact-submit">
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      <button className="button primary" form={applicationId} type="submit" disabled={sending}>
        {sending ? t("Sending…", "发送中…") : t("Send request", "发送申请")}
      </button>
    </div>}
  </Dialog>;
}
