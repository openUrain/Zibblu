import { ArrowLeft, ArrowRight, Search, UserPlus, UsersRound } from "lucide-react";
import { useContext, useState } from "react";
import type { FormEvent } from "react";
import { api, errorMessage } from "./api";
import type { ConversationRequest, Directory, User } from "./api";
import { Blank, Choice, Dialog, People, PersonAvatar, SegmentedControl, displayName } from "./common";
import { ProfileContent } from "./profile";

export function ContactsView({ own, directory, refresh, create, onSaved, onShareCode }: {
  own: User; directory: Directory; refresh: () => Promise<void>;
  create: (request: ConversationRequest) => Promise<void>;
  onSaved: () => void; onShareCode: () => void;
}) {
  const { contacts, pending_contacts } = directory;
  const { remarks } = useContext(People);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<User>();
  const [active, setActive] = useState<User>();
  const [mobileDetail, setMobileDetail] = useState(false);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  async function perform(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try { await action(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  function openUser(user: User) {
    setActive(user);
    setMobileDetail(true);
  }

  const normalized = query.trim().toLocaleLowerCase();
  const filtered = normalized
    ? contacts.filter(user => displayName(user, remarks).toLocaleLowerCase().includes(normalized)
      || user.handle.toLocaleLowerCase().includes(normalized))
    : contacts;

  const activeUser = active
    ? contacts.find(user => user.id === active.id)
      ?? pending_contacts.find(request => request.user.id === active.id)?.user
      ?? (found?.id === active.id ? found : active)
    : undefined;

  const relationVersion = !activeUser ? "other"
    : activeUser.id === own.id ? "own"
    : contacts.some(person => person.id === activeUser.id) ? "contact"
    : pending_contacts.find(request => request.user.id === activeUser.id)?.request_id ?? "other";

  return <div className={"contacts-layout" + (mobileDetail && activeUser ? " mobile-detail-open" : "")}>
    <aside className="contacts-list-pane">
      <form className="pane-toolbar" onSubmit={event => {
        event.preventDefault();
        if (!query.trim()) return;
        setFound(undefined);
        void perform(async () => {
          const user = await api.findUser(query.trim());
          setFound(user);
          openUser(user);
        });
      }}>
        <label className="search"><Search size={15} />
          <input aria-label="Search or add by username" value={query} disabled={busy}
            onChange={event => { setQuery(event.target.value); setFound(undefined); setFailure(""); }}
            placeholder="Search or find @username" />
        </label>
        <button className="square-primary" type="submit" disabled={busy || !query.trim()}
          aria-label="Find username" title="Find username on server">
          <UserPlus size={17} />
        </button>
      </form>
      {failure && <p className="inline-error pane-error" role="alert">{failure}</p>}

      <div className="contacts-scroll">
        {found && <section className="contacts-group">
          <h2 className="list-section-label">Directory match</h2>
          <button type="button" className={"chat-row" + (activeUser?.id === found.id ? " selected" : "")}
            aria-current={activeUser?.id === found.id ? "true" : undefined} onClick={() => openUser(found)}>
            <PersonAvatar user={found} />
            <span className="chat-row-text">
              <strong>{displayName(found, remarks)}</strong>
              <small>@{found.handle}</small>
            </span>
          </button>
        </section>}

        {pending_contacts.length > 0 && <section className="contacts-group">
          <h2 className="list-section-label">Requests <span className="inline-badge">{pending_contacts.length}</span></h2>
          {pending_contacts.map(({ user, incoming, greeting, request_id }) => <div
            className={"request-row" + (activeUser?.id === user.id ? " selected" : "")} key={user.id}>
            <button type="button" className="request-identity" onClick={() => openUser(user)}>
              <PersonAvatar user={user} />
              <span className="chat-row-text">
                <strong>{displayName(user, remarks)}</strong>
                <small>{greeting || (incoming ? "Incoming request" : "Waiting for approval")}</small>
              </span>
            </button>
            <div className="request-actions">
              {incoming ? <>
                <button className="button subtle small" disabled={busy} onClick={() => void perform(async () => {
                  await api.respondContact(user.id, false, request_id); await refresh();
                })}>Decline</button>
                <button className="button primary small" disabled={busy} onClick={() => void perform(async () => {
                  await api.respondContact(user.id, true, request_id); await refresh();
                })}>Approve</button>
              </> : <button className="button subtle small" disabled={busy} onClick={() => void perform(async () => {
                await api.removeContact(user.id); await refresh();
              })}>Cancel</button>}
            </div>
          </div>)}
        </section>}

        <section className="contacts-group">
          <h2 className="list-section-label">Contacts {contacts.length > 0 && <span className="muted">{contacts.length}</span>}</h2>
          {filtered.length > 0 ? filtered.map(user => {
            const label = displayName(user, remarks);
            return <button type="button" key={user.id}
              className={"chat-row" + (activeUser?.id === user.id ? " selected" : "")}
              aria-current={activeUser?.id === user.id ? "true" : undefined}
              onClick={() => openUser(user)}>
              <PersonAvatar user={user} />
              <span className="chat-row-text">
                <strong>{label}</strong>
                {label !== user.handle && <small>@{user.handle}</small>}
              </span>
            </button>;
          }) : <p className="list-empty muted">{query.trim() ? "No local match. Press Enter to search server." : "No contacts yet."}</p>}
        </section>
      </div>
    </aside>

    <section className="contact-detail-pane">
      {activeUser ? <div className="contact-detail-inner">
        <div className="contact-detail-mobile-bar">
          <button className="icon-button" onClick={() => setMobileDetail(false)} aria-label="Back to contacts"><ArrowLeft size={19} /></button>
          <strong>{displayName(activeUser, remarks)}</strong>
        </div>
        <div className="contact-detail-card surface">
          <ProfileContent
            key={activeUser.id}
            user={activeUser}
            relationVersion={relationVersion}
            refresh={refresh}
            saved={onSaved}
            message={() => create({ kind: "direct", contact_id: activeUser.id })}
            code={onShareCode}
            onRemove={contacts.some(person => person.id === activeUser.id) ? async () => {
              await api.removeContact(activeUser.id);
              setActive(undefined);
              setMobileDetail(false);
            } : undefined}
          />
        </div>
      </div> : <Blank icon={<UsersRound size={27} />} title="Select a contact" />}
    </section>
  </div>;
}

export function NewChatDialog({ contacts, create, close, findPeople }: {
  contacts: User[]; create: (request: ConversationRequest) => Promise<void>; close: () => void; findPeople: () => void;
}) {
  const { remarks } = useContext(People);
  const [mode, setMode] = useState<"direct" | "group">("direct");
  const [title, setTitle] = useState("");
  const [members, setMembers] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");

  async function start(request: ConversationRequest) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try { await create(request); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    void start({ kind: "group", title, contact_ids: members });
  }

  return <Dialog title="New conversation" close={() => { if (!busy) close(); }}>
    {contacts.length === 0 ? <div className="dialog-empty">
      <p>No contacts available yet.</p>
      <button className="button primary" onClick={findPeople}>Find contacts <ArrowRight size={15} /></button>
    </div> : <>
      <SegmentedControl
        label="Conversation type"
        value={mode}
        disabled={busy}
        onChange={next => { setMode(next); setFailure(""); }}
        options={[
          { value: "direct", label: "Direct" },
          { value: "group", label: "Group" },
        ]}
      />
      {mode === "group" ? <form className="group-form" onSubmit={submit}>
        <label className="field-label">Group name
          <input required maxLength={64} value={title} onChange={event => setTitle(event.target.value)} placeholder="Enter group name" />
        </label>
        <fieldset className="dialog-contacts"><legend>Members ({members.length}/15)</legend>{contacts.map(user => {
          const checked = members.includes(user.id);
          return <Choice key={user.id} checked={checked} disabled={busy || (!checked && members.length >= 15)}
            onChange={() => setMembers(current => checked ? current.filter(id => id !== user.id) : [...current, user.id])}>
            <PersonAvatar user={user} /><span>{displayName(user, remarks)}</span>
          </Choice>;
        })}</fieldset>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
        <div className="dialog-actions">
          <button className="button subtle" type="button" disabled={busy} onClick={close}>Cancel</button>
          <button className="button primary" type="submit" disabled={busy || members.length < 2 || !title.trim()}>Create group</button>
        </div>
      </form> : <>
        <div className="dialog-contacts">{contacts.map(user => <button className="pick-contact" key={user.id} disabled={busy}
          onClick={() => void start({ kind: "direct", contact_id: user.id })}><PersonAvatar user={user} /> {displayName(user, remarks)}<ArrowRight size={15} /></button>)}</div>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
      </>}
    </>}
  </Dialog>;
}
