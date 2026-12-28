import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { stepText, t } from "./i18n";
import { usePresence } from "./motion";
import type { Answer, Approval } from "./types";

export type Anchor = { x: number; y: number; up?: boolean };
export type MenuItem = { label: string; note?: string; checked?: boolean; danger?: boolean; run: () => void } | "line" | { title: string };

export function Menu({ anchor, items, onClose }: { anchor: Anchor | null; items: MenuItem[]; onClose: () => void }) {
  const { shown, leaving } = usePresence(anchor);
  const box = useRef<HTMLDivElement>(null);
  const kept = useRef(items);
  if (anchor) kept.current = items;
  useLayoutEffect(() => {
    const menu = box.current;
    if (!menu || !anchor) return;
    const { offsetWidth: width, offsetHeight: height } = menu;
    const left = document.documentElement.dir === "rtl" ? anchor.x - width : anchor.x;
    menu.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(anchor.up ? anchor.y - height : anchor.y, innerHeight - height - 8))}px`;
    menu.querySelector<HTMLElement>("button")?.focus({ preventScroll: true });
  }, [anchor]);
  useEffect(() => {
    if (!anchor) return;
    const before = document.activeElement as HTMLElement | null;
    const away = (event: Event) => { if (!box.current?.contains(event.target as Node)) onClose(); };
    addEventListener("pointerdown", away, true);
    addEventListener("blur", onClose);
    return () => { removeEventListener("pointerdown", away, true); removeEventListener("blur", onClose); before?.focus?.({ preventScroll: true }); };
  }, [anchor, onClose]);
  if (!shown) return null;
  const move = (event: React.KeyboardEvent) => {
    if (event.key === "Escape" || event.key === "Tab") { event.preventDefault(); event.stopPropagation(); onClose(); }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const all = [...box.current!.querySelectorAll("button")];
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    all[(at + (event.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
  };
  return (
    <div ref={box} className={`menu float${leaving ? " leaving" : ""}${shown.up ? " up" : ""}`} role="menu" onKeyDown={move}>
      <div className="float-in">
        {kept.current.map((item, index) => item === "line" ? <hr key={index} /> : "title" in item ? <div key={index} className="menu-title">{item.title}</div> : (
          <button key={index} role="menuitem" className={item.danger ? "danger" : ""} onClick={() => { onClose(); item.run(); }}>
            <span className="menu-check">{item.checked ? "●" : ""}</span><bdi>{item.label}</bdi>{item.note && <small>{item.note}</small>}
          </button>
        ))}
      </div>
    </div>
  );
}

/** A dialog over the page; the page itself is blurred by the stylesheet. */
export function Dialog({ open, onCancel, children, label }: { open: boolean; onCancel: () => void; children: ReactNode; label: string }) {
  const { shown, leaving } = usePresence(open ? { children } : null, 220);
  const box = useRef<HTMLDialogElement>(null);
  const visible = shown !== null;
  useLayoutEffect(() => { if (visible && box.current && !box.current.open) box.current.showModal(); }, [visible]);
  useEffect(() => {
    document.documentElement.classList.toggle("has-dialog", open);
    return () => document.documentElement.classList.remove("has-dialog");
  }, [open]);
  if (!shown) return null;
  return (
    <dialog ref={box} className={`dialog${leaving ? " leaving" : ""}`} aria-label={label} onCancel={(event) => { event.preventDefault(); onCancel(); }}>
      {shown.children}
    </dialog>
  );
}

export function ApprovalText({ approval }: { approval: Approval }) {
  const step = stepText(approval);
  const { app, risk } = approval;
  return risk === "control"
    ? <><h2>{t("Let OpenUse control {app}?", { app })}</h2><p>{t("It wants to: {step}", { step })}</p></>
    : <><h2>{t("{step} in {app}?", { step, app })}</h2><p>{t(risk === "destructive" ? "This can delete or discard something." : "This can send, buy, install or change something.")}</p></>;
}

export function ApprovalButtons({ approval, onAnswer }: { approval: Approval; onAnswer: (answer: Answer) => void }) {
  const control = approval.risk === "control";
  return (
    <div className="buttons">
      <button autoFocus onClick={() => onAnswer("deny")}>{t("Don’t allow")}</button>
      {control && <button onClick={() => onAnswer("always-allow")}>{t("Always allow")}</button>}
      <button className="primary" onClick={() => onAnswer("allow-once")}>{t(control ? "Allow for this task" : "Allow once")}</button>
    </div>
  );
}
