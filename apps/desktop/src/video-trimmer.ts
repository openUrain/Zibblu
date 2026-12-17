import type { VideoEditPlan, VideoEditSegment } from "./media-viewer-types";

export type Track = "video" | "audio";
export interface ClipSelection {
  track: Track;
  index: number;
}
export interface Sequence {
  plan: VideoEditPlan;
  selected: ClipSelection;
  videoOnly: boolean;
}

export const CLIP_MIN = 0.04;
export const CLIP_LIMIT = 64;
const EPS = 1e-6;
const near = (a: number, b: number) => Math.abs(a - b) < EPS;
export const clipEnd = (clip: VideoEditSegment) => clip.at + clip.length;
export const sourceEnd = (clip: VideoEditSegment) => clip.source + clip.length;
const trackEnd = (clips: VideoEditSegment[]) => clips.length ? clipEnd(clips[clips.length - 1]) : 0;

export function entireSource(duration: number, hasAudio: boolean): VideoEditPlan {
  const clip = { source: 0, length: duration, at: 0 };
  return { video: [clip], audio: hasAudio ? [clip] : [], linked: hasAudio, muted: false };
}

export function sequenceBounds(plan: VideoEditPlan) {
  const start = Math.min(plan.video[0]?.at ?? Infinity, plan.muted ? Infinity : plan.audio[0]?.at ?? Infinity);
  const end = Math.max(trackEnd(plan.video), plan.muted ? 0 : trackEnd(plan.audio));
  return { start: Number.isFinite(start) ? start : 0, end };
}

export function atTime(clips: VideoEditSegment[], time: number) {
  return clips.find(clip => time >= clip.at && time < clipEnd(clip));
}

export function sameClips(a: VideoEditSegment[], b: VideoEditSegment[]) {
  return a.length === b.length && a.every((clip, i) => near(clip.source, b[i].source)
    && near(clip.length, b[i].length) && near(clip.at, b[i].at));
}

export function samePlan(a: VideoEditPlan, b: VideoEditPlan) {
  return a.muted === b.muted && a.linked === b.linked && sameClips(a.video, b.video) && sameClips(a.audio, b.audio)
    && a.audio.every((clip, i) => near(clip.fade_in ?? 0, b.audio[i].fade_in ?? 0)
      && near(clip.fade_out ?? 0, b.audio[i].fade_out ?? 0));
}

export type FadeEdge = "fade_in" | "fade_out";

export function fadeLimit(clip: VideoEditSegment, edge: FadeEdge) {
  const other = edge === "fade_in" ? clip.fade_out : clip.fade_in;
  return Math.max(0, Math.floor((clip.length - (other ?? 0)) * 1000 + EPS) / 1000);
}

function pictureOnly({ at, source, length }: VideoEditSegment): VideoEditSegment {
  return { at, source, length };
}

// Store integer-millisecond lengths, keeping the opposite end intact first
// when the editor shortens a clip. Omit zeroes from the native plan.
function fades(clip: VideoEditSegment, incoming: number, outgoing: number, edited: FadeEdge) {
  const result = pictureOnly(clip);
  const total = Math.floor(clip.length * 1000 + EPS);
  let start = Math.max(0, Math.min(total, Math.round(incoming * 1000)));
  let end = Math.max(0, Math.min(total, Math.round(outgoing * 1000)));
  if (edited === "fade_in") start = Math.min(start, total - end);
  else end = Math.min(end, total - start);
  if (start > 0) result.fade_in = start / 1000;
  if (end > 0) result.fade_out = end / 1000;
  return result;
}

export function setFade(state: Sequence, edge: FadeEdge, seconds: number): Sequence {
  const { plan, selected: { track, index } } = state;
  if (track !== "audio" || !Number.isFinite(seconds)) return state;
  const clip = plan.audio[index];
  const next = fades(clip, edge === "fade_in" ? seconds : clip.fade_in ?? 0,
    edge === "fade_out" ? seconds : clip.fade_out ?? 0, edge);
  if (near(next[edge] ?? 0, clip[edge] ?? 0)) return state;
  const audio = plan.audio.slice();
  audio[index] = next;
  return { ...state, plan: { ...plan, audio } };
}

export function audioGain(clip: VideoEditSegment, time: number) {
  const incoming = clip.fade_in ? (time - clip.at) / clip.fade_in : 1;
  const outgoing = clip.fade_out ? (clipEnd(clip) - time) / clip.fade_out : 1;
  return Math.max(0, Math.min(1, incoming, outgoing));
}

export function focusClip({ plan, selected }: Sequence): VideoEditSegment {
  return plan[selected.track][selected.index];
}

// A silent original has no second track to unlink. It should ripple like
// linked footage, even though its IPC plan cannot contain an audio segment.
const ripple = (state: Sequence) => state.plan.linked || state.videoOnly;

