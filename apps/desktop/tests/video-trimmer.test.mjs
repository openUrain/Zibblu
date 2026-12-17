import assert from "node:assert/strict";
import test from "node:test";
import {
  atTime, audioGain, CLIP_LIMIT, CLIP_MIN, clipEnd, clipLimits, commitTrimHistory, createTrimHistory, cutRate,
  editFrameRate, entireSource, fadeLimit, focusClip, formatTrimTime, moveClip, parseTrimTime, redoTrimHistory, removeClip,
  rulerInterval, sameClips, samePlan, sequenceBounds, setFade, snapTime, sourceEnd, splitAt, stepFrame, trimClip,
  undoTrimHistory,
} from "../src/video-trimmer.ts";

const base = (duration = 10, audio = true) => createTrimHistory(entireSource(duration, audio)).present;
const pick = (state, track, index) => ({ ...state, selected: { track, index } });
const detach = state => ({ ...state, plan: { ...state.plan, linked: false } });

test("timecode uses milliseconds and handles rollover and short user input", () => {
  assert.equal(formatTrimTime(1 / 30), "00:00.033");
  assert.equal(formatTrimTime(59.9999), "01:00.000");
  assert.equal(formatTrimTime(3600.125), "01:00:00.125");
  assert.equal(formatTrimTime(-1), "00:00.000");
  assert.equal(formatTrimTime(NaN), "00:00.000");
  assert.equal(parseTrimTime("01:00:00.125"), 3600.125);
  assert.equal(parseTrimTime(" 1：02，15 "), 62.15);
  assert.equal(parseTrimTime(".125"), 0.125);
  assert.equal(parseTrimTime("62.000"), 62);
  for (const text of ["", "1:60", "0:60:22", "-1", "2:", "1.0:1", "abc", "1e2", "12.0059", "00:01:02:03"]) {
    assert.equal(parseTrimTime(text), null, text);
  }
});

test("frame steps land on the next frame after pausing between frames", () => {
  assert.equal(stepFrame(1.023, 30, 1), 31 / 30);
  assert.equal(stepFrame(1.023, 30, -1), 1);
  assert.equal(stepFrame(1, 0, 1), 31 / 30);
  assert.equal(stepFrame(0, 24, -1), 0);
  assert.equal(stepFrame(60, 24, 1, 0, 60.017), 60.017);
  for (const fps of [24, 30, 30000 / 1001]) {
    let sec = 0;
    for (let i = 0; i < 1000; i++) sec = stepFrame(sec, fps, 1);
    assert.equal(sec, 1000 / fps);
    for (let i = 0; i < 1000; i++) sec = stepFrame(sec, fps, -1);
    assert.equal(sec, 0);
  }
});

test("ruler labels adapt to viewport, long footage, and sub-second clips", () => {
  for (const length of [0.2, 5, 135, 3570, 7200, 28800]) {
    for (const width of [100, 250, 440, 700, 1300, 3500]) {
      const step = rulerInterval(length, width);
      assert.ok(width * step / length >= 76 - 1e-4);
      assert.ok(step > 0);
    }
  }
});

test("source edges and minimum clip duration at integer and fractional frame rates", () => {
  const duration = 60.017;
  const original = base(duration);
  for (const fps of [1, 5, 10, 24, 30, 60, 120, 30000 / 1001, 0, NaN]) {
    const { high } = clipLimits(original, "start", duration, fps);
    const tail = trimClip(original, "start", 75, duration, fps);
    assert.ok(focusClip(tail).length >= CLIP_MIN - 1e-6);
    assert.equal(focusClip(tail).source, high);
    assert.equal(focusClip(tail).source, snapTime(high, fps, duration));
    const head = trimClip(original, "end", -1, duration, fps);
    assert.ok(focusClip(head).length >= CLIP_MIN - 1e-6);
    assert.ok(samePlan(trimClip(head, "end", duration, duration, fps).plan, original.plan));
    assert.ok(samePlan(trimClip(tail, "start", 0, duration, fps).plan, original.plan));
  }
});

