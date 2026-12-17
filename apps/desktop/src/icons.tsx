import type { ReactNode, SVGProps } from "react";

type IconProps = SVGProps<SVGSVGElement> & { size?: number | string };

function icon(outline: string, detail?: ReactNode) {
  return function SymbolIcon({ size = 24, ...props }: IconProps) {
    return <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" focusable="false"
      aria-hidden={props["aria-label"] ? undefined : true} {...props}>
      <path d={outline} />{detail}
    </svg>;
  };
}

const ring = "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0Z";
const tile = "M8 3.5h8q4.5 0 4.5 4.5v8q0 4.5-4.5 4.5H8q-4.5 0-4.5-4.5V8q0-4.5 4.5-4.5Z";
const dot = (cx: number, cy: number, r = 1.2) =>
  <circle cx={cx} cy={cy} r={r} stroke="none" fill="currentColor" />;
const eyes = <>{dot(9, 12)}{dot(15, 12)}</>;
const chat = "M12 3C6.1 3 2.5 6.6 2.5 11.4c0 2.4 1 4.5 2.9 6l-1 3.5 4.4-1.9c1 .3 2 .4 3.2.4 5.9 0 9.5-3.4 9.5-8C21.5 6.5 17.9 3 12 3Z";
export const MessageSquare = icon(chat, <g className="symbol-inset">{dot(7.6, 11.4)}{dot(12, 11.4)}{dot(16.4, 11.4)}</g>);
export const MessageCircle = icon(chat + "M8 10h8m-8 3.5h4");
const person = "M15.9 7.6a3.9 3.9 0 1 1-7.8 0 3.9 3.9 0 1 1 7.8 0ZM12 14c-4.7 0-7.3 2.3-7.3 5.2q0 1.3 1.6 1.3h11.4q1.6 0 1.6-1.3C19.3 16.3 16.7 14 12 14Z";
const peer = "M13 7.5a3.6 3.6 0 1 1-7.2 0 3.6 3.6 0 1 1 7.2 0ZM9.4 14C5 14 2.5 16.1 2.5 19q0 1.3 1.5 1.3h10.8q1.5 0 1.5-1.3c0-2.9-2.5-5-6.9-5Z";
export const UserRound = icon(person);
export const AddressBook = icon("M8 2.5h9q3.5 0 3.5 3.5v12q0 3.5-3.5 3.5H8Q4.5 21.5 4.5 18V6Q4.5 2.5 8 2.5ZM2.5 7h3m-3 5h3m-3 5h3",
  <g className="symbol-inset" fill="currentColor" stroke="none">
    <circle cx="12.8" cy="9.4" r="2.7" />
    <path d="M8.3 16.4c0-2 1.9-3.3 4.5-3.3s4.5 1.3 4.5 3.3q0 .9-1 .9h-7q-1 0-1-.9Z" />
  </g>);
export const UsersRound = icon(peer, <path d="M16 5.2c3.5.2 4.1 5.1.9 6.1m1 3c2.2.7 3.6 2.2 3.6 4.8" fill="none" />);
export const UserRoundPlus = icon(peer + "M16 10h6m-3-3v6");
export const UserRoundMinus = icon(peer + "M16 10h6");
export const UserPlus = UserRoundPlus;
export const CircleUserRound = icon(ring + "M15 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM6 18.5c1.7-4.7 10.3-4.7 12 0");
export const FolderOpen = icon("M3 17V6.8Q3 4 5.8 4h3.6l2.5 2.4h6.3Q21 6.4 21 9v7.2c0 2.6-1.3 3.8-4 3.8H6.8Q3 20 3 17Z",
  <path className="symbol-inset" d="M3.2 13.5q0-3.2 3.8-3.2h13.7" fill="none" />);
export const Settings = icon("M10 2.6h4l.8 2.5 2.2 1.2 2.5-.6 2 3.5-1.8 1.9v2l1.8 1.9-2 3.5-2.5-.6-2.2 1.2-.8 2.4h-4l-.8-2.4L7 17.9l-2.5.6-2-3.5 1.8-1.9v-2L2.5 9.2l2-3.5 2.5.6 2.2-1.2Z",
  <circle className="symbol-inset" cx="12" cy="12" r="3.3" fill="none" />);
