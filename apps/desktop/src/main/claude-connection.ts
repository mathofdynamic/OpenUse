import { OpenUseError } from "@openuse/shared";

/**
 * "plan" uses only the login made with `claude auth login`. "inherit" keeps the
 * caller's environment and Claude settings; only the developer smoke script uses it.
 */
export type ClaudeConnectionMode = "plan" | "inherit";

export const PROVIDER_TASK_TIMEOUT_MS = 15 * 60 * 1000;
const CLAUDE_MAX_RETRIES = 4;

// Credentials the plan login itself needs, or that only locate its files.
const KEPT_CLAUDE_VARIABLES = new Set(["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_GIT_BASH_PATH"]);

/**
 * API keys, gateways and cloud providers outrank a plan login in Claude Code, and
 * a parent Claude session leaks its own variables. Neither may reach a plan task.
 */
export function claudeEnvironment(source: NodeJS.ProcessEnv, mode: ClaudeConnectionMode = "plan"): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [name, value] of Object.entries(source)) {
    const upper = name.toUpperCase();
    if (mode === "plan" && (upper.startsWith("ANTHROPIC_") || upper.startsWith("CLAUDE")) && !KEPT_CLAUDE_VARIABLES.has(upper)) continue;
    env[name] = value;
  }
  // Claude Code gives an HTTP tool call 60 seconds by default, which is shorter
  // than a person may take to answer an OpenUse approval prompt.
  env.MCP_TOOL_TIMEOUT = String(PROVIDER_TASK_TIMEOUT_MS);
  env.CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT = String(PROVIDER_TASK_TIMEOUT_MS);
  env.CLAUDE_CODE_MAX_RETRIES = String(CLAUDE_MAX_RETRIES);
  return env;
}

/** Settings files can also set an API key or gateway, so a plan task loads none. */
export function claudeSettingsArgs(mode: ClaudeConnectionMode = "plan"): string[] {
  return mode === "plan" ? ["--setting-sources", ""] : [];
}

export type ClaudeLogin = "plan" | "api" | "none";

export function parseClaudeLogin(stdout: string): ClaudeLogin | undefined {
  let status: Record<string, unknown>;
  try {
    const parsed = JSON.parse(stdout) as unknown;
    if (!parsed || typeof parsed !== "object") return undefined;
    status = parsed as Record<string, unknown>;
  } catch {
    return undefined;
  }
  if (status.loggedIn === false || status.authenticated === false) return "none";
  const method = typeof status.authMethod === "string" ? status.authMethod : "";
  if (method === "none") return "none";
  if (/api.?key|third.?party|console|profile|gateway/i.test(method)) return "api";
  if (typeof status.apiProvider === "string" && status.apiProvider !== "firstParty") return "api";
  return status.loggedIn === true || status.authenticated === true || method ? "plan" : undefined;
}

/** Watches Claude's stream-json output so a failure can say what went wrong. */
export class ClaudeStreamMonitor {
  private category: string | undefined;
  private resultText: string | undefined;
  private failed = false;
  private fatal: OpenUseError | undefined;

  constructor(private readonly mode: ClaudeConnectionMode = "plan") {}

  /** Returns an error when the task must stop now instead of running on. */
  read(line: string): OpenUseError | undefined {
    let event: Record<string, unknown>;
    try {
      const parsed = JSON.parse(line) as unknown;
      if (!parsed || typeof parsed !== "object") return undefined;
      event = parsed as Record<string, unknown>;
    } catch {
      return undefined;
    }
    if (event.type === "system" && event.subtype === "init" && this.mode === "plan") {
      const source = event.apiKeySource;
      if (typeof source === "string" && source !== "none" && source !== "oauth") {
        this.fatal = new OpenUseError("MODEL_FAILED", "Claude Code is set up with an API key, so OpenUse stopped before using it. Run claude auth login and sign in with your Claude plan.");
        return this.fatal;
      }
    }
    if (event.type === "system" && event.subtype === "api_retry") this.category = retryCategory(event);
    if (event.type === "assistant" && typeof event.error === "string") {
      // A failed attempt already gave the more exact reason.
      if (!this.category || event.error !== "server_error") this.category = event.error;
    } else if (event.type === "assistant") {
      this.category = undefined;
    }
    if (event.type === "result") {
      this.failed = event.is_error === true;
      this.resultText = typeof event.result === "string" ? event.result : undefined;
    }
    return undefined;
  }

  /** The user-facing failure, or undefined when Claude reported none. */
  failure(): OpenUseError | undefined {
    if (this.fatal) return this.fatal;
    if (!this.failed && !this.category) return undefined;
    return new OpenUseError("MODEL_FAILED", failureMessage(this.category, this.resultText ?? ""));
  }
}

function retryCategory(event: Record<string, unknown>): string {
  if (event.error_status === null || event.error_status === undefined) return "network";
  return typeof event.error === "string" ? event.error : "unknown";
}

function failureMessage(category: string | undefined, text: string): string {
  if (category === "authentication_failed" || /not logged in|please run \/login/i.test(text)) return "Claude is not signed in. Run claude auth login, then choose Check connection in Settings.";
  if (category === "oauth_org_not_allowed") return "Your organization does not allow this Claude login. Sign in with another account.";
  if (category === "account_on_hold") return "This Claude account is on hold. Check it at claude.ai.";
  if (category === "rate_limit" || /(?:session|usage|weekly) limit/i.test(text)) return "Your Claude plan has reached its usage limit. Try again after it resets.";
  if (category === "billing_error") return "Claude reported a billing problem with this account. Check your plan at claude.ai.";
  if (category === "network" || /ECONN|ENOTFOUND|ETIMEDOUT|firewall|proxy/i.test(text)) return "OpenUse could not reach Claude. Check your internet connection, VPN or proxy, then try again.";
  if (category === "overloaded" || category === "server_error") return "Claude is busy or temporarily unavailable. Try again in a few minutes.";
  if (category === "model_not_found") return "This Claude model is not available on your plan. Choose another model.";
  return "Claude stopped because of an error it did not explain. Try again, or check the connection in Settings.";
}
