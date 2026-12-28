import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";

const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
let choice = "system";

export function setMotion(motion: string): void {
  choice = motion;
  document.documentElement.classList.toggle("still", isStill());
}
export const isStill = () => choice === "off" || (choice === "system" && reduced.matches);
reduced.addEventListener("change", () => setMotion(choice));

let current: ViewTransition | undefined;

/** Page, tab and theme changes. `kind` picks the movement in the stylesheet. */
export function transition(kind: "page" | "tab" | "theme", update: () => void): void {
  if (isStill() || !document.startViewTransition || document.visibilityState !== "visible") return update();
  document.documentElement.dataset.change = kind;
  const running = document.startViewTransition(() => flushSync(update));
  current = running;
  // A newer change may cut this one short: that is fine.
  void running.ready.catch(() => undefined);
  void running.finished.catch(() => undefined).finally(() => { if (current === running) delete document.documentElement.dataset.change; });
}

/** Keeps something on screen until its exit movement is over. */
export function usePresence<T>(value: T | null | undefined, exitMs = 130): { shown: T | null; leaving: boolean } {
  const last = useRef<T | null>(value ?? null);
  const [, refresh] = useState(0);
  if (value !== null && value !== undefined) last.current = value;
  const leaving = (value === null || value === undefined) && last.current !== null;
  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => { last.current = null; refresh((n) => n + 1); }, isStill() ? 0 : exitMs);
    return () => clearTimeout(timer);
  }, [leaving, exitMs]);
  return { shown: last.current, leaving };
}