test("video edits never leave a subframe tail on low-rate media", () => {
  assert.equal(editFrameRate(.3), 1);
  assert.equal(editFrameRate(480), 240);
  const original = base(5.04);
  assert.equal(splitAt(original, 5, 10), original);
  assert.ok(focusClip(trimClip(original, "start", 5, 5.04, 10)).length >= .1);
  const linkedSound = pick(original, "audio", 0);
  assert.equal(splitAt(linkedSound, 5, 10), linkedSound);
  const independent = detach(linkedSound);
  assert.equal(splitAt(independent, 5, 10).plan.audio.length, 2);
  for (const fps of [1, 5, 10, 24, 23.976, 30, 240, 480]) {
    const rate = editFrameRate(fps);
    for (let i = 1; i <= 400; i++) {
      const time = snapTime(i / 80, fps, 5.04);
      const next = splitAt(original, time, fps);
      for (const clip of next.plan.video) {
        assert.ok(Math.round(clipEnd(clip) * rate) > Math.round(clip.at * rate));
      }
    }
  }
});

test("a linked deletion closes the gap on both tracks and preserves source offsets", () => {
  const split = splitAt(splitAt(base(), 2), 6);
  const state = removeClip(pick(split, "audio", 1));
  assert.deepEqual(state.plan.video, [{ at: 0, length: 2, source: 0 }, { at: 2, length: 4, source: 6 }]);
  assert.ok(sameClips(state.plan.video, state.plan.audio));
  assert.deepEqual(sequenceBounds(state.plan), { start: 0, end: 6 });
  assert.equal(atTime(state.plan.video, 2).source, 6);
  assert.equal(atTime(state.plan.video, 6), undefined);
  assert.equal(atTime(state.plan.video, -.1), undefined);
});

test("silent originals ripple but explicitly removed audio leaves the video independent", () => {
  const plan = entireSource(10, false);
  for (const wasAudible of [true, false]) {
    const state = createTrimHistory(plan, wasAudible).present;
    const split = splitAt(splitAt(state, 2), 5);
    const middle = pick(split, "video", 1);
    const cut = removeClip(middle);
    assert.equal(cut.plan.video[1].at, wasAudible ? 5 : 2);
    assert.equal(cut.plan.audio.length, 0);
    assert.equal(cut.plan.linked, false);
    assert.equal(trimClip(middle, "end", 4, 10, 30).plan.video[2].at, wasAudible ? 5 : 4);
  }
});

test("a linked edge trim ripples neighbours and can restore the original bounds", () => {
  const state = splitAt(splitAt(base(), 2), 6);
  const clip = pick(state, "video", 1);
  const mid = trimClip(clip, "start", 3, 10, 30);
  assert.deepEqual(mid.plan.video, [
    { source: 0, at: 0, length: 2 },
    { source: 3, at: 2, length: 3 },
    { source: 6, at: 5, length: 4 },
  ]);
  assert.ok(samePlan(trimClip(mid, "start", 2, 10, 30).plan, state.plan));
  const out = trimClip(clip, "end", 5, 10, 30);
  assert.equal(out.plan.audio[2].at, 5);
  assert.ok(samePlan(trimClip(out, "end", 6, 10, 30).plan, state.plan));
});

test("detached tracks allow gaps, independent trim, silent output and removal of all audio", () => {
  const state = detach(splitAt(splitAt(base(), 2), 6));
  const audio = removeClip(pick(state, "audio", 1));
  assert.deepEqual(audio.plan.video, state.plan.video);
  assert.equal(atTime(audio.plan.audio, 2), undefined);
  assert.equal(atTime(audio.plan.audio, 6).source, 6);
  const trim = trimClip(audio, "start", 7, 10, 25);
  assert.equal(focusClip(trim).at, 7);
  assert.equal(atTime(trim.plan.audio, 6), undefined);
  assert.deepEqual(sequenceBounds(trim.plan), { start: 0, end: 10 });
  const video = trimClip(pick(trim, "video", 2), "end", 8, 10, 25);
  assert.deepEqual(sequenceBounds(video.plan), { start: 0, end: 10 });
  assert.deepEqual(sequenceBounds({ ...video.plan, muted: true }), { start: 0, end: 8 });
  const silent = removeClip(removeClip(audio));
  assert.equal(silent.selected.track, "video");
  assert.deepEqual(silent.plan.audio, []);
  assert.equal(silent.plan.video, state.plan.video);
});

