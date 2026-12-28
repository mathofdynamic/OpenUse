import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api";
import { claudeText, phaseText, setLocale, t } from "./i18n";
import { Caption, Icon } from "./icons";
import { applyLook, GlassFilter } from "./look";
import { transition } from "./motion";
import { ApprovalButtons, ApprovalText, Dialog, Menu, type Anchor, type MenuItem } from "./parts";
import { Conversation } from "./Conversation";
import { SettingsPage } from "./SettingsPage";
import type { ClaudeStatus, Finished, Folder, Library, Look, Running, Settings, Snapshot, Thread, ThreadLine } from "./types";

type Prompt = { title: string; text?: string; value?: string; action: string; danger?: boolean; run: (value: string) => void };

export function App({ start }: { start: Snapshot }) {
  const [library, setLibrary] = useState<Library>(start.library);
  const [settings, setSettings] = useState<Settings>(start.settings);
  const [claude, setClaude] = useState<ClaudeStatus>(start.claude);
  const [running, setRunning] = useState<Running | null>(start.running);
  const [look, setLook] = useState<Look>(start.look);
  const [thread, setThread] = useState<Thread | null>(null);
  const [page, setPage] = useState<"session" | "settings">("session");
  const [sidebar, setSidebar] = useState(innerWidth > 780);
  const [menu, setMenu] = useState<{ anchor: Anchor; items: MenuItem[] } | null>(null);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [problem, setProblem] = useState("");
  setLocale(look.language);

  const current = library.current;
  const settingsNow = useRef(settings);
  settingsNow.current = settings;
  const save = useCallback(async (change: Partial<Settings>) => {
    const next = { ...settingsNow.current, ...change };
    settingsNow.current = next;
    setSettings(next);
    try { await api.saveSettings(next); } catch (error) { setProblem(String(error)); }
  }, []);

  const load = useCallback(async (id: string) => {
    const next = await api.thread(id);
    return next;
  }, []);

  useEffect(() => {
    void load(start.library.current).then(setThread);
    const off = [
      api.on<Library>("library", setLibrary),
      api.on<Settings>("settings", setSettings),
      api.on<ClaudeStatus>("claude", setClaude),
      api.on<Running | null>("running", setRunning),
      api.on<string>("problem", setProblem),
      api.on<Look>("look", (next) => setLook((before) => {
        if (before.dark !== next.dark || before.material !== next.material || before.language !== next.language) {
          queueMicrotask(() => transition("theme", () => { applyLook(next); setLook(next); }));
          return before;
        }
        applyLook(next);
        return next;
      })),
      api.on<Finished>("finished", ({ thread: id }) => void load(id).then((next) => setThread((shown) => shown?.id === id ? next : shown))),
    ];
    return () => off.forEach((stop) => stop());
  }, [load, start.library.current]);

  const attempt = async <T,>(work: Promise<T>): Promise<T | undefined> => {
    try { return await work; } catch (error) { setProblem(String(error) === "busy" ? t("Another task is still running.") : String(error)); return undefined; }
  };

  // The contents are ready before the movement starts.
  const show = useCallback(async (next: Library | undefined, kind: "page" | "tab" = "tab") => {
    if (!next) return;
    const contents = await load(next.current);
    transition(kind, () => { setLibrary(next); setThread(contents); setPage("session"); });
  }, [load]);

  const open = async (id: string) => {
    if (id === current && page === "session") return;
    if (!settingsNow.current.tabs.includes(id)) void save({ tabs: [...settingsNow.current.tabs, id].slice(-12) });
    await show(await attempt(api.selectThread(id)), page === "settings" ? "page" : "tab");
  };
  const create = async (folder = "") => {
    const next = await attempt(api.newThread(folder));
    if (!next) return;
    if (!settingsNow.current.tabs.includes(next.current)) void save({ tabs: [...settingsNow.current.tabs, next.current].slice(-12) });
    await show(next, page === "settings" ? "page" : "tab");
    document.querySelector<HTMLTextAreaElement>(".composer textarea")?.focus();
  };

  const known = useMemo(() => new Map(library.threads.map((item) => [item.id, item])), [library]);
  const tabs = settings.tabs.filter((id) => known.has(id));
  if (!tabs.includes(current)) tabs.push(current);
  const closeTab = async (id: string) => {
    const at = tabs.indexOf(id);
    const rest = tabs.filter((item) => item !== id);
    void save({ tabs: rest });
    if (id !== current) return;
    const neighbour = rest[Math.min(at, rest.length - 1)];
    if (neighbour) await show(await attempt(api.selectThread(neighbour)));
    else await create();
  };
  const goSettings = () => transition("page", () => setPage((now) => now === "settings" ? "session" : "settings"));

  const keys = useRef<(event: KeyboardEvent) => void>(() => undefined);
  keys.current = (event) => {
    if (!event.ctrlKey || event.altKey || document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    const at = tabs.indexOf(current);
    const run = key === "t" || key === "n" ? () => void create()
      : key === "w" ? () => void closeTab(current)
      : key === "tab" ? () => void open(tabs[(at + (event.shiftKey ? tabs.length - 1 : 1)) % tabs.length]!)
      : key === "," ? goSettings
      : key === "b" ? () => setSidebar((shown) => !shown) : undefined;
    if (run) { event.preventDefault(); run(); }
  };
  useEffect(() => {
    const listener = (event: KeyboardEvent) => keys.current(event);
    // The browser's own menu has nothing to offer outside text fields.
    const noMenu = (event: Event) => { if (!(event.target as Element).closest("input, textarea, .selectable")) event.preventDefault(); };
    addEventListener("keydown", listener);
    addEventListener("contextmenu", noMenu);
    return () => { removeEventListener("keydown", listener); removeEventListener("contextmenu", noMenu); };
  }, []);

  const threadMenu = (item: ThreadLine, anchor: Anchor) => setMenu({ anchor, items: [
    { label: t("Rename"), run: () => setPrompt({ title: t("Session name"), value: item.title, action: t("Save"), run: (title) => void attempt(api.renameThread(item.id, title)) }) },
    { title: t("Move to") },
    { label: t("No folder"), checked: !item.folderId, run: () => void attempt(api.moveThread(item.id, "")) },
    ...library.folders.map((folder) => ({ label: folder.name, checked: folder.id === item.folderId, run: () => void attempt(api.moveThread(item.id, folder.id)) })),
    { label: `${t("New folder")}…`, run: () => setPrompt({ title: t("Folder name"), value: "", action: t("Create"), run: (name) => void (async () => {
      const next = await attempt(api.newFolder(name));
      const folder = next?.folders.find((one) => one.name.toLowerCase() === name.trim().toLowerCase());
      if (folder) await attempt(api.moveThread(item.id, folder.id));
    })() }) },
    "line",
    { label: t("Delete"), danger: true, run: () => setPrompt({ title: t("Delete this session?"), text: t("“{name}” and its history will be removed from this PC.", { name: item.title || t("New session") }), action: t("Delete"), danger: true, run: () => void (async () => {
      const next = await attempt(api.deleteThread(item.id));
      if (next && item.id === current) await show(next);
    })() }) },
  ] });
  const folderMenu = (folder: Folder, anchor: Anchor) => setMenu({ anchor, items: [
    { label: t("New session here"), run: () => void create(folder.id) },
    { label: t("Rename"), run: () => setPrompt({ title: t("Folder name"), value: folder.name, action: t("Save"), run: (name) => void attempt(api.renameFolder(folder.id, name)) }) },
    "line",
    { label: t("Delete folder"), danger: true, run: () => void attempt(api.deleteFolder(folder.id)) },
  ] });
  const closeMenu = useCallback(() => setMenu(null), []);

  // While the main window is minimised, the panel in the corner asks instead.
  const approval = running?.approval ?? null;
  const title = (id: string) => known.get(id)?.title || t("New session");

  return (
    <>
      <GlassFilter dark={look.dark} />
      <div className="app" id="page">
        <header className="titlebar" data-tauri-drag-region>
          <button className="ghost" aria-label={t("Show or hide the sidebar")} title={t("Show or hide the sidebar")} onClick={() => setSidebar(!sidebar)}><Icon name="sidebar" /></button>
          <div className="tabs" role="tablist" data-tauri-drag-region>
            {tabs.map((id) => (
              <div key={id} className={`tab${id === current && page === "session" ? " active" : ""}`} onAuxClick={(event) => { if (event.button === 1) void closeTab(id); }}>
                <button role="tab" aria-selected={id === current && page === "session"} title={title(id)} onClick={() => void open(id)}>
                  {running?.thread === id && <span className="pulse" />}<bdi>{title(id)}</bdi>
                </button>
                <button className="tab-close" aria-label={t("Close tab")} onClick={() => void closeTab(id)}><Icon name="x" size={11} /></button>
              </div>
            ))}
            <button className="ghost" aria-label={t("New session")} title={`${t("New session")} (Ctrl+T)`} onClick={() => void create()}><Icon name="plus" size={14} /></button>
          </div>
          <CaptionButtons />
        </header>

        <div className="middle">
          <Sidebar open={sidebar} library={library} current={page === "session" ? current : ""} running={running?.thread} onOpen={(id) => void open(id)} onNew={() => void create()}
            onThreadMenu={threadMenu} onFolderMenu={folderMenu} onSettings={goSettings} settingsOpen={page === "settings"} />
          <main className="sheet">
            {page === "settings"
              ? <SettingsPage settings={settings} claude={claude} look={look} version={start.version} onChange={save} onBack={goSettings} />
              : <Conversation key={thread?.id} thread={thread} running={running?.thread === current ? running : null} busy={running !== null} claude={claude} model={settings.model}
                  onSend={async (text) => { await attempt(api.send(current, text)); setThread(await load(current)); }}
                  onModel={(model) => void save({ model })} onMenu={setMenu} />}
          </main>
        </div>

        <footer className="status">
          <button onClick={goSettings}><span className={`dot ${claude.state}`} />{claudeText(claude.state)}</button>
          <span className="grow" />
          {running && <span aria-live="polite">{approval ? t("Waiting for you") : phaseText(running.phase, running.task.steps.at(-1)?.app ?? "")}</span>}
          <span>{t("Esc twice to stop")}</span>
        </footer>
        {problem && <div className="problem float" role="alert"><div className="float-in"><Icon name="alert" /><span>{problem}</span><button className="ghost" aria-label={t("Dismiss")} onClick={() => setProblem("")}><Icon name="x" size={12} /></button></div></div>}
        <Menu anchor={menu?.anchor ?? null} items={menu?.items ?? []} onClose={closeMenu} />
      </div>

      <Dialog open={approval !== null} label={t("Waiting for you")} onCancel={() => approval && void api.answer(approval.id, "deny")}>
        {approval && <><ApprovalText approval={approval} /><ApprovalButtons approval={approval} onAnswer={(answer) => void api.answer(approval.id, answer)} /></>}
      </Dialog>
      <Dialog open={prompt !== null && !approval} label={prompt?.title ?? ""} onCancel={() => setPrompt(null)}>
        {prompt && (
          <form onSubmit={(event) => { event.preventDefault(); const value = String(new FormData(event.currentTarget).get("value") ?? ""); if (prompt.value !== undefined && !value.trim()) return; setPrompt(null); prompt.run(value); }}>
            <h2>{prompt.title}</h2>
            {prompt.text && <p>{prompt.text}</p>}
            {prompt.value !== undefined && <input name="value" defaultValue={prompt.value} maxLength={120} autoFocus dir="auto" aria-label={prompt.title} onFocus={(event) => event.target.select()} />}
            <div className="buttons">
              <button type="button" autoFocus={prompt.value === undefined} onClick={() => setPrompt(null)}>{t("Cancel")}</button>
              <button type="submit" className={prompt.danger ? "primary danger" : "primary"}>{prompt.action}</button>
            </div>
          </form>
        )}
      </Dialog>
    </>
  );
}

function CaptionButtons() {
  const [maximized, setMaximized] = useState(false);
  const snap = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => {
    const read = () => void api.window.isMaximized().then(setMaximized);
    read();
    const off = api.window.onResized(read);
    return () => void off.then((stop) => stop());
  }, []);
  const leave = () => clearTimeout(snap.current);
  return (
    <div className="caption">
      <button aria-label={t("Minimize")} onClick={() => api.window.minimize()}><Caption name="min" /></button>
      {/* Windows shows its own snap layouts only over native buttons, so ask for them. */}
      <button aria-label={t(maximized ? "Restore" : "Maximize")} onPointerEnter={() => { snap.current = setTimeout(() => void api.feature("snap"), 650); }} onPointerLeave={leave}
        onClick={() => { leave(); api.window.toggleMaximize(); }}><Caption name={maximized ? "restore" : "max"} /></button>
      <button className="close" aria-label={t("Close")} onClick={() => api.window.close()}><Caption name="close" /></button>
    </div>
  );
}

