import type { Answer, Library, Settings, Snapshot, Thread } from "./types";

export interface Backend {
  invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  listen(event: string, handler: (payload: never) => void): Promise<() => void>;
  window: { minimize(): void; toggleMaximize(): void; close(): void; isMaximized(): Promise<boolean>; onResized(handler: () => void): Promise<() => void> };
}

type Tauri = {
  core: { invoke: Backend["invoke"] };
  event: { listen(event: string, handler: (event: { payload: never }) => void): Promise<() => void> };
  window: { getCurrentWindow(): Backend["window"] };
};

let backend: Backend;

/** The Rust side, or a simulated one in a plain browser during development. */
export async function connect(): Promise<void> {
  const tauri = (window as unknown as { __TAURI__?: Tauri }).__TAURI__;
  if (tauri) {
    backend = {
      invoke: tauri.core.invoke,
      listen: (event, handler) => tauri.event.listen(event, ({ payload }) => handler(payload)),
      window: tauri.window.getCurrentWindow(),
    };
  } else if (import.meta.env.MODE !== "production") {
    backend = (await import("./mock")).createMock();
  } else throw new Error("OpenUse has to run in its own window.");
}

const call = <T>(command: string, args?: Record<string, unknown>) => backend.invoke(command, args) as Promise<T>;

export const api = {
  on: <T>(event: string, handler: (payload: T) => void) => {
    const off = backend.listen(event, handler as (payload: never) => void);
    return () => void off.then((stop) => stop());
  },
  get window() { return backend.window; },
  snapshot: () => call<Snapshot>("snapshot"),
  ready: () => call<void>("ready"),
  thread: (id: string) => call<Thread | null>("thread", { id }),
  send: (thread: string, text: string) => call<void>("send", { thread, text }),
  stop: () => call<void>("stop"),
  answer: (id: string, answer: Answer) => call<void>("answer", { id, answer }),
  newThread: (folder = "") => call<Library>("new_thread", { folder }),
  selectThread: (id: string) => call<Library>("select_thread", { id }),
  renameThread: (id: string, title: string) => call<Library>("rename_thread", { id, title }),
  deleteThread: (id: string) => call<Library>("delete_thread", { id }),
  moveThread: (id: string, folder: string) => call<Library>("move_thread", { id, folder }),
  newFolder: (name: string) => call<Library>("new_folder", { name }),
  renameFolder: (id: string, name: string) => call<Library>("rename_folder", { id, name }),
  deleteFolder: (id: string) => call<Library>("delete_folder", { id }),
  saveSettings: (settings: Settings) => call<Settings>("save_settings", { settings }),
  checkClaude: () => call<void>("check_claude"),
  signIn: () => call<void>("sign_in"),
  installHelp: () => call<void>("install_help"),
  feature: (name: "snap" | "dictate") => call<void>("windows_feature", { name }),
  showMain: () => call<void>("show_main"),
  hidePanel: () => call<void>("hide_panel"),
};
