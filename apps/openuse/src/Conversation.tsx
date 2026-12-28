import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "./api";
import { failureText, number, phaseText, stepText, t } from "./i18n";
import { Icon } from "./icons";
import type { Anchor, MenuItem } from "./parts";
import type { ClaudeStatus, Running, Step, Task, Thread } from "./types";

export const MODELS = [["haiku", "Fastest"], ["sonnet", "Balanced"], ["opus", "Most capable"]] as const;
export const modelName = (model: string) => model.charAt(0).toUpperCase() + model.slice(1);
const STARTERS = ["Open Calculator and work out 128 × 46", "Open Notepad and write a shopping list", "What is open on my screen?"];

export function Conversation({ thread, running, busy, claude, model, onSend, onModel, onMenu }: {
  thread: Thread | null; running: Running | null; busy: boolean; claude: ClaudeStatus; model: string;
  onSend: (text: string) => Promise<void>; onModel: (model: string) => void; onMenu: (menu: { anchor: Anchor; items: MenuItem[] }) => void;
}) {
  const [text, setText] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const near = useRef(true);
  const tasks = (thread?.tasks ?? []).map((task) => running?.task.id === task.id ? running.task : task);
  if (running && !tasks.some((task) => task.id === running.task.id)) tasks.push(running.task);
  const steps = tasks.at(-1)?.steps.length;
  // Follow the work, unless the user scrolled up to read.
  useLayoutEffect(() => { if (near.current && list.current) list.current.scrollTop = list.current.scrollHeight; }, [tasks.length, steps, running?.phase, tasks.at(-1)?.status]);
  useLayoutEffect(() => {
    const box = field.current;
    if (!box) return;
    box.style.height = "0";
    box.style.height = `${Math.min(box.scrollHeight, 180)}px`;
  }, [text]);
  useEffect(() => { field.current?.focus({ preventScroll: true }); }, []);

  const send = async (request: string) => {
    if (!request.trim() || busy) return;
    near.current = true;
    setText("");
    await onSend(request);
  };
  const chooseModel = (event: React.MouseEvent) => {
    const box = event.currentTarget.getBoundingClientRect();
    onMenu({ anchor: { x: document.documentElement.dir === "rtl" ? box.right : box.left, y: box.top - 6, up: true }, items: MODELS.map(([id, note]) => ({ label: modelName(id), note: t(note), checked: id === model, run: () => onModel(id) })) });
  };

  return (
    <div className="conversation">
      <div className="messages selectable" ref={list} onScroll={(event) => { const box = event.currentTarget; near.current = box.scrollHeight - box.scrollTop - box.clientHeight < 80; }}>
        <div className="column">
          {tasks.length === 0 && (
            <div className="welcome">
              <h1>{t("What should I do?")}</h1>
              <p>{t("I work in your apps while you watch. Press Esc twice to stop me at any time.")}</p>
              {["missing", "signed-out", "api-key"].includes(claude.state) ? <Connect claude={claude} /> : (
                <div className="starters">{STARTERS.map((starter) => <button key={starter} disabled={busy} onClick={() => void send(t(starter))}>{t(starter)}</button>)}</div>
              )}
            </div>
          )}
          {tasks.map((task) => <TaskView key={task.id} task={task} running={running?.task.id === task.id ? running : null} claude={claude} />)}
        </div>
      </div>
      <form className="composer float" onSubmit={(event) => { event.preventDefault(); void send(text); }}>
        <div className="float-in">
          <textarea ref={field} rows={1} dir="auto" value={text} maxLength={10_000} placeholder={t(tasks.length ? "Ask a follow-up" : "Ask OpenUse to do something")} aria-label={t("Ask OpenUse to do something")}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void send(text); } }} />
          <div className="tools">
            <button type="button" className="ghost wide" onClick={chooseModel} title={t("Model")}>{modelName(model)}<Icon name="chevron" size={12} /></button>
            <span className="grow" />
            <button type="button" className="ghost" aria-label={t("Speak")} title={`${t("Speak")} (Win+H)`} onClick={() => { field.current?.focus(); void api.feature("dictate"); }}><Icon name="mic" /></button>
            {running
              ? <button type="button" className="round" aria-label={t("Stop")} title={t("Stop")} onClick={() => void api.stop()}><span className="square" /></button>
              : <button type="submit" className="round" aria-label={t("Send")} title={t("Send")} disabled={!text.trim() || busy}><Icon name="send" /></button>}
          </div>
        </div>
      </form>
    </div>
  );
}

