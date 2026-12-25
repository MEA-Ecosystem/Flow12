// Ikon garis (stroke) bergaya seragam. Warna selalu mengikuti currentColor,
// jadi tidak ada hex di sini — warna ditentukan oleh CSS lewat token MEA.

const P = {
  incognito: (<><path d="M3 11h18" /><path d="M6 11 8 5l4 1.5L16 5l2 6" /><circle cx="7" cy="17" r="3" /><circle cx="17" cy="17" r="3" /><path d="M10 16.5c1.2-.8 2.8-.8 4 0" /></>),
  bolt: <path d="M13 2 4 14h7l-1 8 9-12h-7z" />,
  clock: (<><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></>),
  folderEye: (<><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /><circle cx="12" cy="13" r="2.2" /></>),
  terminal: (<><path d="m5 8 4 4-4 4" /><path d="M12 17h7" /></>),
  fileRead: (<><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" /><path d="M9 13h6M9 17h4" /></>),
  fileWrite: (<><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" /><path d="m9 16 4.5-4.5 1.5 1.5L10.5 17.5 8.5 18z" /></>),
  list: (<><path d="M9 6h11M9 12h11M9 18h11" /><circle cx="4.5" cy="6" r="1" /><circle cx="4.5" cy="12" r="1" /><circle cx="4.5" cy="18" r="1" /></>),
  globe: (<><circle cx="12" cy="12" r="9" /><path d="M3 12h18" /><path d="M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18" /></>),
  branch: (<><circle cx="6" cy="5" r="2" /><circle cx="6" cy="19" r="2" /><circle cx="18" cy="8" r="2" /><path d="M6 7v10" /><path d="M18 10c0 4-6 3-12 7" /></>),
  braces: (<><path d="M8 4C6 4 5 5 5 7v3c0 1.5-1 2-2 2 1 0 2 .5 2 2v3c0 2 1 3 3 3" /><path d="M16 4c2 0 3 1 3 3v3c0 1.5 1 2 2 2-1 0-2 .5-2 2v3c0 2-1 3-3 3" /></>),

  search: (<><circle cx="11" cy="11" r="7" /><path d="m21 21-4.3-4.3" /></>),
  play: <path d="M7 4.5v15l12-7.5z" />,
  x: <path d="M6 6l12 12M18 6 6 18" />,
  minus: <path d="M5 12h14" />,
  plus: <path d="M12 5v14M5 12h14" />,
  square: <rect x="5" y="5" width="14" height="14" rx="2" />,
  restore: (<><rect x="4" y="8" width="12" height="12" rx="2" /><path d="M8 8V6a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2" /></>),
  chevronDown: <path d="m6 9 6 6 6-6" />,
  chevronUp: <path d="m6 15 6-6 6 6" />,
  chevronRight: <path d="m9 6 6 6-6 6" />,
  check: <path d="m5 12.5 4.5 4.5L19 7.5" />,
  checkCircle: (<><circle cx="12" cy="12" r="9" /><path d="m8 12.5 3 3 5-6" /></>),
  alertCircle: (<><circle cx="12" cy="12" r="9" /><path d="M12 7.5v5.5M12 16.5v.01" /></>),
  info: (<><circle cx="12" cy="12" r="9" /><path d="M12 11v5M12 7.5v.01" /></>),

  workflows: (<><rect x="3" y="4" width="6" height="6" rx="1.5" /><rect x="15" y="14" width="6" height="6" rx="1.5" /><path d="M9 7h3a3 3 0 0 1 3 3v4" /></>),
  folder: (<><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /><path d="m10.5 10.2 3.5 2.3-3.5 2.3z" /></>),
  home: (<><path d="m3 11 9-7.5 9 7.5" /><path d="M5 9.5V20h5v-5h4v5h5V9.5" /></>),
  library: (<><rect x="3.5" y="3.5" width="7" height="7" rx="1.8" /><rect x="13.5" y="3.5" width="7" height="7" rx="1.8" /><rect x="3.5" y="13.5" width="7" height="7" rx="1.8" /><path d="M17 13.5v7M13.5 17h7" /></>),
  sliders: (<><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></>),
  terminalSquare: (<><rect x="3" y="4" width="18" height="16" rx="3" /><path d="m7.5 10 3 2.5-3 2.5M13 15.5h3.5" /></>),
  keyboard: (<><rect x="2.5" y="6" width="19" height="12" rx="2.5" /><path d="M6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M7 14h10" /></>),
  more: (<><circle cx="5" cy="12" r="1.2" /><circle cx="12" cy="12" r="1.2" /><circle cx="19" cy="12" r="1.2" /></>),
  undo: (<><path d="M9 14 4 9l5-5" /><path d="M4 9h10a6 6 0 0 1 0 12h-3" /></>),
  redo: (<><path d="m15 14 5-5-5-5" /><path d="M20 9H10a6 6 0 0 0 0 12h3" /></>),
  fit: (<><path d="M4 9V5a1 1 0 0 1 1-1h4M15 4h4a1 1 0 0 1 1 1v4M20 15v4a1 1 0 0 1-1 1h-4M9 20H5a1 1 0 0 1-1-1v-4" /></>),
  map: (<><path d="m9 4-6 2.5v13.5l6-2.5 6 2.5 6-2.5V4l-6 2.5z" /><path d="M9 4v13.5M15 6.5V20" /></>),
  download: (<><path d="M12 4v11" /><path d="m7.5 11 4.5 4.5 4.5-4.5" /><path d="M5 19.5h14" /></>),
  upload: (<><path d="M12 15V4" /><path d="m7.5 8 4.5-4.5L16.5 8" /><path d="M5 19.5h14" /></>),
  trash: (<><path d="M4 7h16M10 11v6M14 11v6" /><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" /></>),
  copy: (<><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" /></>),
  pencil: (<><path d="m4 20 1-4L16.5 4.5a2 2 0 0 1 3 3L8 19z" /><path d="m14 7 3 3" /></>),
  sun: (<><circle cx="12" cy="12" r="4" /><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4" /></>),
  moon: <path d="M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z" />,
  power: (<><path d="M12 3v8" /><path d="M7 6.5a8 8 0 1 0 10 0" /></>),
  dockLeft: (<><rect x="3.5" y="4.5" width="17" height="15" rx="2.5" /><path d="M9.5 4.5v15" /></>),
  dockRight: (<><rect x="3.5" y="4.5" width="17" height="15" rx="2.5" /><path d="M14.5 4.5v15" /></>),
  grip: (<><path d="M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01" /></>),
  sparkle: <path d="M12 3v4M12 17v4M3 12h4M17 12h4M6 6l2.5 2.5M15.5 15.5 18 18M18 6l-2.5 2.5M8.5 15.5 6 18" />,
  loader: <path d="M12 3a9 9 0 1 0 9 9" />,
  bug: (<><rect x="8" y="8" width="8" height="12" rx="4" /><path d="M9 8a3 3 0 0 1 6 0M4 13h4M16 13h4M5 7l3 3M19 7l-3 3M5 20l3-3M19 20l-3-3" /></>),
  settings: (<><path d="M19.0 10.1 L21.5 10.7 L21.5 13.3 L19.0 13.9 L18.2 15.6 L19.7 17.8 L17.8 19.7 L15.6 18.2 L13.9 19.0 L13.3 21.5 L10.7 21.5 L10.1 19.0 L8.4 18.2 L6.2 19.7 L4.3 17.8 L5.8 15.6 L5.0 13.9 L2.5 13.3 L2.5 10.7 L5.0 10.1 L5.8 8.4 L4.3 6.2 L6.2 4.3 L8.4 5.8 L10.1 5.0 L10.7 2.5 L13.3 2.5 L13.9 5.0 L15.6 5.8 L17.8 4.3 L19.7 6.2 L18.2 8.4z" /><circle cx="12" cy="12" r="3" /></>),
  about: (<><circle cx="12" cy="12" r="9" /><path d="M12 11v5M12 7.5v.01" /></>),
  file: (<><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" /></>),
  filePlus: (<><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" /><path d="M12 12.5v5M9.5 15h5" /></>),
  move: (<><path d="M4 7h12M4 7l3-3M4 7l3 3" /><path d="M20 17H8M20 17l-3-3M20 17l-3 3" /></>),
  filterSearch: (<><path d="M4 5h16l-6 8v6l-4-2v-4z" /><circle cx="18" cy="17" r="3" /><path d="m20.5 19.5 2 2" /></>),
  key: (<><circle cx="8" cy="15" r="4.5" /><path d="M11.5 11.5 20 3M15.5 7.5 18 5M18.5 10.5 21 8" /></>),
  eye: (<><path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" /><circle cx="12" cy="12" r="3" /></>),
  eyeOff: (<><path d="M3 3l18 18" /><path d="M10.6 5.6A10.6 10.6 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a16.7 16.7 0 0 1-3.2 4.1M6.6 6.6C4.1 8.2 2.5 10.5 2.5 12S6 18.5 12 18.5a10 10 0 0 0 3.4-.6" /><path d="M9.9 14.1a3 3 0 0 0 4.2-4.2" /></>),
  user: (<><circle cx="12" cy="8" r="4" /><path d="M4 20c0-4 3.5-7 8-7s8 3 8 7" /></>),
  logout: (<><path d="M9 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h3" /><path d="M14 16l4-4-4-4" /><path d="M18 12H9" /></>),
};

export default function Icon({ name, size = 18, strokeWidth = 1.8, className = "", style }) {
  const body = P[name];
  if (!body) return null;
  const filled = name === "play";
  return (
    <svg
      className={`ico ${className}`}
      style={style}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={filled ? "currentColor" : "none"}
      stroke={filled ? "none" : "currentColor"}
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {body}
    </svg>
  );
}
