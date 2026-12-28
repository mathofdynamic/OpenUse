// A simulated Rust side, so the interface can be worked on in a browser.
import type { Backend } from "./api";
import type { Approval, Library, Look, Running, Settings, Snapshot, Step, Task, Thread } from "./types";

const query = new URLSearchParams(location.search);
const now = Date.now();
const step = (id: string, verb: string, target: string, app: string, state = "done", error = ""): Step => ({ id, verb, target, app, state, error });
const task = (id: string, request: string, rest: Partial<Task>): Task => ({ id, request, status: "done", reply: "", error: "", errorDetail: "", notes: [], steps: [], model: "haiku", startedAt: now - 600_000, durationMs: 4300, actions: 0, outputTokens: 120, ...rest });
const sum = ["1", "2", "8", "Multiply by", "4", "6", "Equals"].map((key, i) => step(`c${i}`, "click", key, "Calculator"));

const threads: Thread[] = [
  { id: "a", title: "Work out the invoice total", folderId: "", createdAt: now, updatedAt: now - 60_000, tasks: [
    task("t1", "Use Calculator to work out 128 times 46", { reply: "128 × 46 = 5,888", steps: sum, actions: 7 }),
    task("t2", "Write that in Notepad under “Invoice”", { reply: "Notepad now shows:\n\nInvoice\n128 × 46 = 5,888", steps: [step("n1", "open", "Notepad", "Calculator"), step("n2", "type", "Text editor", "Notepad")], actions: 2, durationMs: 5100 }),
  ] },
  { id: "b", title: "Tidy up the Downloads folder", folderId: "f1", createdAt: now, updatedAt: now - 7_200_000, tasks: [
    task("t3", "Delete the old installers in Downloads", { status: "failed", error: "claude-limit", steps: [step("d1", "open", "File Explorer", ""), step("d2", "press", "DELETE", "File Explorer", "denied")], actions: 1 }),
  ] },
  { id: "c", title: "Weekly report", folderId: "f1", createdAt: now, updatedAt: now - 90_000_000, tasks: [task("t4", "Which reports are open?", { reply: "Q4 report.docx and Budget.xlsx are open.", durationMs: 1900 })] },
  { id: "d", title: "", folderId: "", createdAt: now, updatedAt: now - 1000, tasks: [] },
];