export const Bot = icon("M3 12.2Q3 6 10 6h4q7 0 7 6.2v1.3c0 4-2.6 6-7 6H9l-4.6 1.8.8-3.4Q3 16.4 3 13.5ZM12 6V3M9 11v2m6-2v2", dot(12, 3, 1.55));
export const Ghost = icon("M4 20.5V11a8 8 0 1 1 16 0v9.5l-4-2.3-4 2.3-4-2.3Z", eyes);
export const Search = icon("M17.8 10.4a7.4 7.4 0 1 1-14.8 0 7.4 7.4 0 1 1 14.8 0ZM16 16l5 5");
export const MoreHorizontal = icon("M5.5 12h.01", <>{dot(5.5, 12, 1.65)}{dot(12, 12, 1.65)}{dot(18.5, 12, 1.65)}</>);
export const Menu = icon("M4 6.5h16M4 12h16M4 17.5h11");
export const SlidersHorizontal = icon("M3 7h4m5 0h9M3 17h10m5 0h3M12 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Zm6 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z");
export const Plus = icon("M4 12h16M12 4v16");
export const Minus = icon("M4 12h16");
export const X = icon("M5.5 5.5l13 13m0-13-13 13");
export const ArrowUp = icon("M12 20V4M5.2 11 12 4l6.8 7");
export const ArrowDown = icon("M12 4v16M5.2 13l6.8 7 6.8-7");
export const ArrowLeft = icon("M20 12H4m7-6.8L4 12l7 6.8");
export const ArrowRight = icon("M4 12h16m-7-6.8 7 6.8-7 6.8");
export const ArrowUpRight = icon("M5.5 18.5l13-13M7 5.5h11.5V17");
export const ChevronRight = icon("M9 5.5l6.5 6.5L9 18.5");
export const ChevronLeft = icon("M15 5.5 8.5 12l6.5 6.5");
export const ChevronDown = icon("M5.5 9 12 15.5 18.5 9");
export const ExternalLink = icon("M10 4H7Q3 4 3 8v9q0 4 4 4h9q4 0 4-4v-3M13.5 3.5H21V11m0-7.5-10 10");
export const LogOut = icon("M12 3.5H7Q3.5 3.5 3.5 7v10q0 3.5 3.5 3.5h5M10 12h11m-4.5-4.5L21 12l-4.5 4.5");
export const Check = icon("M3.5 12.5 9 18 20.5 6.5");
export const CheckCheck = icon("M2 12.5 7 17.5 17 6.5M11 15.8l2 2L22 8");
export const Circle = icon(ring);
export const CircleCheck = icon(ring + "M8 12.2l2.7 2.7 5.7-6");
export const CircleAlert = icon(ring + "M12 7.6v5.2", dot(12, 16.3));
export const Square = icon(tile);
export const SquareCheck = icon(tile + "M7.5 12.2l3 3 6-6.3");
export const Info = icon(ring + "M10.5 11H12v5h1.5", dot(12, 7.6));
export const Clock = icon(ring + "M12 6.5V12l4 2.2");
export const Clock3 = Clock;
export const LoaderCircle = icon("M21 12a9 9 0 1 1-9-9", dot(17.6, 5, 1.1));
export const Pin = icon("M7 3h10m-9 0v5l-3 5v1h14v-1l-3-5V3m-4 11v7");
export const BellOff = icon("M8.5 4.8A6.3 6.3 0 0 1 18.3 10l.4 4M5.9 8l-.5 5.3-2 3.7H15M10 20q2 2 4 0M3 3l18 18");
export const PasswordKey = icon("M14.2 13a6 6 0 1 0-3.4-3.4L3 17.4V21h4v-2.6h2.7v-2.7h2Z", dot(17, 7));
export const LockKeyhole = icon("M7 10V8a5 5 0 0 1 10 0v2M7 10h10q3 0 3 3v5q0 3-3 3H7q-3 0-3-3v-5q0-3 3-3ZM12 14.5v2.6", dot(12, 14.4));

