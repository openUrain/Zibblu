import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import { Pause, Play } from "./icons";
import { t } from "./locale";
import type { VideoEditPlan, VideoEditSegment } from "./media-viewer-types";
import { atTime, audioGain, formatTrimTime, sameClips, sequenceBounds } from "./video-trimmer";

export function SpeakerIcon({ muted }: { muted: boolean }) {
  return <svg width="17" height="17" viewBox="0 0 24 24" fill="none" aria-hidden="true"
    stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
    <path d="M11.8 4.1q0-1.1-.9-.4L5.5 8.2H3q-1 0-1 1v5.6q0 1 1 1h2.5l5.4 4.5q.9.7.9-.4Z" />
    {muted ? <path d="m16 9 6 6m0-6-6 6" /> : <path d="M15.6 8.2a5.5 5.5 0 0 1 0 7.6m3.1-10.4a9.5 9.5 0 0 1 0 13.2" />}
  </svg>;
}

type MonitorProps = { plan: VideoEditPlan; videoRef: RefObject<HTMLVideoElement | null> };

type SourcePlayer = {
  media: HTMLMediaElement;
  clip?: VideoEditSegment;
  pending?: Promise<void>;
};

function stop(player: SourcePlayer | null) {
  if (player && !player.media.paused) player.media.pause();
}

// The clock is in sequence time. Keep the original video's audio while both
// tracks and their gain match. A1 timing and fades run on a transient decoder.
function renderSource(player: SourcePlayer, clip: VideoEditSegment | undefined, time: number,
  playing: boolean, fail: () => void) {
  const { media } = player;
  const changed = clip !== player.clip;
  player.clip = clip;
  if (!clip) {
    stop(player);
    return true;
  }
  const mediaEnd = Number.isFinite(media.duration) && media.duration > 0 ? media.duration : Infinity;
  const target = Math.min(mediaEnd, Math.max(0, clip.source + time - clip.at));
  const distance = Math.abs(target - media.currentTime);
  if (!playing) stop(player);
  if (distance > (playing && !changed ? .085 : .001) && (!media.seeking || !playing || changed)) {
    media.currentTime = target;
  }
  if (playing && media.paused && !media.ended && !player.pending) {
    player.pending = media.play().catch((error: DOMException) => {
      if (error.name !== "AbortError") fail();
    }).finally(() => { player.pending = undefined; });
  }
  return !media.seeking && media.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA;
}