function TaskView({ task, running, claude }: { task: Task; running: Running | null; claude: ClaudeStatus }) {
  const [open, setOpen] = useState(false);
  const live = running !== null;
  const steps = task.steps;
  const shown = live || open;
  const count = steps.length === 1 ? t("1 step") : t("{n} steps", { n: number(steps.length) });
  const seconds = t("{n} s", { n: number(task.durationMs / 1000, 1) });
  return (
    <article className="task">
      <p className="request" dir="auto">{task.request}</p>
      {steps.length > 0 && (
        <div className="work">
          {!live && <button className="summary" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="chevron" size={12} />{count}<span>{seconds}</span></button>}
          <div className={`fold${shown ? "" : " shut"}`} inert={!shown}><ol className="steps">{steps.map((step) => <StepView key={step.id} step={step} />)}</ol></div>
        </div>
      )}
      {live && <p className="phase" role="status"><span className="pulse" />{running.approval ? t("Waiting for you") : phaseText(running.phase, steps.at(-1)?.app ?? "")}</p>}
      {!live && task.status === "question" && <p className="label"><Icon name="question" />{t("OpenUse has a question")}</p>}
      {!live && task.reply && <div className="reply" dir="auto">{task.reply}</div>}
      {!live && task.status === "done" && !task.reply && <p className="label"><Icon name="check" />{t("Done")}</p>}
      {!live && task.status === "stopped" && <p className="label"><Icon name="hand" />{t("Stopped")}</p>}
      {!live && task.status === "failed" && (
        <div className="failure">
          <p><Icon name="alert" />{failureText(task.error)}</p>
          {task.errorDetail && !task.error.startsWith("claude-") && <p className="detail" dir="auto">{task.errorDetail}</p>}
          {["claude-missing", "claude-signed-out", "claude-api-key"].includes(task.error) && claude.state !== "ready" && <Connect claude={claude} bare />}
        </div>
      )}
    </article>
  );
}

function StepView({ step }: { step: Step }) {
  return (
    <li className={`step ${step.state}`}>
      <span className="mark">{step.state === "running" ? <span className="pulse" /> : <Icon name={step.state === "done" ? "check" : step.state === "failed" ? "alert" : "hand"} size={13} />}</span>
      <bdi>{stepText(step)}</bdi>
      {step.app && <small>{step.app}</small>}
      {step.state === "denied" ? <em>{t("You said no")}</em> : step.error && <em dir="auto">{step.error}</em>}
    </li>
  );
}

export function Connect({ claude, bare = false }: { claude: ClaudeStatus; bare?: boolean }) {
  const [checking, setChecking] = useState(false);
  const [signing, setSigning] = useState(false);
  useEffect(() => setChecking(false), [claude]);
  useEffect(() => {
    // Look again when the user comes back from the sign-in window.
    if (!signing) return;
    const again = () => void api.checkClaude();
    addEventListener("focus", again);
    return () => removeEventListener("focus", again);
  }, [signing]);
  const missing = claude.state === "missing";
  return (
    <div className={bare ? "connect bare" : "connect"}>
      {!bare && <><h2>{t(missing ? "Install Claude Code" : claude.state === "api-key" ? "Claude uses an API key" : "Claude is signed out")}</h2><p>{t("OpenUse uses the Claude Code on this PC with the login it already has.")}</p></>}
      {claude.program && <p><bdi dir="ltr" className="found">{claude.program}</bdi></p>}
      {signing && <p>{t("A window opens where Claude Code signs you in. Come back here when it is done.")}</p>}
      <div className="buttons">
        {missing
          ? <button className="primary" onClick={() => void api.installHelp()}>{t("How to install")}</button>
          : <button className="primary" onClick={() => { setSigning(true); void api.signIn(); }}>{t("Sign in")}</button>}
        <button disabled={checking} onClick={() => { setChecking(true); void api.checkClaude(); }}>{t("Check again")}</button>
      </div>
    </div>
  );
}
