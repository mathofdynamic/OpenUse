import { useEffect, useState } from "react";
import { api } from "./api";
import { failureText, phaseText, stepText, t } from "./i18n";
import { Icon } from "./icons";
import { applyLook } from "./look";
import { ApprovalButtons, ApprovalText } from "./parts";
import type { Finished, Look, Running, Snapshot, Task } from "./types";

/** The small window in the corner while OpenUse works in other apps. */
export function Panel({ start }: { start: Snapshot }) {
  const [running, setRunning] = useState<Running | null>(start.running);
  const [result, setResult] = useState<Task | null>(null);
  const [, setLook] = useState(start.look);
  useEffect(() => {
    const off = [
      api.on<Running | null>("running", (next) => { setRunning(next); if (next) setResult(null); }),
      api.on<Finished>("finished", ({ task }) => setResult(task)),
      api.on<Look>("look", (look) => { applyLook(look); setLook(look); }),
    ];
    return () => off.forEach((stop) => stop());
  }, []);
  if (running?.approval) {
    return (
      <main className="corner ask" role="alertdialog">
        <ApprovalText approval={running.approval} />
        <ApprovalButtons approval={running.approval} onAnswer={(answer) => void api.answer(running.approval!.id, answer)} />
      </main>
    );
  }
  if (running) {
    const step = running.task.steps.at(-1);
    return (
      <main className="corner">
        <span className="pulse" />
        <div className="corner-text"><strong><bdi>{running.phase === "acting" && step ? stepText(step) : phaseText(running.phase, step?.app ?? "")}</bdi></strong><small>{t("Esc twice to stop")}</small></div>
        <button className="stop" onClick={() => void api.stop()}>{t("Stop")}</button>
      </main>
    );
  }
  if (!result) return <main className="corner" />;
  const good = result.status === "done";
  return (
    <main className="corner">
      <span className={good ? "good" : "bad"}><Icon name={good ? "check" : "alert"} /></span>
      <div className="corner-text" title={result.reply}><strong><bdi>{result.reply || (result.error ? failureText(result.error) : t(good ? "Done" : "Stopped"))}</bdi></strong></div>
      <button onClick={() => void api.showMain()}>{t("Show")}</button>
      <button className="plain" aria-label={t("Dismiss")} onClick={() => void api.hidePanel()}><Icon name="x" size={12} /></button>
    </main>
  );
}