test("unlinked audio can be trimmed and stepped in milliseconds without changing the video", () => {
  const linked = pick(base(), "audio", 0);
  const detached = detach(linked);
  assert.equal(cutRate(linked, 10), 10);
  assert.equal(cutRate(detached, 10), 1000);
  assert.equal(focusClip(trimClip(linked, "start", 1.234, 10, 10)).source, 1.2);
  const first = trimClip(detached, "start", 1.234, 10, 10);
  const last = trimClip(first, "end", 1.28, 10, 10);
  assert.equal(focusClip(last).source, 1.234);
  assert.equal(Math.round(focusClip(last).length * 1000), 46);
  assert.equal(stepFrame(1.234, cutRate(detached, 10), 1), 1.235);
  assert.equal(focusClip(trimClip(last, "start", 2, 10, 10)).source, 1.24);
  assert.deepEqual(last.plan.video, linked.plan.video);
});

test("independent clips can move within a gap or exchange order without overlap", () => {
  const state = removeClip(pick(detach(splitAt(splitAt(base(), 2), 6)), "video", 1));
  const shifted = moveClip(state, 3, 10);
  assert.deepEqual(focusClip(shifted), { at: 3, length: 4, source: 6 });
  assert.equal(shifted.plan.audio, state.plan.audio);
  const clamped = moveClip(state, 1.1, 10);
  assert.equal(focusClip(clamped).at, 2);
  const swapped = moveClip(state, 0, 10);
  assert.deepEqual(swapped.plan.video, [{ at: 0, length: 4, source: 6 }, { at: 8, length: 2, source: 0 }]);
  assert.ok(samePlan(moveClip(swapped, 8, 10).plan, state.plan));
  const linked = splitAt(splitAt(base(), 2), 6);
  const first = moveClip(linked, 0, 10);
  assert.equal(focusClip(first).source, 6);
  assert.ok(sameClips(first.plan.video, first.plan.audio));
  assert.ok(samePlan(moveClip(first, 6, 10).plan, linked.plan));
});

test("guardrails prevent empty video, cuts outside the footage, tiny cuts, and too many segments", () => {
  for (const state of [base(), base(10, false), detach(base())]) {
    assert.equal(removeClip(state), state);
    for (const time of [-1, 0, .039, 9.961, 10, NaN, Infinity]) assert.equal(splitAt(state, time), state);
  }
  let state = base();
  for (let i = 1; i < CLIP_LIMIT; i++) state = splitAt(state, i / 10);
  assert.equal(state.plan.video.length, CLIP_LIMIT);
  assert.equal(splitAt(state, 9), state);
});

test("selection stays out of edit history, a completed gesture adds one undo and a new edit clears redo", () => {
  const init = createTrimHistory(base().plan);
  const selected = commitTrimHistory(init, pick(init.present, "audio", 0));
  assert.equal(selected.past.length, 0);
  const a = trimClip(selected.present, "start", .366, 10, 30);
  const next = commitTrimHistory(selected, a);
  const same = commitTrimHistory(next, trimClip(a, "start", .367, 10, 30));
  assert.deepEqual(next, same);
  assert.deepEqual(undoTrimHistory(next).present, selected.present);
  assert.deepEqual(redoTrimHistory(undoTrimHistory(next)), next);
  assert.equal(commitTrimHistory(undoTrimHistory(next), splitAt(selected.present, 5)).future.length, 0);
  let history = init;
  for (let i = 0; i < 110; i++) {
    history = commitTrimHistory(history, trimClip(history.present, "end", i % 2 ? 8 : 7, 10, 30));
  }
  assert.equal(history.past.length, 100);
});

