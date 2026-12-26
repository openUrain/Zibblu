import { useEffect, useId, useState } from "react";
import type { RefObject } from "react";
import { FloatingField } from "./floating-field";
import { api, errorMessage } from "./api";
import type { SavedAccount } from "./api";
import { Avatar, Dialog } from "./common";
import { LockKeyhole, PasswordKey, Plus, X } from "./icons";
import { hostName, origin, usePng } from "./login-servers";
import { actions, t } from "./locale";
import { desktop } from "./platform";

export const accountKey = (account: SavedAccount) => origin(account.server) + "/" + account.user.id;

export function signInChoices(accounts: SavedAccount[], server: string, useSaved: boolean, register: boolean) {
  const address = origin(server);
  const serverAccounts = desktop ? accounts.filter(account => origin(account.server) === address) : accounts;
  const picking = useSaved && serverAccounts.length > 0;
  const addingAccount = !useSaved && serverAccounts.length > 0;
  const localAccounts = desktop && addingAccount && !register ? serverAccounts : [];
  return { serverAccounts, picking, addingAccount, localAccounts };
}

export function savedName(account: SavedAccount) {
  return account.display_name?.trim() || t("Saved account", "已保存账号");
}

function SavedPortrait({ account }: { account: SavedAccount }) {
  const avatar = usePng(account.avatar);
  const { user } = account;
  return <Avatar name={savedName(account)} seed={user.id} gender={user.gender} src={avatar} />;
}

export function UsernameField({ accounts, value, inputRef, onEdit, choose, disabled }: {
  accounts: SavedAccount[]; value: string; inputRef: RefObject<HTMLInputElement | null>;
  onEdit: (value: string) => void; choose: (account: SavedAccount) => void; disabled: boolean;
}) {
  const [active, setActive] = useState<number>();
  const [composing, setComposing] = useState(false);
  const id = useId();
  const filter = value.trim().toLowerCase();
  const matches = accounts.filter(account =>
    savedName(account).toLowerCase().includes(filter) || account.user.handle.toLowerCase().includes(filter));
  const highlight = active === undefined ? -1 : Math.min(matches.length - 1, active);
  const open = !composing && highlight >= 0 && !disabled;

  useEffect(() => {
    if (open) document.getElementById(id + "-" + highlight)?.scrollIntoView({ block: "nearest" });
  }, [open, highlight, id]);

  function pick(account: SavedAccount) {
    setActive(undefined);
    choose(account);
    inputRef.current?.focus();
  }

  return <div className="username-entry">
    <FloatingField id="username" ref={inputRef} label={t("Username", "用户名")} value={value}
      role={accounts.length ? "combobox" : undefined} aria-autocomplete={accounts.length ? "list" : undefined}
      aria-expanded={accounts.length ? open : undefined} aria-controls={open ? id : undefined}
      aria-activedescendant={open ? id + "-" + highlight : undefined}
      autoComplete={desktop ? "off" : "username"} spellCheck={false} autoCapitalize="none"
      disabled={disabled} required maxLength={32}
      onBlur={() => setActive(undefined)}
      onCompositionStart={() => setComposing(true)} onCompositionEnd={() => setComposing(false)}
      onChange={event => {
        onEdit(event.currentTarget.value);
        setActive(event.currentTarget.value.trim() ? 0 : undefined);
      }}
      onKeyDown={event => {
        if (event.key === "Enter" && event.repeat) { event.preventDefault(); return; }
        if (!matches.length || composing || event.nativeEvent.isComposing) return;
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          const delta = event.key === "ArrowDown" ? 1 : -1;
          setActive(open ? (highlight + matches.length + delta) % matches.length : delta === 1 ? 0 : matches.length - 1);
        } else if (open && event.key === "Enter") {
          event.preventDefault();
          pick(matches[highlight]);
        } else if (open && event.key === "Escape") {
          event.preventDefault(); event.stopPropagation(); setActive(undefined);
        }
      }} />
    {open && <div className="signin-suggestions" role="listbox" id={id}
      aria-label={t("Saved accounts on this server", "这台服务器上已保存的账号")}
      onMouseDown={event => event.preventDefault()}>
      {matches.map((account, i) => <div key={accountKey(account)} role="option" id={id + "-" + i}
        aria-selected={i === highlight} onPointerMove={() => setActive(i)} onClick={() => pick(account)}>
        <SavedPortrait account={account} />
        <span><strong dir="auto">{savedName(account)}</strong><small dir="ltr">{hostName(account.server)}</small></span>
        <LockKeyhole size={16} />
      </div>)}
    </div>}
  </div>;
}