const page = "M13.5 2.5h-6q-3 0-3 3v13q0 3 3 3h9q3 0 3-3v-10ZM13 3v4q0 2 2 2h4";
export const File = icon(page);
export const FileText = icon(page + "M8.5 12.5h7m-7 4h4");
export const FileType2 = icon(page + "M9 13v-1h6v1m-3-1v6");
export const FileSpreadsheet = icon(page + "M8.5 12h7v6h-7ZM12 12v6m-3.5-3h7");
export const Presentation = icon("M2.5 4H21.5M4 4v11h16V4M12 15v5m-4 1 4-2 4 2M8 11V9m4 2V7m4 4v-1");
export const Archive = icon("M3 4h18v5H3ZM4.5 9v8.5q0 3 3 3h9q3 0 3-3V9m-10 4h5");
export const Image = icon(tile + "M4 17l4.7-4.8q1.1-1.1 2.4.1l3 3 2.2-2q1.1-1 2.2 0l2 2", dot(15.5, 8.4, 1.6));
export const ImageUp = icon("M12 3.5H7q-3.5 0-3.5 3.5v10q0 3.5 3.5 3.5h10q3.5 0 3.5-3.5v-3M4 17l5-5 5 5m4-6V3m-3 3 3-3 3 3", dot(8.4, 8.4));
export const Video = icon("M6 5.5h7q3 0 3 3v7q0 3-3 3H6q-3.5 0-3.5-3.5V9q0-3.5 3.5-3.5ZM16 10l5.5-3.3v10.6L16 14Z");
export const Camera = icon("M5.5 6.8h2L9 4h6l1.5 2.8h2q3 0 3 3V17q0 3-3 3h-13q-3 0-3-3V9.8q0-3 3-3ZM15.8 13a3.8 3.8 0 1 1-7.6 0 3.8 3.8 0 1 1 7.6 0Z");
export const HardDrive = icon("M2.5 15 5.4 5.7Q6 4 8 4h8q2 0 2.6 1.7l2.9 9.3M6 12.5h12q3.5 0 3.5 3.7T18 20H6q-3.5 0-3.5-3.8T6 12.5ZM7 16h3", dot(17, 16, 1));
export const Devices = icon("M8.5 17H5q-2 0-2-2V6q0-2 2-2h12q2 0 2 2v1M6 20h3M14 9h5q2 0 2 2v8q0 2-2 2h-5q-2 0-2-2v-8q0-2 2-2Zm2 9h1");
export const Mail = icon("M6 4.5h12q3.5 0 3.5 3.5v8q0 3.5-3.5 3.5H6q-3.5 0-3.5-3.5V8q0-3.5 3.5-3.5ZM3.3 6.4l6.8 5q1.9 1.4 3.8 0l6.8-5");
export const Monitor = icon("M6 3.5h12q3.5 0 3.5 3.5v6.5q0 3.5-3.5 3.5H6q-3.5 0-3.5-3.5V7q0-3.5 3.5-3.5ZM12 17v4m-4 0h8");
export const Paperclip = icon("M19.7 10.7 11.2 19a5.5 5.5 0 0 1-7.8-7.8l7.5-7.4a3.8 3.8 0 0 1 5.4 5.4l-7.2 7.1a2 2 0 0 1-2.8-2.8L13 6.9");
export const Download = icon("M12 3v12m-5-5 5 5 5-5M3.5 15.5v2q0 3 3 3h11q3 0 3-3v-2");
export const Upload = icon("M12 15V3m-5 5 5-5 5 5M3.5 15.5v2q0 3 3 3h11q3 0 3-3v-2");
export const Share = icon("M3 18.5c0-6 3.6-10.4 10-10.4V3.5l8 7.4-8 7.2v-4.6q-6.4 0-10 5Z");
export const Reply = icon("M21 18.5c0-6-3.6-10.4-10-10.4V3.5l-8 7.4 8 7.2v-4.6q6.4 0 10 5Z");
export const Play = icon("M6.5 5.2q0-2.2 2-1l11.1 6.7q1.8 1.1 0 2.2L8.5 19.8q-2 1.2-2-1Z");
export const Pause = icon("M7 5v14M17 5v14");
export const Maximize = icon("M4 10V4h6m4 0h6v6M4 14v6h6m4 0h6v-6");
export const Minimize = icon("M4 10h6V4m4 0v6h6M4 14h6v6m4 0v-6h6");
export const Shrink = icon("M3.5 3.5 10 10V4m0 6H4m16.5 10.5L14 14v6m0-6h6");
export const RefreshCw = icon("M20 9A8.4 8.4 0 0 0 5 7m15-3v5h-5M4 15a8.4 8.4 0 0 0 15 2M4 20v-5h5");
export const RotateCcw = icon("M4 4v6h6m-6 0a8.3 8.3 0 1 1 1.5 7.3");
export const RotateCw = icon("M20 4v6h-6m6 0a8.3 8.3 0 1 0-1.5 7.3");
export const Undo2 = icon("M8 4 3 9l5 5M3 9h12a5.5 5.5 0 0 1 0 11H9");
export const Redo2 = icon("M16 4l5 5-5 5m5-5H9a5.5 5.5 0 0 0 0 11h6");
export const Copy = icon("M8.5 11q0-2.5 2.5-2.5h7.5Q21 8.5 21 11v7.5q0 2.5-2.5 2.5H11q-2.5 0-2.5-2.5ZM4.5 15Q3 14.5 3 12.5v-7Q3 3 5.5 3h7Q14.5 3 15 4.5");
export const ClipboardPaste = icon("M8.5 5H7Q4 5 4 8v10q0 3 3 3h10q3 0 3-3V8q0-3-3-3h-1.5M9 3h6v4H9ZM8.5 12h7m-7 4h4");
export const Trash2 = icon("M3 6.5h18M9 6V3h6v3M5.5 7l1 11q.2 3 3 3h5q2.8 0 3-3l1-11M10 11v6m4-6v6");
export const Pen = icon("m4 20 2-7 10-10 5 5-10 10ZM13 6l5 5m-12 2 5 5");
export const Pencil = icon("M3.5 16.5 16.3 3.7q1.8-1.8 3.6 0l.4.4q1.8 1.8 0 3.6L7.5 20.5h-4ZM14 6l4 4m-5 10h8");
export const Eraser = icon("M8 19.5 3.5 15q-1.3-1.3 0-2.6l9-9q1.3-1.3 2.6 0l5.5 5.5q1.3 1.3 0 2.6l-8 8ZM7 9l8 8m-5 2.5h11");
export const Scissors = icon("M9 6.5a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 1 1 6.4 0Zm0 11a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 1 1 6.4 0ZM8.3 8.6 21 19M8.3 15.4 21 5");
export const ListChecks = icon("M3 6.5l2 2 3.5-4M12 7h9M3 15.5l2 2 3.5-4M12 16h9");
export const Bold = icon("M6 4h7a4 4 0 0 1 0 8H6Zm0 8h8a4 4 0 0 1 0 8H6Z");
export const Italic = icon("M10 4h9M5 20h9m.5-16-5 16");
export const Underline = icon("M6 3v8a6 6 0 0 0 12 0V3M4 21h16");
export const Type = icon("M4 8V4h16v4m-8-4v16m-4 0h8");
export const TextCursorInput = icon("M8 3h1q3 0 3 3v12q0 3-3 3H8M16 3h-1q-3 0-3 3m0 12q0 3 3 3h1M8 8H3v8h5m8-8h5v8h-5");
export const AlignLeft = icon("M4 5h16M4 10h10M4 15h16M4 20h7");
export const AlignRight = icon("M4 5h16M10 10h10M4 15h16M13 20h7");
export const AlignCenter = icon("M4 5h16M7 10h10M4 15h16M8 20h8");
export const MousePointer2 = icon("m4 3 16 9-7 1-3 7Z");