export function createMock(): Backend {
  const handlers = new Map<string, Set<(payload: never) => void>>();
  const emit = (event: string, payload: unknown) => handlers.get(event)?.forEach((handler) => handler(structuredClone(payload) as never));
  let settings: Settings = {
    language: query.get("lang") === "fa" ? "fa" : "en", theme: query.get("theme") ?? "dark", material: "mica", motion: "system", model: "haiku", claudePath: "", pictures: "auto", stepAside: true,
    permissions: [{ app: "Notepad", identity: "notepad", level: "ALLOW" }, { app: "Calculator", identity: "calculatorapp", level: "ALLOW" }, { app: "Google Chrome", identity: "chrome", level: "DENY" }], tabs: ["a", "b", "d"],
  };
  const library = { current: query.get("thread") ?? "a", folders: [{ id: "f1", name: "Work" }], threads };
  const claude = { state: query.get("claude") ?? "ready", version: "2.1.358", program: "claude.exe" };
  let running: Running | null = null;
  const look = (): Look => {
    const dark = settings.theme !== "light";
    return { dark, glass: settings.material !== "solid", material: settings.material, accent: dark ? "#60cdff" : "#005fb8", onAccent: dark ? "#000000" : "#ffffff", motion: settings.motion, language: settings.language };
  };
  const summary = (): Library => ({ ...library, threads: library.threads.map(({ tasks, ...line }) => ({ ...line, status: tasks.at(-1)?.status ?? "" })) });
  const changed = () => { emit("library", summary()); return summary(); };
  const approval: Approval = { id: "x", app: "File Explorer", identity: "explorer", verb: "click", target: "Delete", risk: "destructive" };
  const find = (id: unknown) => library.threads.find((item) => item.id === id)!;
  const finish = (done: Partial<Task>) => {
    if (!running) return;
    const thread = find(running.thread);
    Object.assign(thread.tasks.at(-1)!, running.task, done);
    const finished = { thread: running.thread, task: thread.tasks.at(-1) };
    running = null;
    emit("running", null); emit("finished", finished); changed();
  };
  const demo = (thread: string, text: string) => {
    const fresh = task(`n${Date.now()}`, text, { status: "running", startedAt: Date.now() });
    find(thread).tasks.push(fresh);
    find(thread).title ||= text;
    running = { thread, task: fresh, phase: "looking", approval: null };
    emit("running", running); changed();
    const later = (ms: number, change: () => void) => setTimeout(() => { if (running?.task.id === fresh.id) { change(); emit("running", running); } }, ms);
    later(500, () => { running!.phase = "thinking"; });
    sum.forEach((item, i) => later(1200 + i * 220, () => { running!.phase = "acting"; running!.task.steps = [...running!.task.steps.map((s) => ({ ...s, state: "done" })), { ...item, id: `${fresh.id}${i}`, state: "running" }]; }));
    if (/delete/i.test(text)) later(2000, () => { running!.approval = approval; });
    else setTimeout(() => finish({ status: "done", reply: "128 × 46 = 5,888", durationMs: 3900, actions: 7 }), 3900);
  };
  if (query.get("running")) setTimeout(() => demo(library.current, query.get("running")!), 50);

  const commands: Record<string, (args: Record<string, unknown>) => unknown> = {
    snapshot: (): Snapshot => ({ version: "0.3.0", build: 26100, settings, claude, library: summary(), running, look: look() }),
    ready: () => undefined,
    thread: ({ id }) => find(id) ?? null,
    send: ({ thread, text }) => demo(String(thread), String(text)),
    stop: () => finish({ status: "stopped" }),
    answer: () => { if (running) running.approval = null; finish({ status: "done", reply: "Done.", actions: 3, durationMs: 5200 }); },
    new_thread: ({ folder }) => {
      const empty = library.threads.find((item) => !item.tasks.length && item.folderId === folder);
      if (empty) library.current = empty.id;
      else { library.current = `t${Date.now()}`; library.threads.unshift({ id: library.current, title: "", folderId: String(folder), createdAt: Date.now(), updatedAt: Date.now(), tasks: [] }); }
      return changed();
    },
    select_thread: ({ id }) => { library.current = String(id); return changed(); },
    rename_thread: ({ id, title }) => { find(id).title = String(title); return changed(); },
    delete_thread: ({ id }) => { library.threads = library.threads.filter((item) => item.id !== id); library.current = library.threads[0]!.id; return changed(); },
    move_thread: ({ id, folder }) => { find(id).folderId = String(folder); return changed(); },
    new_folder: ({ name }) => { library.folders.push({ id: `f${Date.now()}`, name: String(name) }); return changed(); },
    rename_folder: ({ id, name }) => { library.folders.find((item) => item.id === id)!.name = String(name); return changed(); },
    delete_folder: ({ id }) => { library.folders = library.folders.filter((item) => item.id !== id); library.threads.forEach((item) => { if (item.folderId === id) item.folderId = ""; }); return changed(); },
    save_settings: (args) => { settings = args.settings as Settings; emit("settings", settings); emit("look", look()); return settings; },
    check_claude: () => setTimeout(() => emit("claude", claude), 600),
  };
  let big = false;
  return {
    invoke: async (command, args = {}) => structuredClone(commands[command]?.(args) ?? null),
    listen: async (event, handler) => {
      const set = handlers.get(event) ?? new Set();
      handlers.set(event, set.add(handler));
      return () => set.delete(handler);
    },
    window: { minimize: () => undefined, toggleMaximize: () => { big = !big; window.dispatchEvent(new Event("resize")); }, close: () => undefined, isMaximized: async () => big, onResized: async (handler) => { window.addEventListener("resize", handler); return () => window.removeEventListener("resize", handler); } },
  };
}