test("random edits at fractional rates preserve the native ordered non-overlap contract", () => {
  const duration = 27.145;
  const fps = 30000 / 1001;
  let seed = 312;
  const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
  for (const linked of [true, false]) {
    let state = linked ? base(duration) : detach(base(duration));
    for (let i = 0; i < 3000; i++) {
      const track = random() < .5 && state.plan.audio.length ? "audio" : "video";
      state = pick(state, track, Math.floor(random() * state.plan[track].length));
      const clip = focusClip(state);
      const time = snapTime(random() * duration, fps, duration);
      switch (Math.floor(random() * 6)) {
        case 0: state = splitAt(state, clip.at + clip.length / 2); break;
        case 1: state = removeClip(state); break;
        case 2: state = trimClip(state, "start", time, duration, fps); break;
        case 3: state = trimClip(state, "end", time, duration, fps); break;
        default: state = moveClip(state, time, duration);
      }
      assert.ok(focusClip(state));
      if (linked) assert.ok(sameClips(state.plan.video, state.plan.audio));
      for (const clips of [state.plan.video, state.plan.audio]) {
        let last = 0;
        for (const part of clips) {
          assert.ok(part.at >= last - .000001);
          assert.ok(part.length >= CLIP_MIN - .000001);
          assert.ok(part.source >= -.000001 && sourceEnd(part) <= duration + .000001);
          assert.ok(clipEnd(part) <= duration + .000001);
          last = clipEnd(part);
        }
      }
    }
  }
});

test("A1 fade lengths are independent millisecond values and omitted when zero", () => {
  const video = base();
  assert.equal(setFade(video, "fade_in", 1), video);
  const audio = pick(video, "audio", 0);
  const incoming = setFade(audio, "fade_in", .22851);
  const both = setFade(incoming, "fade_out", 9.999);
  assert.equal(focusClip(both).fade_in, .229);
  assert.equal(focusClip(both).fade_out, 9.771);
  assert.equal(fadeLimit(focusClip(both), "fade_in"), .229);
  assert.equal(setFade(both, "fade_in", NaN), both);
  assert.equal(setFade(both, "fade_out", 25), both);
  assert.equal(both.plan.video, video.plan.video);
  assert.ok(sameClips(both.plan.video, both.plan.audio));
  assert.ok(!samePlan(audio.plan, both.plan));
  const reset = setFade(setFade(both, "fade_in", -1), "fade_out", 0);
  assert.deepEqual(reset, audio);
  assert.ok(samePlan(audio.plan, reset.plan));
});

test("preview gain is linear, depends on sequence time and stays at unity for dry sound", () => {
  const clip = { source: 40, at: 2, length: 4, fade_in: .5, fade_out: 1 };
  for (const [time, gain] of [[2, 0], [2.125, .25], [2.25, .5], [2.5, 1], [4.5, 1], [5, 1], [5.75, .25], [6, 0]]) {
    assert.equal(audioGain(clip, time), gain);
    assert.equal(audioGain({ source: 40, at: 2, length: 4 }, time), 1);
  }
});

test("splits preserve only outside fades, even when a linked split is made from V1", () => {
  const state = setFade(setFade(pick(base(), "audio", 0), "fade_in", 3), "fade_out", 4);
  for (const [time, left, right] of [[2, 2, 4], [4, 3, 4], [7, 3, 3]]) {
    const split = splitAt(pick(state, "video", 0), time);
    assert.deepEqual(split.plan.audio[0], { source: 0, length: time, at: 0, fade_in: left });
    assert.deepEqual(split.plan.audio[1], { source: time, length: 10 - time, at: time, fade_out: right });
    assert.deepEqual(split.plan.video, splitAt(base(), time).plan.video);
  }
  const separated = detach(state);
  assert.deepEqual(splitAt(separated, 8).plan.video, state.plan.video);
  assert.deepEqual(splitAt(pick(separated, "video", 0), 8).plan.audio, state.plan.audio);
});

