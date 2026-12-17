import { useId } from "react";
import type { CloseAction } from "./api";

// The two miniatures share a desktop. One window closes, the other travels
// into the tray. The illustrations never receive pointer or keyboard events.
export function WindowScene({ mode }: { mode: CloseAction }) {
  const id = useId();
  const tray = mode === "tray";
  return <svg aria-hidden="true" focusable="false" className="window-scene" data-mode={mode}
    viewBox="0 0 170 100" fill="none">
    <defs>
      <linearGradient id={id} x1="0" y1="0" x2="1" y2="1">
        <stop stopColor={tray ? "#d5eeff" : "#dfeafe"} />
        <stop offset="1" stopColor={tray ? "#a2ceff" : "#bfcafb"} />
      </linearGradient>
      <clipPath id={id + "-display"}><rect x="1" y="1" width="168" height="98" rx="12" /></clipPath>
    </defs>
    <g clipPath={"url(#" + id + "-display)"}>
      <path fill={"url(#" + id + ")"} d="M0 0h170v100H0z" />
      <circle cx={tray ? 137 : 26} cy="25" r="13" fill="#fff" opacity=".66" />
      <path d="M-14 65C42 6 58 104 116 59Q149 36 180 40V110H-14Z" fill={tray ? "#7bbaed" : "#99a6f0"} opacity=".58" />
      <path d="M-8 74C50 25 87 119 176 49V109H-8Z" fill={tray ? "#3987ec" : "#5277e6"} opacity=".58" />
      <path fill="white" opacity=".84" d="M0 84H170V100H0Z" />
      <g fill="#9ab3d0">
        <rect x="69" y="88" width="7" height="7" rx="2.2" /><rect x="81" y="88" width="7" height="7" rx="2.2" />
        <rect x="93" y="88" width="7" height="7" rx="2.2" /><rect x="148" y="90" width="13" height="3" rx="1.5" />
      </g>
      <g className="scene-app" transform={tray ? "translate(27 12)" : "translate(39 12)"}>
        <g className="scene-pane">
          <rect y="4" width="92" height="62" rx="6" fill="#11368d" opacity=".14" />
          <rect width="92" height="62" rx="6" fill="#fff" />
          <path d="M0 10H92M27 10V62" stroke="#e6edf7" />
          <rect x="6" y="4" width="13" height="2" rx="1" fill="#c1d2e7" />
          <g fill="#e1eaf6">
            <rect x="4" y="15" width="19" height="10" rx="3" fill="#c6ddff" />
            <rect x="4" y="30" width="19" height="10" rx="3" />
            <rect x="4" y="45" width="19" height="10" rx="3" />
            <rect x="34" y="18" width="27" height="8" rx="4" />
            <rect x="55" y="30" width="29" height="8" rx="4" fill="#2584f3" />
            <rect x="34" y="47" width="50" height="7" rx="3.5" fill="#f0f4fa" />
          </g>
          {tray ? <path d="M82 6h5" stroke="#859eba" strokeWidth="1.6" strokeLinecap="round" />
            : <g transform="translate(90 4)">
              <circle r="10" fill="#ff726f" /><path d="m-3-3 6 6m0-6-6 6" stroke="white" strokeWidth="2" strokeLinecap="round" />
            </g>}
        </g>
      </g>
      {tray && <>
        <path d="M125 53q12 6 12 23m-5-5 5 6 5-6" className="tray-arrow" stroke="#075cbf" strokeWidth="2.5"
          strokeLinecap="round" strokeLinejoin="round" />
        <g className="tray-mark">
          <rect x="131" y="85" width="12" height="12" rx="3.5" fill="#087cf0" />
          <path d="M134 94.5v-2a3.3 3 0 1 1 1.4 1.1Z" fill="#fff" />
        </g>
      </>}
    </g>
  </svg>;
}

export function PrivacyScene({ quiet }: { quiet?: boolean }) {
  return <svg className="privacy-scene" width="92" height="80" viewBox="0 0 92 80" fill="none" aria-hidden="true" focusable="false">
    {quiet ? <>
      <path className="night-halo" d="M13 53A33 33 0 0 1 76 30Q86 69 50 72T13 53" fill="#e0e4fd" />
      <g className="night-stars" fill="#8984ef">
        <path d="m24 8 1.9 5.1L31 15l-5.1 1.9L24 22l-1.9-5.1L17 15l5.1-1.9zM78 42l1.6 4.4L84 48l-4.4 1.6L78 54l-1.6-4.4L72 48l4.4-1.6z"/>
        <circle cx="14" cy="33" r="2" /><circle cx="38" cy="10" r="1.5" />
      </g>
      <path className="night-moon" d="M64 6a18 18 0 0 0 15 25A20 20 0 1 1 64 6" fill="#e7a448"/>
      <g className="quiet-ghost">
        <path d="M20 61V40a21 21 0 0 1 42 0v21q0 5-4 3l-7-4-10 5-10-5-7 4q-4 2-4-3Z" fill="#7774e9" />
        <g stroke="#fff" strokeWidth="3.5" strokeLinecap="round">
          <path className="ghost-awake" d="M33 40v4m16-4v4" />
          <path className="ghost-quiet" d="M29 42q4 4 8 0m8 0q4 4 8 0"/>
        </g>
      </g>
    </> : <>
      <circle cx="44" cy="40" r="33" fill="#dcecff" />
      <g className="receipt-back">
        <path d="M61 10q21 1 21 19 0 9-8 15l1 10-12-6H46Q27 46 27 29q1-19 22-19Z" fill="#9abfff" />
        <path d="M48 23h21" stroke="#ecf5ff" strokeWidth="4" strokeLinecap="round" />
      </g>
      <g className="receipt-front">
        <path d="M31 28q-21 0-21 19 0 10 9 16l-1 10 13-6h13q21 0 21-19T44 28Z" stroke="#f6f9ff" strokeWidth="3" fill="#2380f3" />
        {[26,37,48].map(x=><circle cx={x} cy="48" r="3.5" fill="white" key={x} />)}
      </g>
      <path className="receipt-echo" stroke="#498df0" strokeWidth="3" strokeLinecap="round" d="m69 58 5 4m-9 3 2 6m7-19 6 1" />
    </>}
  </svg>;
}