export function SavedIdentity({ account, usePassword, disabled }: {
  account: SavedAccount; usePassword: () => void; disabled: boolean;
}) {
  const label = t("Use password", "改用密码");
  return <div className="saved-identity">
    <SavedPortrait account={account} />
    <span role="status">{t("Saved on this device", "已保存身份")}</span>
    <button className="icon-button" type="button" aria-label={label} title={label} disabled={disabled}
      onClick={usePassword}><PasswordKey size={19} /></button>
  </div>;
}

function AccountTile({ account, official, disabled, onSelect, forget }: {
  account: SavedAccount; official: string; disabled: boolean;
  onSelect: () => void; forget: () => void;
}) {
  const avatar = usePng(account.avatar);
  const { user, server } = account;
  const name = savedName(account);
  const serverName = origin(server) === origin(official) ? t("Zibblu Online", "官方服务器") : hostName(server);
  const forgetName = t("Forget ", "忘记账号 ") + name + " · " + serverName;
  return <div className="account-tile">
    <button type="button" className="signin-account" disabled={disabled}
      aria-label={t("Continue as ", "登录 ") + name + " · " + serverName}
      title={name + " · " + serverName} onClick={onSelect}>
      <Avatar name={name} seed={user.id} large gender={user.gender} src={avatar} />
      <strong dir="auto">{name}</strong>
      {!desktop && <small dir="ltr">{serverName}</small>}
    </button>
    {desktop && <button className="forget-account" disabled={disabled} aria-label={forgetName}
      title={forgetName} type="button" onClick={forget}><X size={13} /></button>}
  </div>;
}

export function AccountPicker({ accounts, official, busy, select, other, forgotten }: {
  accounts: SavedAccount[]; official: string; busy: boolean; select: (account: SavedAccount) => void;
  other: () => void; forgotten: (account: SavedAccount) => void;
}) {
  const [target, setTarget] = useState<SavedAccount>();
  const [working, setWorking] = useState(false);
  const [failure, setFailure] = useState("");
  async function forget() {
    if (!target || busy || working) return;
    setWorking(true);
    try {
      await api.forgetAccount(target);
      setTarget(undefined);
      forgotten(target);
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setWorking(false); }
  }
  return <>
    <div className="account-list">
      {accounts.map(account => <AccountTile key={accountKey(account)} account={account} disabled={busy}
        official={official} onSelect={() => select(account)} forget={() => { setFailure(""); setTarget(account); }} />)}
      <div className="account-tile"><button className="signin-account" type="button" disabled={busy} onClick={other}>
        <span className="account-new"><Plus size={28} /></span>
        <strong>{desktop ? t("Add account", "添加账号") : t("Other account", "其他账号")}</strong>
      </button></div>
    </div>
    {target && <Dialog className="forget-confirm" title={t("Forget account?", "忘记账号？")} closeDisabled={working} close={() => setTarget(undefined)}>
      <div className="account-summary">
        <SavedPortrait account={target} />
        <div><strong dir="auto">{savedName(target)}</strong><small dir="ltr">{hostName(target.server)}</small></div>
      </div>
      <p>{t("This removes quick sign-in on this device. Your local chat history stays here.",
        "将移除这台设备上的快捷登录，保留本机聊天记录。")}</p>
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      <div className="dialog-actions">
        <button type="button" disabled={working} className="button subtle" onClick={() => setTarget(undefined)}>{actions.cancel}</button>
        <button type="button" disabled={working} className="button danger" onClick={() => void forget()}>{t("Forget account", "忘记账号")}</button>
      </div>
    </Dialog>}
  </>;
}
