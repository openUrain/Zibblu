import { memo } from "react";
import type { User } from "./api";

export const covers = ["tide", "arcade", "garden", "orbit", "summit", "tempo"]
  .map(name => new URL(`./art/covers/${name}.svg`, import.meta.url).href);

const portraitUrl = (id: string) => new URL(`./art/portraits/${id}.webp`, import.meta.url).href;
export const femalePortraits = ["01", "03", "05", "07", "09", "13", "16", "17", "19", "21", "24", "11"].map(portraitUrl);
export const malePortraits = ["02", "04", "06", "08", "10", "12", "14", "15", "18", "20", "22", "23"].map(portraitUrl);
export const portraits = femalePortraits.flatMap((url, i) => [url, malePortraits[i]]);


// Account IDs give a repeatable random choice without storing or transmitting a preference.
function pick(urls: string[], seed: string) {
  let hash = 2166136261;
  for (const char of seed) hash = Math.imul(hash ^ char.codePointAt(0)!, 16777619);
  return urls[(hash >>> 0) % urls.length];
}

export const defaultCover = (id: string) => pick(covers, "cover/" + id);

export function defaultPortrait(id: string, gender?: User["gender"]) {
  const pool = gender === "female" ? femalePortraits : gender === "male" ? malePortraits : portraits;
  return pick(pool, id);
}

export const AvatarFace = memo(function AvatarFace({ seed, gender }: { seed: string; gender?: User["gender"] }) {
  return <img className="avatar-face" src={defaultPortrait(seed, gender)} alt="" loading="lazy" />;
});
