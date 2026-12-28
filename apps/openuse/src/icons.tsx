const paths = {
  plus: "M8 3v10M3 8h10", x: "M4 4l8 8M12 4l-8 8", search: "M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM10.7 10.7 14 14", sidebar: "M2.5 3.5h11v9h-11zM6.5 3.5v9",
  gear: "M8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM8 1.8v1.7M8 12.5v1.7M1.8 8h1.7M12.5 8h1.7M3.6 3.6l1.2 1.2M11.2 11.2l1.2 1.2M12.4 3.6l-1.2 1.2M4.8 11.2l-1.2 1.2",
  send: "M8 13V3M3.8 7.2 8 3l4.2 4.2", mic: "M8 9.5a2 2 0 0 0 2-2v-3a2 2 0 1 0-4 0v3a2 2 0 0 0 2 2zM3.8 7.5a4.2 4.2 0 0 0 8.4 0M8 11.7V14",
  more: "M3.5 8h.01M8 8h.01M12.5 8h.01", chevron: "M4 6l4 4 4-4", folder: "M2 4.2h4.2l1.4 1.6H14v7H2z", check: "M3 8.5 6.3 12 13 4.5", back: "M9.8 3 4.8 8l5 5",
  alert: "M8 2.2 14.4 13H1.6zM8 6.4v3.1M8 11.3h.01", hand: "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12zM4 12 12 4", question: "M6 6.2A2 2 0 1 1 8.6 8c-.5.2-.6.5-.6 1M8 11.3h.01M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12z",
} as const;
export type IconName = keyof typeof paths;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return <svg className={`icon icon-${name}`} width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={name === "more" ? 2 : 1.25} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={paths[name]} /></svg>;
}

/** The thin 10px glyphs of Windows' own caption buttons. */
export function Caption({ name }: { name: "min" | "max" | "restore" | "close" }) {
  const d = { min: "M0 5h10", max: "M.5 .5h9v9h-9z", restore: "M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2", close: "M0 0l10 10M10 0 0 10" }[name];
  return <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1" shapeRendering={name === "close" ? undefined : "crispEdges"} aria-hidden="true"><path d={d} /></svg>;
}
