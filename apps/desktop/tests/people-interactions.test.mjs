import test from "node:test";
import assert from "node:assert/strict";
import { contactStatus, lookupHandle } from "../src/contact-request.ts";
import { currentDevice, deviceLabels, updateNearby } from "../src/nearby-selection.ts";

const person = { id: "contact", handle: "River" };
const profile = { user: person, relation: "stranger" };
const directory = { contacts: [], pending_contacts: [] };
const listed = { id: "12345678-aaaa", matched_account: person };
const unknown = { id: "12345678-bbbb", matched_account: null };
const ready = devices => ({ status: "ready", devices });

test("accepts a pasted @handle without enabling a blank lookup", () => {
  assert.equal(lookupHandle("  @River "), "River");
  assert.equal(lookupHandle("River"), "River");
  assert.equal(lookupHandle(" @ "), "");
  assert.equal(lookupHandle("a@b"), "a@b");
});

test("only an unrequested stranger can receive a new request", () => {
  const queued = new Set([person.id]);
  assert.equal(contactStatus(profile, directory, "me", new Set()), "stranger");
  assert.equal(contactStatus(profile, directory, "me", queued), "queued");
  assert.equal(contactStatus(profile, directory, person.id, queued), "own");
  for (const relation of ["contact", "incoming", "outgoing", "own"]) {
    assert.equal(contactStatus({ ...profile, relation }, directory, "me", queued), relation);
  }
  for (const incoming of [true, false]) {
    const current = { ...directory, pending_contacts: [{ user: person, incoming }] };
    assert.equal(contactStatus(profile, current, "me", queued), incoming ? "incoming" : "outgoing");
  }
  assert.equal(contactStatus(profile, { ...directory, contacts: [person] }, "me", queued), "contact");
});

test("keeps device slots stable when discovery order changes and appends new arrivals", () => {
  const third = { id: "abcdf1234", matched_account: null };
  const first = ready([listed, unknown]);
  const after = updateNearby(first, ready([third, unknown, listed]));
  assert.deepEqual(after.devices, [listed, unknown, third]);
  assert.deepEqual(updateNearby(after, ready([third, listed])).devices, [listed, third]);
  assert.equal(currentDevice(after, listed), listed);
  assert.equal(currentDevice(after, null), undefined);
});

test("never transfers a choice to a changed, newly matched or absent identity", () => {
  assert.equal(currentDevice(ready([{ ...listed, matched_account: null }]), listed), undefined);
  assert.equal(currentDevice(ready([{ ...unknown, matched_account: person }]), unknown), undefined);
  assert.equal(currentDevice(ready([{ ...listed, matched_account: { id: "other" } }]), listed), undefined);
  assert.equal(currentDevice(ready([{ ...listed, id: "other" }]), listed), undefined);
  for (const status of ["starting", "discovery_failed", "network_unavailable", "permission_denied"]) {
    const stale = { status, devices: [listed] };
    assert.equal(currentDevice(stale, listed), undefined);
    assert.deepEqual(updateNearby(ready([listed]), stale).devices, []);
  }
});

test("extends colliding device identifiers without exposing full IDs in the usual case", () => {
  const third = { id: "a12345cd-eee", matched_account: null };
  const labels = deviceLabels([listed, third, unknown]);
  assert.notEqual(labels.get(listed.id), labels.get(unknown.id));
  assert.equal(labels.get(third.id), "a12345cd");
  assert.deepEqual(labels, deviceLabels([unknown, listed, third]));
});