// A linked edit uses A1 as the timing source so effects follow the correct
// segment through splits and reordering. V1 never receives audio effects.
const editTrack = ({ plan, selected }: Sequence) => plan.linked ? plan.audio : plan[selected.track];

function changeTrack(state: Sequence, clips: VideoEditSegment[], index = state.selected.index): Sequence {
  const { plan, selected: { track } } = state;
  const next = plan.linked ? { ...plan, video: clips.map(pictureOnly), audio: clips } : { ...plan, [track]: clips };
  return {
    ...state,
    plan: next,
    selected: clips.length ? { track, index: Math.min(index, clips.length - 1) } : { track: "video", index: 0 },
  };
}

export function editFrameRate(fps: number) {
  return Number.isFinite(fps) && fps > 0 ? Math.max(1, Math.min(240, fps)) : 30;
}

export function cutRate(state: Sequence, fps: number) {
  return !state.plan.linked && state.selected.track === "audio" ? 1000 : editFrameRate(fps);
}

function minimumClip(state: Sequence, rate: number) {
  // The exporter rounds timeline boundaries to whole frames. A 40 ms tail
  // alone can round to zero at low rates (e.g. a 5.04 s source at 10 fps).
  return state.plan.linked || state.selected.track === "video" ? Math.max(CLIP_MIN, 1 / rate) : CLIP_MIN;
}

export function splitAt(state: Sequence, time: number, fps = 30): Sequence {
  const clips = editTrack(state);
  const minimum = minimumClip(state, editFrameRate(fps));
  const index = clips.findIndex(clip => time - clip.at >= minimum - EPS && clipEnd(clip) - time >= minimum - EPS);
  if (index < 0 || clips.length >= CLIP_LIMIT) return state;
  const clip = clips[index];
  const length = time - clip.at;
  const updated = clips.slice();
  updated.splice(index, 1,
    fades({ ...clip, length }, clip.fade_in ?? 0, 0, "fade_in"),
    fades({ at: time, source: clip.source + length, length: clip.length - length }, 0, clip.fade_out ?? 0, "fade_out"));
  return changeTrack(state, updated, index + 1);
}

export function removeClip(state: Sequence) {
  const { index } = state.selected;
  const clips = editTrack(state);
  if (clips.length === 1 && (state.selected.track === "video" || state.plan.linked)) return state;
  const updated = clips.slice();
  const [removed] = updated.splice(index, 1);
  if (ripple(state)) {
    for (let i = index; i < updated.length; i++) updated[i] = { ...updated[i], at: Math.max(0, updated[i].at - removed.length) };
  }
  return changeTrack(state, updated);
}

// FFprobe reports an average rate. Use its frame grid for edits, preserving the
// exact start and end even when the media ends on an incomplete frame.
export function snapTime(time: number, fps: number, duration: number) {
  const rate = Number.isFinite(fps) && fps > 0 ? fps : 30;
  if (time >= duration - .0005) return duration;
  return Math.max(0, Math.min(duration, Math.round(time * rate) / rate));
}

export function clipLimits(state: Sequence, edge: TrimEdge, duration: number, fps: number) {
  const { index } = state.selected;
  const clips = editTrack(state);
  const clip = clips[index];
  const before = index > 0 ? clipEnd(clips[index - 1]) : 0;
  const after = ripple(state) ? clipEnd(clip) + duration - trackEnd(clips) : clips[index + 1]?.at ?? duration;
  const rate = cutRate(state, fps);
  const minimum = minimumClip(state, rate);
  if (edge === "start") {
    const room = ripple(state) && index > 0 ? duration - trackEnd(clips) : clip.at - before;
    const low = Math.max(0, clip.source - room);
    const high = Math.max(clip.source, Math.floor((sourceEnd(clip) - minimum) * rate + EPS) / rate);
    return { low, high };
  }
  const low = Math.min(sourceEnd(clip), Math.ceil((clip.source + minimum) * rate - EPS) / rate);
  const high = Math.min(duration, sourceEnd(clip) + (after - clipEnd(clip)));
  return { low, high };
}

export function trimClip(state: Sequence, edge: TrimEdge, time: number, duration: number, fps: number) {
  const { index } = state.selected;
  const clips = editTrack(state);
  const clip = clips[index];
  const { low, high } = clipLimits(state, edge, duration, fps);
  const value = Math.min(high, Math.max(low, snapTime(time, cutRate(state, fps), duration)));
  const start = edge === "start" ? value : clip.source;
  const end = edge === "end" ? value : sourceEnd(clip);
  if (!Number.isFinite(time) || end - start < minimumClip(state, editFrameRate(fps)) - EPS) return state;
  const updated = clips.slice();
  const at = ripple(state) && index > 0 ? clip.at : Math.max(0, clip.at + (start - clip.source));
  updated[index] = fades({ source: start, length: end - start, at }, clip.fade_in ?? 0, clip.fade_out ?? 0,
    edge === "start" ? "fade_in" : "fade_out");
  if (ripple(state)) {
    const delta = clipEnd(updated[index]) - clipEnd(clip);
    for (let i = index + 1; i < updated.length; i++) updated[i] = { ...updated[i], at: updated[i].at + delta };
  }
  return changeTrack(state, updated);
}