test("edge trims clamp one fade first and preserve the other wherever possible", () => {
  const sound = setFade(setFade(pick(base(), "audio", 0), "fade_in", 3), "fade_out", 4);
  const video = pick(sound, "video", 0);
  assert.deepEqual(trimClip(video, "start", 5, 10, 30).plan.audio,
    [{ source: 5, at: 5, length: 5, fade_in: 1, fade_out: 4 }]);
  assert.deepEqual(trimClip(video, "end", 5, 10, 30).plan.audio,
    [{ source: 0, at: 0, length: 5, fade_in: 3, fade_out: 2 }]);
  assert.deepEqual(trimClip(video, "end", 1, 10, 30).plan.audio,
    [{ source: 0, at: 0, length: 1, fade_in: 1 }]);
  assert.deepEqual(trimClip(video, "end", 1, 10, 30).plan.video, [{ source: 0, at: 0, length: 1 }]);
});

test("reordering, deleting and undoing retain the correct A1 envelope, without leaking it onto V1", () => {
  const split = splitAt(base(), 4);
  const selected = pick(split, "audio", 0);
  const init = createTrimHistory(selected.plan);
  const next = setFade(selected, "fade_out", 1.25);
  const history = commitTrimHistory(init, next);
  assert.equal(history.past.length, 1);
  assert.deepEqual(undoTrimHistory(history), { ...init, future: [next] });
  assert.deepEqual(redoTrimHistory(undoTrimHistory(history)), history);
  const moved = moveClip(pick(next, "video", 0), 6, 10);
  assert.deepEqual(moved.plan.audio[1], { source: 0, at: 6, length: 4, fade_out: 1.25 });
  assert.deepEqual(moved.plan.video[1], { source: 0, at: 6, length: 4 });
  const kept = removeClip(pick(moved, "video", 0));
  assert.deepEqual(kept.plan.audio, [{ source: 0, at: 0, length: 4, fade_out: 1.25 }]);
  assert.deepEqual(kept.plan.video, [{ source: 0, at: 0, length: 4 }]);
});

test("fractional frame boundaries keep both fades inside every segment after repeated edits", () => {
  let seed = 192;
  const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
  const duration = 18.03125;
  const fps = 30000 / 1001;
  for (const original of [base(duration), detach(base(duration))]) {
    let state = original;
    for (let i = 0; i < 1500; i++) {
      state = pick(state, "audio", Math.floor(random() * state.plan.audio.length));
      const segment = focusClip(state);
      const length = segment.length;
      state = setFade(state, random() < .5 ? "fade_in" : "fade_out", random() * length * 2);
      if (state.plan.linked && i % 2) state = pick(state, "video", state.selected.index);
      switch (i % 5) {
        case 0: state = splitAt(state, segment.at + random() * length, fps); break;
        case 1: state = trimClip(state, "start", random() * duration, duration, fps); break;
        case 2: state = trimClip(state, "end", random() * duration, duration, fps); break;
        case 3: state = moveClip(state, random() * duration, duration); break;
        case 4:
          if (state.plan.audio.length > 2) state = removeClip(state);
          break;
      }
      assert.ok(state.plan.video.every(c => c.fade_in === undefined && c.fade_out === undefined));
      if (state.plan.linked) assert.ok(sameClips(state.plan.video, state.plan.audio));
      for (const part of state.plan.audio) {
        assert.ok((part.fade_in ?? 0) + (part.fade_out ?? 0) <= part.length + 1e-6);
        assert.ok(part.fade_in === undefined || part.fade_in > 0);
        assert.ok(part.fade_out === undefined || part.fade_out > 0);
      }
    }
  }
});
