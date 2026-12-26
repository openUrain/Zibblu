import { FloatingField } from "./floating-field";
import { Camera, ChevronLeft, ChevronRight, MessageCircle, MoreHorizontal, Pencil, QrCode, UserRoundMinus } from "./icons";
import { useContext, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { FormEvent, ReactNode } from "react";
import { api, errorMessage } from "./api";
import type { Profile, Session, SettingsCover, User } from "./api";
import { Brand, People, PersonAvatar, placeDialog } from "./common";
import { actions, t } from "./locale";
import { phone, useMobileBack } from "./ios";
import { QrContent } from "./qr";
import { ProfileImageEditor } from "./profile-image";
import { defaultCover } from "./avatar-face";
import { useMenu, useMenuAnchor } from "./context-menu";
import { ProfileCache } from "./workspace-cache";
import { useWorkspaceImage, WorkspaceImages } from "./workspace-image";

type ImageField = "avatar" | "cover";
type Page = ImageField | "handle" | "display_name" | "bio" | "notes" | "greeting" | "qr" | "remove";

const profileLabels = (): Record<Page, string> => ({
  avatar: t("Avatar", "头像"), cover: t("Cover", "封面"), display_name: t("Display name", "昵称"),
  bio: t("Bio", "简介"), notes: t("Contact notes", "备注与资料"), greeting: t("Contact request", "添加联系人"),
  handle: t("Public ID", "公开 ID"), qr: t("My QR code", "我的二维码"),
  remove: t("Remove contact", "删除联系人"),
});

function Row({ label, children, choose, disabled, entry }: {
  label: string; children?: ReactNode; choose: () => void; disabled?: boolean; entry?: Page;
}) {
  return <button className="profile-row" disabled={disabled} onClick={choose} data-profile-entry={entry}>
    <span>{label}</span><span className="profile-value">{children}</span><ChevronRight size={17} aria-hidden />
  </button>;
}

function Cover({ id, src, className }: { id: string; src?: string; className?: string }) {
  const fallback = defaultCover(id);
  const [failed, setFailed] = useState<string>();
  return <img className={className} src={src && src !== failed ? src : fallback} alt="" draggable={false}
    onError={() => { if (src) setFailed(src); }} />;
}

export function SettingsProfileCover({ id, cover }: { id: string; cover?: SettingsCover | null }) {
  const resources = useContext(WorkspaceImages);
  const key = cover?.version && `cover/${id}/${cover.version}`;
  const { url, failed } = useWorkspaceImage(key, id, cover?.version, cover?.expires_at);
  const src = !cover?.version || failed ? undefined : resources ? url : api.profileImageUrl(id, cover.version);
  return <Cover id={id} className="identity-art" src={src} />;
}

function ProfilePictures({ id, cover, avatar, children, edit, disabled }: {
  id: string; cover?: string; avatar: ReactNode; children?: ReactNode;
  edit?: (field: ImageField) => void; disabled?: boolean;
}) {
  function picture(field: ImageField, content: ReactNode) {
    const className = field === "avatar" ? "profile-portrait" : "profile-banner";
    if (!edit) return <span className={className}>{content}</span>;
    const label = field === "avatar" ? t("Change avatar", "更换头像") : t("Change cover", "更换封面");
    return <button type="button" className={className} data-profile-entry={field} disabled={disabled}
      title={label} aria-label={label} onClick={() => edit(field)}>
      {content}<span className="profile-camera"><Camera size={16} aria-hidden /></span>
    </button>;
  }
  return <div className="profile-pictures">
    {picture("cover", <Cover key={cover} id={id} src={cover} />)}
    <div className="profile-person">
      {picture("avatar", avatar)}
      {children && <div className="profile-identity">{children}</div>}
    </div>
  </div>;
}

function useProfileName(user: User, profile?: Profile) {
  const { remarks } = useContext(People);
  const publicId = profile?.user.handle ?? user.handle;
  const handle = "@" + publicId;
  const name = profile?.notes?.remark || remarks[user.id] || profile?.display_name || publicId;
  return { handle, name, hasName: name !== publicId && name !== handle };
}

// Personal, contact and search cards share the same image crop and identity order.
export function ProfileIdentity({ user, profile, cover, edit, disabled }: {
  user: User; profile?: Profile; cover?: string; edit?: (field: ImageField | "display_name") => void; disabled?: boolean;
}) {
  const { handle, name, hasName } = useProfileName(user, profile);
  const changeName = t("Edit display name", "修改昵称");
  return <ProfilePictures id={user.id} cover={cover} edit={edit} disabled={disabled}
    avatar={<PersonAvatar user={user} version={profile?.avatar ?? undefined} large />}>
    <h2>
      <bdi>{hasName ? name : handle}</bdi>
      {edit && <button type="button" className="icon-button profile-name-edit" data-profile-entry="display_name"
        aria-label={changeName} title={changeName} onClick={() => edit("display_name")} disabled={disabled}>
        <Pencil size={16} />
      </button>}
    </h2>
    {hasName && !edit && <small className="muted" dir="ltr">{handle}</small>}
  </ProfilePictures>;
}

export function AssistantContact({ id, name, remark, save, message, close }: {
  id: string; name: string; remark: string; save: (remark: string) => void; message: () => void; close: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [failure, setFailure] = useState("");
  const back = () => {
    if (editing) { setEditing(false); setFailure(""); }
    else close();
  };
  const title = editing ? t("Remark", "备注名") : t("Profile", "个人资料");
  return <section className="profile-page contact-profile" data-contact-detail={id} aria-label={title}
    onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); back(); } }}>
    <header className="profile-header">
      <button className="icon-button" type="button" onClick={back} aria-label={actions.back}><ChevronLeft size={25} /></button>
      <h1>{title}</h1>
    </header>
    <div className="profile-content">
      {editing ? <form className="profile-fields" onSubmit={event => {
        event.preventDefault();
        try {
          save(String(new FormData(event.currentTarget).get("remark") ?? "").trim());
          back();
        } catch (error) { setFailure(errorMessage(error)); }
      }}>
        <FloatingField label={t("Remark", "备注名")} name="remark" maxLength={64} defaultValue={remark} autoFocus />
        <div className="dialog-actions">
          <button className="button subtle" type="button" onClick={back}>{actions.cancel}</button>
          <button className="button primary" type="submit">{actions.save}</button>
        </div>
      </form> : <>
        <ProfilePictures id={id} avatar={<Brand avatar />}>
          <h2>{name}</h2>
        </ProfilePictures>
        <div className="profile-rows"><Row label={t("Remark", "备注")} choose={() => setEditing(true)}>{remark}</Row></div>
        <button className="button primary profile-direct" type="button" onClick={message}><MessageCircle size={18} /> {t("Message", "发消息")}</button>
      </>}
      {failure && <p className="inline-error" role="alert">{failure}</p>}
    </div>
  </section>;
}

