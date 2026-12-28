export type Step = { id: string; verb: string; target: string; app: string; state: string; error: string };
export type Task = {
  id: string; request: string; status: string; reply: string; error: string; errorDetail: string; notes: string[]; steps: Step[];
  model: string; startedAt: number; durationMs: number; actions: number; outputTokens: number;
};
export type Thread = { id: string; title: string; folderId: string; createdAt: number; updatedAt: number; tasks: Task[] };
export type ThreadLine = { id: string; title: string; folderId: string; updatedAt: number; status: string };
export type Folder = { id: string; name: string };
export type Library = { current: string; folders: Folder[]; threads: ThreadLine[] };
export type Level = "ALLOW" | "ASK" | "DENY";
export type Permission = { app: string; identity: string; level: Level };
export type Settings = {
  language: "en" | "fa"; theme: string; material: string; motion: string; model: string; claudePath: string; pictures: string;
  stepAside: boolean; permissions: Permission[]; tabs: string[];
};
export type ClaudeStatus = { state: string; version: string; program: string };
export type Approval = { id: string; app: string; identity: string; verb: string; target: string; risk: "control" | "sensitive" | "destructive" };
export type Running = { thread: string; task: Task; phase: string; approval: Approval | null };
export type Look = { dark: boolean; glass: boolean; material: string; accent: string; onAccent: string; motion: string; language: "en" | "fa" };
export type Snapshot = {
  version: string; build: number; settings: Settings; claude: ClaudeStatus; library: Library; running: Running | null; look: Look;
};
export type Answer = "allow-once" | "always-allow" | "deny";
export type Finished = { thread: string; task: Task };