export function useSequenceMonitor({ plan, videoRef }: MonitorProps) {
  const [originalMute, setOriginalMute] = useState(false);
  const [quiet, setQuiet] = useState(false);
  const [position, setPosition] = useState(() => sequenceBounds(plan).start);
  const [playing, setPlaying] = useState(false);
  const [failed, setFailed] = useState(false);
  const picture = useRef<SourcePlayer | null>(null);
  const sound = useRef<SourcePlayer | null>(null);
  const cursor = useRef(position);
  const running = useRef(false);
  const frame = useRef(0);
  const previous = useRef(0);
  const splitSound = !plan.muted && !!plan.audio.length &&
    (!sameClips(plan.video, plan.audio) || plan.audio.some(clip => clip.fade_in || clip.fade_out));
  const { start, end } = sequenceBounds(plan);

  function pause(sync = true) {
    const wasPlaying = running.current;
    running.current = false;
    cancelAnimationFrame(frame.current);
    stop(picture.current);
    stop(sound.current);
    setPlaying(false);
    if (wasPlaying && sync) draw(cursor.current);
  }

  function fail() {
    pause(false);
    setFailed(true);
  }

  function draw(time: number) {
    const player = picture.current;
    if (!player) return false;
    const at = Math.abs(end - time) < .00001 ? Math.max(0, end - .00001) : time;
    const clip = atTime(plan.video, at);
    player.media.style.opacity = clip ? "" : "0";
    const pictureReady = renderSource(player, clip, at, running.current, fail);
    const audio = sound.current;
    if (!audio) return pictureReady;
    const segment = atTime(plan.audio, at);
    // Do not change the user's volume. Only the disposable A1 decoder applies
    // the local linear envelope, including during seeks and resumed playback.
    const gain = segment ? audioGain(segment, at) : 0;
    const volume = player.media.volume * gain;
    if (Math.abs(audio.media.volume - volume) > .00001) audio.media.volume = volume;
    return renderSource(audio, segment, at, running.current, fail) && pictureReady;
  }

  function seek(time: number) {
    pause(false);
    cursor.current = time;
    setPosition(time);
    draw(time);
  }

  function tick(now: number) {
    if (!running.current) return;
    const elapsed = Math.max(0, now - previous.current) / 1000;
    previous.current = now;
    // Freeze the cursor while a seek or a local read is outstanding.
    const ready = draw(cursor.current);
    if (ready) {
      cursor.current = Math.min(end, cursor.current + elapsed);
      setPosition(cursor.current);
    }
    if (cursor.current >= end) seek(end);
    else frame.current = requestAnimationFrame(tick);
  }

  function toggle() {
    if (running.current) return pause();
    if (cursor.current < start || cursor.current >= end - .00001) cursor.current = start;
    setFailed(false);
    running.current = true;
    setPlaying(true);
    previous.current = performance.now();
    tick(previous.current);
  }

  useLayoutEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const { muted } = video;
    setOriginalMute(muted);
    setQuiet(muted);
    const opacity = video.style.opacity;
    video.pause();
    picture.current = { media: video };
    return () => {
      running.current = false;
      cancelAnimationFrame(frame.current);
      video.pause();
      video.muted = muted;
      video.style.opacity = opacity;
      picture.current = null;
    };
  }, [videoRef]);

  useLayoutEffect(() => {
    const video = videoRef.current;
    if (!splitSound || !video) return;
    const audio = new Audio(video.currentSrc || video.src);
    audio.volume = video.volume;
    sound.current = { media: audio };
    return () => {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      sound.current = null;
    };
  }, [splitSound, videoRef]);

  useLayoutEffect(() => {
    if (picture.current) picture.current.media.muted = quiet || splitSound || plan.muted || !plan.audio.length;
    if (sound.current) sound.current.media.muted = quiet;
  }, [quiet, plan.muted, plan.audio.length, splitSound, videoRef]);

  useLayoutEffect(() => {
    seek(cursor.current);
    const video = videoRef.current;
    if (!video) return;
    const stage = video.parentElement;
    function click(event: MouseEvent) {
      if (event.target !== video && event.target !== stage) return;
      stage?.focus({ preventScroll: true });
      toggle();
    }
    function onVisibility() {
      if (document.hidden) pause();
    }
    stage?.addEventListener("click", click);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stage?.removeEventListener("click", click);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [plan, videoRef]);

  const toggleQuiet = () => setQuiet(current => !current);
  return { playing, position, start, end, failed, seek, toggle, pause, originalMute, quiet, toggleQuiet };
}

export function VideoSequencePreview({ plan, videoRef }: MonitorProps) {
  const { start, end, position, playing, failed, seek, toggle, quiet, toggleQuiet } = useSequenceMonitor({ plan, videoRef });
  const togglePlay = useEffectEvent(() => toggle());
  const soundLabel = quiet ? t("Unmute preview", "取消预览静音") : t("Mute preview", "预览静音");
  const label = playing ? t("Pause", "暂停") : t("Play", "播放");
  const duration = end - start;
  const elapsed = Math.min(duration, Math.max(0, position - start));
  useEffect(() => {
    const stage = videoRef.current?.parentElement;
    function onKey(event: KeyboardEvent) {
      if (event.target !== stage || event.key !== " ") return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) togglePlay();
    }
    stage?.addEventListener("keydown", onKey);
    return () => stage?.removeEventListener("keydown", onKey);
  }, [videoRef]);

  return <>
    <div className="viewer-trim-badge" role="status">
      {failed ? t("Couldn’t play preview", "无法播放预览") : t("Edited preview", "剪辑预览")}
    </div>
    <div className="trim-preview-controls" role="group" aria-label={t("Playback", "播放控制")}>
      <button type="button" aria-label={label} title={label} onClick={toggle}>
        {playing ? <Pause size={17} /> : <Play size={17} />}
      </button>
      <time>{formatTrimTime(elapsed)}</time>
      <input type="range" aria-label={t("Playback position", "播放位置")} min={0} max={duration} step={.001}
        value={elapsed} aria-valuetext={formatTrimTime(elapsed)} onChange={event => seek(start + event.currentTarget.valueAsNumber)} />
      <time>{formatTrimTime(duration)}</time>
      {!plan.muted && !!plan.audio.length && <button type="button" aria-label={soundLabel} title={soundLabel}
        aria-pressed={quiet} onClick={toggleQuiet}><SpeakerIcon muted={quiet} /></button>}
    </div>
  </>;
}
