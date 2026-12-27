// Runs one task through the real Claude Code CLI against a simulated Notepad.
// Nothing on the real desktop is read or touched. Uses a little of the plan.
import { ComputerUseAgent } from "@openuse/agent";
import { MockComputerController } from "@openuse/computer";
import { InMemoryPermissionStore, PermissionEngine } from "@openuse/permissions";
import type { RuntimeEvent } from "@openuse/shared";
import { NamedProviderManager } from "../../src/main/named-provider-runtime";
import type { PersistedSettings } from "../../src/main/settings-store";

class SimulatedNotepad extends MockComputerController {
  override async typeText(...args: Parameters<MockComputerController["typeText"]>) {
    const result = await super.typeText(...args);
    for (const inspection of Object.values(this.state.inspections)) {
      const editor = inspection.elements[0] as { value?: string } | undefined;
      if (editor) editor.value = `${editor.value ?? ""}${args[0].text}`;
    }
    return result;
  }
}

// Notepad is allowed by default, so this also starts with no allowed apps.
// Longer than the 60 seconds Claude Code allows a tool call by default.
const approvalDelayMs = process.argv.includes("--slow-approval") ? 70_000 : 0;
const expected = "Hello from OpenUse";
const settings = {
  namedProviders: { codex: { modelId: "", executablePath: "" }, claude: { modelId: "", executablePath: process.env.OPENUSE_SMOKE_CLAUDE ?? "" }, opencode: { modelId: "", executablePath: "" } },
} as unknown as PersistedSettings;
const computer = new SimulatedNotepad();
const agent = new ComputerUseAgent(undefined, computer, new PermissionEngine(new InMemoryPermissionStore(approvalDelayMs ? [] : undefined), { request: async () => { if (approvalDelayMs) console.log(`approval requested, answering in ${approvalDelayMs / 1000}s`); await new Promise((resolve) => setTimeout(resolve, approvalDelayMs)); return "allow-once" as const; } }));
const abort = new AbortController();
const timer = setTimeout(() => abort.abort(), 110_000);
const started = Date.now();
const manager = new NamedProviderManager(() => settings, process.argv.includes("--inherit") ? "inherit" : "plan");
await manager.refresh("claude");
const status = manager.snapshot().find((item) => item.id === "claude");
console.log(`status: ${status?.state} - ${status?.detail}`);
try {
  const result = await manager.run({
    provider: "claude", settings, taskId: "smoke", modelId: process.argv.slice(2).find((item) => !item.startsWith("--")) ?? "haiku", reasoningEffort: "low",
    command: `Notepad is already open. Type "${expected}" into it and verify the text is there.`,
    abortSignal: abort.signal, agent,
    onEvent: (event: RuntimeEvent) => {
      const at = ((Date.now() - started) / 1000).toFixed(1);
      if (event.type === "action.started") console.log(`${at}s ${event.action.tool}: ${event.action.summary}`);
      else if (event.type === "action.failed") console.log(`${at}s FAILED ${event.code}: ${event.message}`);
      else if (event.type !== "cursor" && event.type !== "action.completed") console.log(`${at}s ${JSON.stringify(event)}`);
    },
  });
  const typed = computer.state.typedText.join("");
  console.log(`result: ${result.summary}\nactions=${result.actionCount} usage=${JSON.stringify(result.usage)} total=${((Date.now() - started) / 1000).toFixed(1)}s`);
  console.log(typed === expected ? "PASS" : `FAIL typed ${JSON.stringify(typed)}`);
  process.exitCode = typed === expected ? 0 : 1;
} catch (error) {
  console.log(`FAIL after ${((Date.now() - started) / 1000).toFixed(1)}s: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
} finally { clearTimeout(timer); }