export function moveClip(state: Sequence, time: number, duration: number) {
  const { index } = state.selected;
  const clips = editTrack(state);
  const clip = clips[index];
  if (!Number.isFinite(time) || near(time, clip.at)) return state;
  const updated = clips.slice();
  // Crossing a neighbour's midpoint exchanges their order on this track.
  // Unoccupied space between those clips stays unchanged.
  if (time > clip.at) {
    let i = index;
    for (; i < clips.length - 1; i++) {
      const next = clips[i + 1];
      if (time + clip.length < next.at + next.length / 2) break;
      updated[i] = { ...next, at: updated[i].at };
      updated[i + 1] = { ...clip, at: clipEnd(next) - clip.length };
    }
    if (i !== index) return changeTrack(state, updated, i);
  } else {
    let i = index;
    for (; i > 0; i--) {
      const previous = clips[i - 1];
      if (time > previous.at + previous.length / 2) break;
      updated[i] = { ...previous, at: clipEnd(updated[i]) - previous.length };
      updated[i - 1] = { ...clip, at: previous.at };
    }
    if (i !== index) return changeTrack(state, updated, i);
  }
  if (ripple(state) && clips.length > 1) return state;
  const before = index > 0 ? clipEnd(clips[index - 1]) : 0;
  const after = clips[index + 1]?.at ?? duration;
  updated[index] = { ...clip, at: Math.max(before, Math.min(time, after - clip.length)) };
  return changeTrack(state, updated);
}

export interface TrimHistoryState {
  past: Sequence[];
  present: Sequence;
  future: Sequence[];
}

export function createTrimHistory(plan: VideoEditPlan, hasAudio = plan.audio.length > 0): TrimHistoryState {
  return { past: [], present: { plan, videoOnly: !hasAudio, selected: { track: "video", index: 0 } }, future: [] };
}

export function commitTrimHistory(state: TrimHistoryState, next: Sequence): TrimHistoryState {
  if (samePlan(state.present.plan, next.plan)) return { ...state, present: next };
  return { past: [...state.past.slice(-99), state.present], present: next, future: [] };
}

export function undoTrimHistory(state: TrimHistoryState): TrimHistoryState {
  if (!state.past.length) return state;
  return { past: state.past.slice(0, -1), present: state.past[state.past.length - 1], future: [state.present, ...state.future] };
}

export function redoTrimHistory(state: TrimHistoryState): TrimHistoryState {
  if (!state.future.length) return state;
  return { past: [...state.past, state.present], present: state.future[0], future: state.future.slice(1) };
}

export function stepFrame(
  sec: number,
  fps: number,
  dir: -1 | 1,
  minSec = 0,
  maxSec = Number.POSITIVE_INFINITY,
): number {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  const current = Number.isFinite(sec) ? sec : 0;
  // A scrub, paused playback, or the last partial frame may lie between frame boundaries.
  const frame = current * safeFps;
  const stepped = (dir > 0 ? Math.floor(frame + 1e-7) + 1 : Math.ceil(frame - 1e-7) - 1) / safeFps;
  return Math.max(minSec, Math.min(maxSec, stepped));
}

export function formatTrimTime(sec: number): string {
  const ms = Math.round(Math.max(0, Number.isFinite(sec) ? sec : 0) * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(ms / 3600000);
  const minutes = Math.floor(ms / 60000) % 60;
  const seconds = Math.floor(ms / 1000) % 60;
  return (hours ? pad(hours) + ":" : "") + pad(minutes) + ":" + pad(seconds) + "." + String(ms % 1000).padStart(3, "0");
}

export function parseTrimTime(text: string): number | null {
  const parts = text.trim().replace(/[，,．]/g, ".").split(/[:：]/);
  if (parts.length > 3) return null;
  const seconds = parts.pop()!;
  if (!/^(?:\d+|\d*\.\d{1,3})$/.test(seconds) || (parts.length && Number(seconds) >= 60)) return null;
  if (parts.some(part => !/^\d+$/.test(part)) || (parts.length === 2 && Number(parts[1]) >= 60)) return null;
  const value = parts.reduce((total, part) => total * 60 + Number(part), 0) * 60 + Number(seconds);
  return Number.isSafeInteger(Math.round(value * 1000)) ? value : null;
}

export type TrimEdge = "start" | "end";

export function rulerInterval(duration: number, pixels: number) {
  const minSpacing = duration >= 3600 ? 100 : 76;
  const minStep = duration / Math.max(1, Math.floor(pixels / minSpacing));
  const steps = [.001, .002, .005, .01, .02, .05, .1, .2, .25, .5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600];
  return steps.find(n => n >= minStep) ?? Math.ceil(minStep / 3600) * 3600;
}