export const Globe2 = icon(ring + "M3 12h18M12 3c-5.2 4.6-5.2 13.4 0 18 5.2-4.6 5.2-13.4 0-18Z");
export const AtSign = icon("M15.7 12a3.7 3.7 0 1 1-7.4 0 3.7 3.7 0 1 1 7.4 0ZM15.7 8v5.6c0 3.1 5.3 2.6 5.3-1.6a9 9 0 1 0-5.3 8.2");
export const Eye = icon("M2 12q4-7 10-7t10 7q-4 7-10 7T2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z");
export const EyeOff = icon("M3 3l18 18M9 5.5Q16 3 22 12q-1 2-3.1 3.9M5.1 8Q3 10 2 12q6 9 13 6.5M9 10q-1 5 5 5");
export const Radar = icon(ring + "M17 12a5 5 0 1 1-5-5m0 5 6.5-6.5", dot(12, 12, 1.6));
export const ScanLine = icon("M3.5 8V6q0-2.5 2.5-2.5h2m8 0h2q2.5 0 2.5 2.5v2m0 8v2q0 2.5-2.5 2.5h-2m-8 0H6q-2.5 0-2.5-2.5v-2M3 12h18");
export const QrCode = icon("M3.5 3.5h6v6h-6Zm11 0h6v6h-6Zm-11 11h6v6h-6Zm11 0h2v2h-2ZM20.5 14v3m-6 3.5h2m4 0h-.1");
export const RestoreWindow = icon("M4 8h12v12H4ZM8 5V4h12v12h-1");
export const MaximizeWindow = icon("M4 4h16v16H4Z");

export const Send = icon("M3 10.3 21 3l-6.7 18-3.4-7.9ZM11 13l10-10");