function Sidebar({ open, library, current, running, onOpen, onNew, onThreadMenu, onFolderMenu, onSettings, settingsOpen }: {
  open: boolean; library: Library; current: string; running?: string; settingsOpen: boolean; onOpen: (id: string) => void; onNew: () => void;
  onThreadMenu: (item: ThreadLine, anchor: Anchor) => void; onFolderMenu: (folder: Folder, anchor: Anchor) => void; onSettings: () => void;
}) {
  const [search, setSearch] = useState("");
  const [closed, setClosed] = useState<string[]>([]);
  const wanted = search.trim().toLowerCase();
  const matches = library.threads.filter((item) => !wanted || (item.title || t("New session")).toLowerCase().includes(wanted)).sort((a, b) => b.updatedAt - a.updatedAt);
  const under = (event: React.MouseEvent): Anchor => {
    if (event.type === "contextmenu") return { x: event.clientX, y: event.clientY };
    const box = event.currentTarget.getBoundingClientRect();
    return { x: document.documentElement.dir === "rtl" ? box.right : box.left, y: box.bottom + 4 };
  };
  const row = (item: ThreadLine) => (
    <li key={item.id} className={`row${item.id === current ? " active" : ""}`} onContextMenu={(event) => onThreadMenu(item, under(event))}>
      <button className="row-main" onClick={() => onOpen(item.id)} title={item.title}>{running === item.id && <span className="pulse" />}<bdi>{item.title || t("New session")}</bdi></button>
      <button className="row-more" aria-label={t("More")} onClick={(event) => onThreadMenu(item, under(event))}><Icon name="more" size={14} /></button>
    </li>
  );
  return (
    <aside className={`sidebar${open ? "" : " hidden"}`} inert={!open}>
      <div className="sidebar-in">
        <button className="new" onClick={onNew}><Icon name="plus" />{t("New session")}</button>
        <label className="search"><Icon name="search" size={14} /><input type="search" dir="auto" value={search} placeholder={t("Search sessions")} aria-label={t("Search sessions")} onChange={(event) => setSearch(event.target.value)} /></label>
        <nav aria-label={t("Sessions")}>
          {library.folders.map((folder) => {
            const inside = matches.filter((item) => item.folderId === folder.id);
            if (wanted && inside.length === 0) return null;
            const shut = closed.includes(folder.id) && !wanted;
            return (
              <section key={folder.id}>
                <div className="row folder" onContextMenu={(event) => onFolderMenu(folder, under(event))}>
                  <button className="row-main" aria-expanded={!shut} onClick={() => setClosed(shut ? closed.filter((id) => id !== folder.id) : [...closed, folder.id])}><Icon name="chevron" size={12} /><Icon name="folder" size={14} /><bdi>{folder.name}</bdi></button>
                  <button className="row-more" aria-label={t("More")} onClick={(event) => onFolderMenu(folder, under(event))}><Icon name="more" size={14} /></button>
                </div>
                <div className={`fold${shut ? " shut" : ""}`} inert={shut}><ul className="inside">{inside.map(row)}</ul></div>
              </section>
            );
          })}
          <ul>{matches.filter((item) => !item.folderId).map(row)}</ul>
          {matches.length === 0 && <p className="quiet">{t("No sessions match.")}</p>}
        </nav>
        <button className={`new${settingsOpen ? " active" : ""}`} onClick={onSettings}><Icon name="gear" />{t("Settings")}</button>
      </div>
    </aside>
  );
}
