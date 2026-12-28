import { setLocale } from "./i18n";
import { setMotion } from "./motion";
import type { Look } from "./types";

export function applyLook(look: Look): void {
  const root = document.documentElement;
  root.classList.toggle("dark", look.dark);
  root.classList.toggle("glass", look.glass);
  root.style.setProperty("--accent", look.accent);
  root.style.setProperty("--on-accent", look.onAccent);
  root.lang = look.language;
  root.dir = look.language === "fa" ? "rtl" : "ltr";
  setLocale(look.language);
  setMotion(look.motion);
}

/** A solid sheet behind every blur: on a transparent window the blurred copy
 *  is drawn over the sharp page, which would stay readable without it. */
export function GlassFilter({ dark }: { dark: boolean }) {
  return (
    <svg width="0" height="0" style={{ position: "fixed" }} aria-hidden="true">
      <filter id="sheet" x="0" y="0" width="100%" height="100%" colorInterpolationFilters="sRGB">
        <feFlood floodColor={dark ? "#272727" : "#fbfbfb"} result="s" />
        <feMerge><feMergeNode in="s" /><feMergeNode in="SourceGraphic" /></feMerge>
      </filter>
    </svg>
  );
}
