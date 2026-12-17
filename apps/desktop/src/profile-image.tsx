import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { covers, femalePortraits, malePortraits, portraits } from "./avatar-face";
import { SegmentedControl } from "./common";
import { ImageUp } from "./icons";
import { actions, t } from "./locale";

type Point = { x: number; y: number };
const center: Point = { x: 0, y: 0 };
const portraitGroups = { all: portraits, male: malePortraits, female: femalePortraits };

export function ProfileImageEditor({ source, kind, current, select, pick, disabled, saveLabel, cancel, save }: {
  source?: ArrayBuffer | string; kind: "avatar" | "cover"; disabled: boolean; saveLabel: string; cancel: () => void;
  current: ReactNode; select: (url: string) => void; pick: () => void;
  save: (crop: () => Promise<ArrayBuffer>) => void;
}) {
  const group = useId();
  const image = useRef<HTMLImageElement>(null);
  const drag = useRef<{ id: number; start: Point; origin: Point }>(undefined);
  const [local, setLocal] = useState<{ source: ArrayBuffer; url: string }>();
  const [loaded, setLoaded] = useState<{ url: string; aspect: number }>();
  const [filter, setFilter] = useState<keyof typeof portraitGroups>("all");
  const [unavailable, setUnavailable] = useState<string[]>([]);
  const [zoom, setZoom] = useState(1);
  const [position, setPosition] = useState(center);
  const portrait = kind === "avatar";
  const aspect = portrait ? 1 : 3;
  const library = (portrait ? portraitGroups[filter] : covers).filter(item => !unavailable.includes(item));
  const galleryLabel = portrait ? t("3D portraits", "3D 人像") : t("Geometric covers", "几何封面");
  const imageLabel = (item: string) => {
    const number = (portrait ? portraits : covers).indexOf(item) + 1;
    return portrait ? t(`Portrait ${number}`, `人像 ${number}`) : t(`Cover ${number}`, `封面 ${number}`);
  };
  const cropping = source instanceof ArrayBuffer;
  const url = cropping ? local?.source === source ? local.url : undefined : source;
  const imageAspect = url && loaded?.url === url ? loaded.aspect : 0;
  const failed = url && loaded?.url === url && !loaded.aspect;
  const canSave = !disabled && imageAspect > 0;
  const width = Math.max(1, imageAspect / aspect) * (cropping ? zoom : 1);
  const height = Math.max(1, aspect / (imageAspect || aspect)) * (cropping ? zoom : 1);
  const clamp = (value: number, size: number) => Math.max((1 - size) / 2, Math.min((size - 1) / 2, value));
  const x = cropping ? clamp(position.x, width) : 0;
  const y = cropping ? clamp(position.y, height) : 0;

  useEffect(() => {
    setZoom(1);
    setPosition(center);
    drag.current = undefined;
    if (!(source instanceof ArrayBuffer)) { setLocal(undefined); return; }
    const objectUrl = URL.createObjectURL(new Blob([source], { type: "image/png" }));
    setLocal({ source, url: objectUrl });
    return () => URL.revokeObjectURL(objectUrl);
  }, [source]);

  async function crop() {
    const picture = image.current;
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d");
    if (!picture?.naturalWidth || !context) throw new Error(t("Could not crop the image.", "无法裁剪此图片。"));
    canvas.width = Math.min(1024, Math.max(1, Math.round(picture.naturalWidth / width)));
    canvas.height = Math.max(1, Math.round(canvas.width / aspect));
    context.drawImage(picture, (0.5 + x - width / 2) * canvas.width, (0.5 + y - height / 2) * canvas.height,
      width * canvas.width, height * canvas.height);
    const result = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, "image/png"));
    if (!result) throw new Error(t("Could not crop the image.", "无法裁剪此图片。"));
    return result.arrayBuffer();
  }

  return <div className={"profile-image-editor profile-image-" + kind}>
    <div className={"profile-crop" + (cropping ? " adjustable" : "")} style={{ aspectRatio: aspect }}
      tabIndex={cropping ? 0 : undefined}
      aria-label={cropping ? t("Crop position. Drag the image or use arrow keys.", "裁剪位置。拖动图片或使用方向键。") : undefined}
      onKeyDown={event => {
        const step = { ArrowLeft: [-0.05, 0], ArrowRight: [0.05, 0], ArrowUp: [0, -0.05], ArrowDown: [0, 0.05] }[event.key];
        if (!cropping || disabled || !step) return;
        event.preventDefault();
        setPosition({ x: clamp(x + step[0], width), y: clamp(y + step[1], height) });
      }}
      onPointerDown={event => {
        if (!cropping || disabled || event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { id: event.pointerId, start: { x: event.clientX, y: event.clientY }, origin: { x, y } };
      }}
      onPointerMove={event => {
        const active = drag.current;
        if (!active || active.id !== event.pointerId || disabled) return;
        const rect = event.currentTarget.getBoundingClientRect();
        setPosition({
          x: clamp(active.origin.x + (event.clientX - active.start.x) / rect.width, width),
          y: clamp(active.origin.y + (event.clientY - active.start.y) / rect.height, height),
        });
      }}
      onLostPointerCapture={() => { drag.current = undefined; }}>
      {!url || failed ? <div className="profile-current-image">{current}</div> : <img key={url} src={url} alt={t("Preview", "预览")} ref={image} draggable={false}
        onError={() => setLoaded({ url, aspect: 0 })}
        onLoad={event => setLoaded({ url, aspect: event.currentTarget.naturalWidth / event.currentTarget.naturalHeight })}
        style={{ width: width * 100 + "%", height: height * 100 + "%", left: (x + 0.5) * 100 + "%", top: (y + 0.5) * 100 + "%" }} />}
    </div>
    {failed && <p className="inline-error" role="alert">{t("Could not preview this image. Choose another.", "无法预览这张图片，请重新选择。")}</p>}
    {cropping && !failed && <label className="profile-zoom"><span>{t("Zoom", "缩放")}</span>
      <input type="range" min={1} max={3} step={0.05} value={zoom} disabled={disabled || !imageAspect}
        aria-valuetext={Math.round(zoom * 100) + "%"} onChange={event => {
          setPosition({ x, y });
          setZoom(event.currentTarget.valueAsNumber);
        }} />
      <output>{Math.round(zoom * 100)}%</output>
    </label>}
    <div className="profile-library-heading">
      {portrait ? <SegmentedControl<keyof typeof portraitGroups>
        label={galleryLabel} value={filter} onChange={setFilter} disabled={disabled}
        options={[
          { value: "all", label: t("All", "全部") },
          { value: "male", label: t("Men", "男生") },
          { value: "female", label: t("Women", "女生") },
        ]} /> : <h2>{galleryLabel}</h2>}
      <button type="button" className="text-button" disabled={disabled} onClick={pick}>
        <ImageUp size={17} aria-hidden />{t("From device", "从本机选择")}
      </button>
    </div>
    {library.length ? <div key={filter} className="profile-library" role="radiogroup" aria-label={galleryLabel}>
      {library.map(item => <label key={item} className="profile-swatch">
        <input className="sr-only" type="radio" name={group} checked={item === source} disabled={disabled}
          aria-label={imageLabel(item)}
          onChange={() => select(item)}
          onKeyDown={event => {
            if (event.key === "Enter") { event.preventDefault(); select(item); }
          }} />
        <img src={item} alt="" draggable={false} onError={() => setUnavailable(previous => [...previous, item])} />
      </label>)}
    </div> : <p className="muted" role="status">{t("No previews available.", "暂无可用预览。")}</p>}
    <div className="dialog-actions">
      <button type="button" className="button subtle" onClick={cancel} disabled={disabled}>{actions.cancel}</button>
      <button type="button" className="button primary" disabled={!canSave} onClick={() => save(crop)}>{saveLabel}</button>
    </div>
  </div>;
}
