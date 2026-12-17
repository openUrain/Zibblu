import type { Directory, Profile } from "./api";

export function lookupHandle(input: string) {
  return input.trim().replace(/^@/, "");
}

export function contactStatus(profile: Profile, directory: Pick<Directory, "contacts" | "pending_contacts">,
  own: string, queued: ReadonlySet<string>) {
  const id = profile.user.id;
  if (id === own || profile.relation === "own") return "own";
  if (directory.contacts.some(contact => contact.id === id)) return "contact";
  const pending = directory.pending_contacts.find(request => request.user.id === id);
  if (pending) return pending.incoming ? "incoming" : "outgoing";
  return profile.relation === "stranger" && queued.has(id) ? "queued" : profile.relation;
}