export function ProfileView({ session, user, relationVersion, reconnecting, close, refresh, edited, message,
  popup, point, active = true, onContactUnavailable, cache, directoryVersion }: {
  session: Session; user: User; relationVersion: string; reconnecting: boolean;
  close: () => void; refresh: () => Promise<void>; edited: (id: string, patch: Partial<Profile>) => void;
  popup?: boolean; point?: { x: number; y: number }; message?: () => Promise<void>;
  active?: boolean; onContactUnavailable?: (id: string) => void;
  cache: ProfileCache; directoryVersion: string;
}) {
  const labels = profileLabels();
  const openMenu = useMenu();
  const menuAnchor = useMenuAnchor();
  const more = useRef<HTMLButtonElement>(null);
  const own = user.id === session.user.id;
  const [temporaryCache] = useState(() => new ProfileCache());
  const shared = own || relationVersion === "contact";
  const source = shared ? cache : temporaryCache;
  const cacheKey = user.id + "/" + (own ? "own" : relationVersion);
  const current = useSyncExternalStore(source.subscribe, () => source.get(cacheKey));
  const [page, setPage] = useState<Page>();
  const [editingId, setEditingId] = useState("");
  const [photo, setPhoto] = useState<ArrayBuffer | string>();
  const [picking, setPicking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saveError, setSaveError] = useState("");
  const [loadError, setLoadError] = useState("");
  const [saved, setSaved] = useState(false);
  const [retry, setRetry] = useState(0);
  const wasReconnecting = useRef(reconnecting);
  const backButton = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();
  const outsidePress = useRef(false);
  const returnEntry = useRef<Page>(undefined);
  const directoryDetail = !!onContactUnavailable && !popup;
  const profile = current && current.expires_at > Date.now() ? current.profile : undefined;
  const changeAt = own ? profile?.next_handle_change_at : undefined;
  const cooldown = page === "handle" && changeAt && changeAt > Date.now() ? changeAt : undefined;
  const nextChange = cooldown && new Date(cooldown).toLocaleString(t("en", "zh-CN"), {
    month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit",
  });
  useEffect(() => {
    if (!cooldown) return;
    const timer = window.setTimeout(() => setRetry(n => n + 1), Math.max(1, cooldown - Date.now()));
    return () => window.clearTimeout(timer);
  }, [cooldown]);
  const contact = profile?.relation === "contact";
  const contactLayout = contact || (shared && !own && !profile && relationVersion === "contact");

  useEffect(() => {
    if (!saved) return;
    const timer = window.setTimeout(() => setSaved(false), 2000);
    return () => window.clearTimeout(timer);
  }, [saved]);

  useEffect(() => {
    const reconnected = wasReconnecting.current && !reconnecting;
    wasReconnecting.current = reconnecting;
    if (!active) {
      setPage(undefined);
      setSaveError("");
      setSaved(false);
      return;
    }
    let mounted = true;
    async function read(force = false) {
      try {
        await source.load(cacheKey, directoryVersion,
          () => shared ? api.cachedProfile(user.id) : Promise.resolve(null),
          () => api.profile(user.id), force);
        if (!mounted) return;
        const current = source.get(cacheKey);
        if (onContactUnavailable && current && current.profile.relation !== "contact") onContactUnavailable(user.id);
        setLoadError("");
      } catch (error) {
        if (!mounted) return;
        const status = typeof error === "object" && error && "status" in error ? error.status : undefined;
        if (status === 401 || status === 403 || status === 404) onContactUnavailable?.(user.id);
        setLoadError(errorMessage(error));
      }
    }
    void read(reconnected || retry > 0);
    const interval = window.setInterval(() => void read(), 60_000);
    return () => { mounted = false; window.clearInterval(interval); };
  }, [user.id, source, cacheKey, directoryVersion, retry, reconnecting, active, onContactUnavailable, shared]);

  useEffect(() => {
    if (!current) return;
    const timer = window.setTimeout(() => {
      setRetry(value => value + 1);
    }, Math.max(0, current.expires_at - Date.now()));
    return () => window.clearTimeout(timer);
  }, [current]);

  useEffect(() => {
    if (!popup && !directoryDetail && page === undefined) backButton.current?.focus({ preventScroll: true });
  }, [page, popup, directoryDetail]);

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  useLayoutEffect(() => {
    if (!popup) return;
    const entry = returnEntry.current;
    returnEntry.current = undefined;
    if (entry) {
      const trigger = dialog.current?.querySelector<HTMLButtonElement>(`[data-profile-entry="${entry}"]:enabled`);
      (trigger ?? backButton.current)?.focus();
    }
  }, [page, popup]);

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!point || !element) return;
    const position = () => placeDialog(element, point.x, point.y, true);
    position();
    const observer = new ResizeObserver(position);
    observer.observe(element);
    window.addEventListener("resize", position);
    return () => { observer.disconnect(); window.removeEventListener("resize", position); };
  }, [point]);

  function show(next: Page | undefined) {
    if (next === "handle") setEditingId(profile?.user.handle ?? user.handle);
    if (popup && next === undefined) returnEntry.current = page;
    if (directoryDetail && next === undefined) requestAnimationFrame(() => backButton.current?.focus({ preventScroll: true }));
    setSaveError("");
    setSaved(false);
    setPhoto(undefined);
    setPage(next);
  }

  function back() {
    if (busy || picking) return;
    if (page) show(undefined);
    else close();
  }
  useMobileBack(back, 10);

  async function pick() {
    if (busy || picking) return;
    const trigger = document.activeElement;
    setPicking(true);
    setSaveError("");
    try {
      const image = await api.pickImage(true);
      if (image.byteLength) setPhoto(image);
    } catch (error) {
      setSaveError(errorMessage(error));
    } finally {
      setPicking(false);
    }
    if (trigger instanceof HTMLElement) requestAnimationFrame(() => trigger.focus({ preventScroll: true }));
  }

  async function save(action: () => Promise<Partial<Profile>>) {
    if (busy) return;
    setBusy(true);
    setSaveError("");
    try {
      const patch = await action();
      source.patch(user.id, patch);
      edited(user.id, patch);
      show(undefined);
      setSaved(true);
      void refresh();
    } catch (error) {
      setSaveError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    const value = String(fields.get("value") ?? "").trim();
    void save(async () => {
      if (page === "handle") {
        const { user, next_handle_change_at } = await api.setPublicHandle(editingId, value);
        return { user, next_handle_change_at };
      }
      if (page === "display_name") {
        await api.setDisplayName(value);
        return { display_name: value || null };
      }
      if (page === "bio") {
        await api.setBio(value);
        return { bio: value };
      }
      if (page === "notes") {
        const notes = { remark: value, contact_info: String(fields.get("details") ?? "").trim() };
        await api.setContactNotes(user.id, notes);
        return { notes };
      }
      await api.addContact(user.id, value);
      return { relation: "outgoing" };
    });
  }

  const workspaceImages = useContext(WorkspaceImages);
  const coverVersion = profile?.cover;
  const cachedCover = workspaceImages && shared && coverVersion;
  const { url: coverImage } = useWorkspaceImage(cachedCover ? `cover/${user.id}/${coverVersion}` : undefined,
    user.id, coverVersion ?? undefined, current?.expires_at, retry, active);
  const cover = cachedCover ? coverImage : coverVersion ? api.profileImageUrl(user.id, coverVersion) : undefined;
  useLayoutEffect(() => {
    if (!workspaceImages || !shared) return;
    const prefix = `cover/${user.id}/`;
    workspaceImages.cache.retain(key => !key.startsWith(prefix) || key === prefix + coverVersion);
  }, [workspaceImages?.cache, shared, user.id, coverVersion]);

  const { handle, name, hasName } = useProfileName(user, profile);
  if (!active) return null;

  const contactLabel = hasName ? `${name} (${handle})` : handle;
  const photoPage = page === "avatar" || page === "cover";
  const editor = page && (own || (page === "notes" || page === "remove" ? contact : profile?.relation === "stranger"));
  const title = editor ? labels[page] : own ? t("Personal information", "个人信息") : t("Profile", "个人资料");
  const saveLabel = page === "greeting"
    ? busy ? t("Sending…", "发送中…") : t("Send request", "发送申请")
    : busy ? actions.saving : saveError ? actions.retry : actions.save;
  const qrName = labels.qr;
  const quickCard = popup && !page;
  const portrait = <PersonAvatar user={user} version={profile?.avatar ?? undefined} large />;

  const content = <section className={"profile-page" + (own ? "" : " contact-profile")}
    data-contact-detail={directoryDetail ? user.id : undefined} aria-label={popup ? undefined : title} onKeyDown={event => {
    if (!popup && event.key === "Escape") { event.stopPropagation(); back(); }
  }}>
    <header className={"profile-header" + (quickCard ? " profile-card-header" : "")}>
      {!quickCard && <button className="icon-button" type="button" ref={backButton} onClick={back} disabled={busy || picking}
        aria-label={actions.back}><ChevronLeft size={25} /></button>}
      <h1 id={heading} className={quickCard ? "sr-only" : undefined}>{title}</h1>
      {!quickCard && contactLayout && !editor && <button className="icon-button" type="button" ref={more} disabled={busy || !contact}
        aria-label={t("Contact actions", "联系人操作")} aria-haspopup="menu" aria-expanded={!!menuAnchor && menuAnchor === more.current}
        onClick={event => openMenu(event.currentTarget, [
          { label: labels.remove, icon: <UserRoundMinus size={18} />, action: () => show("remove") },
        ])}><MoreHorizontal size={23} /></button>}
    </header>
    <div className="profile-content">
      {editor && photoPage && <ProfileImageEditor key={page} source={photo} kind={page}
        current={page === "avatar" ? portrait : <Cover key={cover} id={user.id} src={cover} />}
        select={url => { setSaveError(""); setPhoto(url); }} pick={() => void pick()}
        disabled={busy || picking} saveLabel={saveLabel} cancel={back} save={crop => {
          void save(async () => ({ [page]: await api.setProfileImage(page, await crop()) }));
        }} />}
      {editor && page === "qr" && <QrContent code={{ kind: "contact", name: qrName, value: profile?.user.handle ?? session.user.handle, accountId: session.user.id }} server={session.server} />}
      {editor && page === "remove" && <>
        <p>{t(`Remove ${contactLabel} from your contacts?`, `从联系人中删除「${contactLabel}」？`)}</p>
        <div className="dialog-actions">
          <button className="button subtle" disabled={busy} onClick={back}>{actions.cancel}</button>
          <button className="button danger" disabled={busy} onClick={async () => {
            setBusy(true);
            setSaveError("");
            try {
              await api.removeContact(user.id);
              if (onContactUnavailable) onContactUnavailable(user.id);
              else close();
              void refresh();
            } catch (error) { setSaveError(errorMessage(error)); setBusy(false); }
          }}>{busy ? t("Removing…", "正在删除…") : labels.remove}</button>
        </div>
      </>}
      {editor && !photoPage && page !== "qr" && page !== "remove" && <form className="profile-fields" key={page} onSubmit={submit}>
        {page === "bio" || page === "greeting"
            ? <FloatingField multiline label={page === "bio" ? labels.bio : t("Verification message", "验证消息")}
              name="value" maxLength={page === "bio" ? 300 : 200} rows={4} readOnly={busy} autoFocus
              defaultValue={page === "bio" ? profile?.bio ?? "" : ""} />
            : <FloatingField label={page === "notes" ? t("Remark", "备注名") : labels[page]} name="value"
              maxLength={page === "handle" ? 32 : 64} readOnly={busy || !!cooldown} autoFocus
              defaultValue={page === "handle" ? editingId : page === "notes" ? profile?.notes?.remark ?? "" : profile?.display_name ?? ""} />}
        {page === "handle" && <small>{nextChange
          ? t(`You can change your public ID again on ${nextChange}.`, `下次可修改公开 ID 的时间为 ${nextChange}。`)
          : t("Use 3–32 letters, numbers or underscores, starting with a letter. Your old ID is released immediately. You can change it again in 7 days.",
            "以英文字母开头，可用 3–32 位英文字母、数字或下划线。保存后旧 ID 立即释放，7 天后可再次修改。")
        }</small>}
        {page === "notes" && <>
          <FloatingField multiline label={t("Contact details", "联系资料")} name="details" rows={3} maxLength={300} readOnly={busy} defaultValue={profile?.notes?.contact_info ?? ""} />
          <small>{t("Only you can see these details.", "仅自己可见。")}</small>
        </>}
        <div className="dialog-actions">
          <button type="button" className="button subtle" onClick={back} disabled={busy}>{actions.cancel}</button>
          <button className="button primary" disabled={busy || !!cooldown}>{saveLabel}</button>
        </div>
      </form>}
      {!editor && <>
        <ProfileIdentity user={user} profile={profile} cover={cover} edit={own ? show : undefined} disabled={!profile || picking} />
        {own ? <>
          <button type="button" className="profile-bio profile-bio-edit" data-profile-entry="bio"
            disabled={!profile} onClick={() => show("bio")} title={labels.bio}>
            <span><span className="sr-only">{labels.bio} </span>{profile?.bio || t("Add a bio", "添加简介")}</span>
            <Pencil size={16} />
          </button>
          <div className="profile-rows">
            <Row label={labels.handle} entry="handle" disabled={!profile} choose={() => show("handle")}>{hasName ? <bdi>{handle}</bdi> : <Pencil size={16} />}</Row>
            {phone && <Row label={qrName} entry="qr" choose={() => show("qr")}><QrCode size={21} /></Row>}
          </div>
        </> : quickCard ? <>
          {profile?.display_name && profile.display_name !== name && <p className="muted">{labels.display_name} · {profile.display_name}</p>}
          {profile?.bio && <p className="profile-bio">{profile.bio}</p>}
          {profile?.relation === "outgoing" && <p role="status">{t("Contact request sent.", "好友请求已发送。")}</p>}
        </> : <>
          {profile?.bio && <p className="profile-bio">{profile.bio}</p>}
          {contactLayout && <div className="profile-rows"><Row label={labels.notes} disabled={!contact} choose={() => show("notes")}>{profile?.notes?.remark}</Row></div>}
          {contactLayout && message && <button className="button primary profile-direct" disabled={busy || !contact} onClick={async () => {
            setBusy(true);
            setSaveError("");
            try { await message(); }
            catch (error) { setSaveError(errorMessage(error)); }
            finally { setBusy(false); }
          }}><MessageCircle size={18} /> {t("Message", "发消息")}</button>}
          {profile?.relation === "stranger" && <button className="button primary profile-direct" onClick={() => show("greeting")}>
            {t("Add contact", "添加联系人")}
          </button>}
          {profile?.relation === "incoming" && <p className="muted">{t("Respond to this request in Contacts.", "在联系人中处理此请求。")}</p>}
          {profile?.relation === "outgoing" && <p className="muted" role="status">{t("Contact request sent.", "好友请求已发送。")}</p>}
        </>}
        {saved && <div className="top-toast" role="status">{actions.saved}</div>}
        {(loadError || !profile) && <div className="profile-status" role="status">
          {loadError ? <><span>{loadError}</span><button className="text-button" onClick={() => setRetry(value => value + 1)}>{actions.retry}</button></>
            : t("Loading profile…", "正在读取资料…")}
        </div>}
      </>}
      {saveError && <p className="inline-error" role="alert">{saveError}</p>}
    </div>
  </section>;
  if (!popup) return content;
  return <dialog className="profile-popup" ref={dialog} aria-labelledby={heading}
    onCancel={event => { event.preventDefault(); back(); }}
    onPointerDown={event => {
      const { left, top, right, bottom } = event.currentTarget.getBoundingClientRect();
      outsidePress.current = event.target === event.currentTarget
        && (event.clientX < left || event.clientX >= right || event.clientY < top || event.clientY >= bottom);
    }}
    onClick={event => {
      if (outsidePress.current && event.target === event.currentTarget) back();
      outsidePress.current = false;
    }}>
    {content}
  </dialog>;
}
