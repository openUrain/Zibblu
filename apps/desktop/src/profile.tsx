import { Camera, ImagePlus, MessageSquare, Pencil, QrCode, UserPlus, UserRound, UserRoundMinus } from "lucide-react";
import { useContext, useEffect, useState } from "react";
import { api, errorMessage } from "./api";
import type { Profile, User } from "./api";
import { MAX_IMAGE_BYTES } from "./attachment-media";
import { Blank, Dialog, People, PersonAvatar, displayName } from "./common";

const imageTypes = "image/png,image/apng,image/jpeg,image/webp,image/gif,image/bmp,.apng";
const imageHelp = "PNG, JPEG, WebP, GIF or BMP up to 16 MiB";

export function ProfileContent({ user, relationVersion, refresh, saved, message, code, onRemove, closeAfterSave = false }: {
  user: User; relationVersion: string; refresh: () => Promise<void>;
  saved: () => void; message: () => Promise<void>; code: () => void;
  onRemove?: () => Promise<void>; closeAfterSave?: boolean;
}) {
  const { remarks } = useContext(People);
  const [profile, setProfile] = useState<Profile>();
  const [retry, setRetry] = useState(0);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [editing, setEditing] = useState(false);
  const [asking, setAsking] = useState(false);
  const [pendingImage, setPendingImage] = useState<{ kind: "avatar" | "cover"; file: File }>();

  useEffect(() => {
    let current = true;
    setProfile(undefined);
    setFailure("");
    setEditing(false);
    setAsking(false);
    setPendingImage(undefined);
    void api.profile(user.id).then(value => { if (current) setProfile(value); })
      .catch(error => { if (current) setFailure(errorMessage(error)); });
    return () => { current = false; };
  }, [user.id, relationVersion, retry]);

  async function save(action: () => Promise<void>, notify = false) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try {
      await action();
      if (notify) {
        setEditing(false);
        saved();
        if (!closeAfterSave) setProfile(await api.profile(user.id));
      } else {
        setProfile(await api.profile(user.id));
      }
      await refresh();
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  function choose(kind: "avatar" | "cover", file?: File) {
    if (!file) return;
    if (file.size > MAX_IMAGE_BYTES) {
      setPendingImage(undefined);
      setFailure(`Choose a ${imageHelp}.`);
      return;
    }
    setFailure("");
    setPendingImage({ kind, file });
  }

  if (!profile) {
    return failure ? <Blank icon={<UserRound size={24} />} title="Profile unavailable">
      <p role="alert">{failure}</p>
      <button className="button subtle" onClick={() => setRetry(value => value + 1)}>Retry</button>
    </Blank> : <p className="loading muted" role="status">Loading profile…</p>;
  }

  const name = profile.notes?.remark || displayName(user, remarks);
  const own = profile.relation === "own";
  const contact = profile.relation === "contact";

  return <div className="profile-content">
    <div className={"profile-banner" + (!own && !contact ? " profile-banner-basic" : "")}>
      {profile.cover && <img src={api.profileImageUrl(user.id, profile.cover)} alt="" />}
      {own && editing && <label className="button small profile-image-control" title={imageHelp}><ImagePlus size={14} /> Cover
        <input type="file" accept={imageTypes} disabled={busy} onChange={event => {
          choose("cover", event.currentTarget.files?.[0]); event.currentTarget.value = "";
        }} />
      </label>}
    </div>
    <div className="profile-identity">
      <div className="profile-avatar">
        <PersonAvatar user={profile.user} version={profile.avatar} large />
        {own && editing && <label className="icon-button profile-image-control" title={`Change avatar · ${imageHelp}`}><Camera size={15} />
          <input type="file" aria-label="Change avatar" accept={imageTypes} disabled={busy} onChange={event => {
            choose("avatar", event.currentTarget.files?.[0]); event.currentTarget.value = "";
          }} />
        </label>}
      </div>
      <div className="profile-heading">
        <h3>{name}</h3>
        <span className="muted">@{profile.user.handle}</span>
      </div>
      <div className="profile-primary-actions">
        {own && <>
          <button className="button subtle small" disabled={busy} onClick={code}><QrCode size={15} /> QR code</button>
          <button className={"button small " + (editing ? "toggled" : "primary")} disabled={busy}
            onClick={() => { setEditing(!editing); setPendingImage(undefined); setFailure(""); }}>
            <Pencil size={14} /> {editing ? "Done" : "Edit"}
          </button>
        </>}
        {contact && <>
          <button className="button primary small" disabled={busy} onClick={async () => {
            setBusy(true);
            setFailure("");
            try { await message(); }
            catch (error) { setFailure(errorMessage(error)); setBusy(false); }
          }}><MessageSquare size={15} /> Message</button>
          <button className={"button small " + (editing ? "toggled" : "subtle")} disabled={busy}
            onClick={() => { setEditing(!editing); setFailure(""); }}>
            <Pencil size={14} /> {editing ? "Cancel" : "Edit"}
          </button>
          {onRemove && <button className="icon-button danger" disabled={busy} title="Remove contact"
            aria-label={"Remove " + name} onClick={() => void save(onRemove)}>
            <UserRoundMinus size={17} />
          </button>}
        </>}
        {profile.relation === "stranger" && !asking && <button className="button primary small" onClick={() => setAsking(true)}>
          <UserPlus size={15} /> Add contact
        </button>}
      </div>
    </div>

    {own && editing && pendingImage && <div className="profile-image-approval">
      <p role="status"><strong>{pendingImage.file.name}</strong></p>
      <p className="muted">Resized to fit. Animations use the first frame.</p>
      <div className="dialog-actions">
        <button className="button subtle small" disabled={busy} onClick={() => { setPendingImage(undefined); setFailure(""); }}>Cancel</button>
        <button className="button primary small" disabled={busy} onClick={() => void save(async () => {
          await api.setProfileImage(pendingImage.kind, await pendingImage.file.arrayBuffer());
          setPendingImage(undefined);
        })}>{busy ? "Saving…" : pendingImage.kind === "avatar" ? "Use as avatar" : "Use as cover"}</button>
      </div>
    </div>}

    {!editing && (own || contact) && <dl className="profile-details">
      {profile.bio && <div className="profile-detail-row"><dt>Bio</dt><dd>{profile.bio}</dd></div>}
      {contact && profile.notes?.remark && <div className="profile-detail-row"><dt>Remark</dt><dd>{profile.notes.remark}</dd></div>}
      {contact && profile.notes?.contact_info && <div className="profile-detail-row"><dt>Notes</dt><dd>{profile.notes.contact_info}</dd></div>}
    </dl>}

    {own && editing && <form className="profile-fields" key={profile.bio} onSubmit={event => {
      event.preventDefault();
      const bio = String(new FormData(event.currentTarget).get("bio") ?? "");
      void save(() => api.setBio(bio), true);
    }}>
      <label className="field-label">Bio
        <textarea name="bio" rows={3} maxLength={300} defaultValue={profile.bio ?? ""} readOnly={busy} placeholder="Short bio" />
      </label>
      <div className="dialog-actions">
        <button className="button subtle" type="button" disabled={busy} onClick={() => setEditing(false)}>Cancel</button>
        <button className="button primary" disabled={busy}>{busy ? "Saving…" : "Save"}</button>
      </div>
    </form>}

    {contact && editing && profile.notes && <form className="profile-fields" key={JSON.stringify(profile.notes)} onSubmit={event => {
      event.preventDefault();
      const fields = new FormData(event.currentTarget);
      void save(() => api.setContactNotes(user.id, {
        remark: String(fields.get("remark") ?? ""), contact_info: String(fields.get("contact_info") ?? ""),
      }), true);
    }}>
      <label className="field-label">Remark
        <input name="remark" defaultValue={profile.notes.remark} maxLength={64} readOnly={busy} placeholder="Local alias" />
      </label>
      <label className="field-label">Private notes
        <textarea name="contact_info" defaultValue={profile.notes.contact_info} maxLength={300} rows={2} readOnly={busy} placeholder="Visible only to you" />
      </label>
      <div className="dialog-actions">
        <button className="button subtle" type="button" disabled={busy} onClick={() => setEditing(false)}>Cancel</button>
        <button className="button primary" disabled={busy}>{busy ? "Saving…" : "Save"}</button>
      </div>
    </form>}

    {asking && profile.relation === "stranger" && <form className="profile-fields" onSubmit={event => {
      event.preventDefault();
      const greeting = String(new FormData(event.currentTarget).get("greeting") ?? "");
      void save(() => api.addContact(user.id, greeting));
    }}>
      <label className="field-label">Greeting <small className="muted">Sent after approval</small>
        <textarea name="greeting" rows={2} maxLength={200} autoFocus placeholder="Optional introduction" />
      </label>
      <div className="dialog-actions">
        <button className="button subtle" type="button" disabled={busy} onClick={() => setAsking(false)}>Cancel</button>
        <button className="button primary" disabled={busy}>{busy ? "Sending…" : "Send request"}</button>
      </div>
    </form>}

    {profile.relation === "incoming" && <p className="muted profile-status-note">Pending incoming request in Contacts.</p>}
    {profile.relation === "outgoing" && <p className="muted profile-status-note" role="status">Contact request sent.</p>}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </div>;
}

export function ProfileView({ user, relationVersion, close, refresh, saved, message, code }: {
  user: User; relationVersion: string; close: () => void; refresh: () => Promise<void>;
  saved: () => void; message: () => Promise<void>; code: () => void;
}) {
  return <Dialog title={relationVersion === "own" ? "Your profile" : "Profile"} className="profile-dialog" close={close}>
    <ProfileContent {...{ user, relationVersion, refresh, saved, message, code }} closeAfterSave />
  </Dialog>;
}
