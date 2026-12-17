import type { Discovery, NearbyDevice } from "./api";

// Discovery order can change on every poll. Never let a new device take the
// place of a selected identity, including a device that has just been matched.
export function updateNearby(previous: Discovery, next: Discovery): Discovery {
  if (next.status !== "ready") return { status: next.status, devices: [] };
  const remaining = new Map(next.devices.map(device => [device.id, device]));
  const devices: NearbyDevice[] = [];
  for (const item of previous.devices) {
    const device = remaining.get(item.id);
    if (device) {
      devices.push(device);
      remaining.delete(item.id);
    }
  }
  return { status: next.status, devices: devices.concat([...remaining.values()]) };
}

export function currentDevice(discovery: Discovery, choice: NearbyDevice | null | undefined) {
  if (!choice || discovery.status !== "ready") return undefined;
  return discovery.devices.find(device => device.id === choice.id
    && device.matched_account?.id === choice.matched_account?.id);
}

export function deviceLabels(devices: NearbyDevice[]) {
  const labels = new Map<string, string>();
  const ids = devices.map(device => device.id).sort();
  for (let i = 0; i < ids.length; i++) {
    const id = ids[i];
    let length = 8;
    while (length < id.length && (ids[i - 1]?.startsWith(id.slice(0, length)) || ids[i + 1]?.startsWith(id.slice(0, length)))) length++;
    labels.set(id, id.slice(0, length));
  }
  return labels;
}
