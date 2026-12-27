import { describe, expect, it } from "vitest";
import { ClaudeStreamMonitor, claudeEnvironment, claudeSettingsArgs, parseClaudeLogin } from "./claude-connection";

const event = (value: unknown) => JSON.stringify(value);
const initEvent = (apiKeySource: string) => event({ type: "system", subtype: "init", apiKeySource });
const failed = (result: string) => event({ type: "result", subtype: "success", is_error: true, result });

describe("Claude plan connection", () => {
  it("keeps API keys, gateways and parent-session variables away from a plan task", () => {
    const env = claudeEnvironment({
      PATH: "/bin", HTTPS_PROXY: "http://proxy", ANTHROPIC_API_KEY: "k", Anthropic_Auth_Token: "t", ANTHROPIC_BASE_URL: "http://gateway",
      CLAUDE_CODE_USE_BEDROCK: "1", CLAUDECODE: "1", CLAUDE_CODE_SESSION_ID: "s", CLAUDE_CONFIG_DIR: "/c", CLAUDE_CODE_OAUTH_TOKEN: "plan",
    });
    expect(env).toMatchObject({ PATH: "/bin", HTTPS_PROXY: "http://proxy", CLAUDE_CONFIG_DIR: "/c", CLAUDE_CODE_OAUTH_TOKEN: "plan" });
    for (const name of ["ANTHROPIC_API_KEY", "Anthropic_Auth_Token", "ANTHROPIC_BASE_URL", "CLAUDE_CODE_USE_BEDROCK", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID"]) expect(env).not.toHaveProperty(name);
    expect(claudeSettingsArgs()).toEqual(["--setting-sources", ""]);
  });

  it("gives approval prompts longer than Claude's 60-second tool limit", () => {
    expect(Number(claudeEnvironment({}).MCP_TOOL_TIMEOUT)).toBeGreaterThan(60_000);
  });

  it("tells a plan login from an API login", () => {
    expect(parseClaudeLogin(event({ loggedIn: true, authMethod: "claude.ai", apiProvider: "firstParty" }))).toBe("plan");
    expect(parseClaudeLogin(event({ loggedIn: true, authMethod: "api_key", apiProvider: "firstParty" }))).toBe("api");
    expect(parseClaudeLogin(event({ loggedIn: true, authMethod: "third_party", apiProvider: "bedrock" }))).toBe("api");
    expect(parseClaudeLogin(event({ loggedIn: false, authMethod: "none" }))).toBe("none");
    expect(parseClaudeLogin("Signed in")).toBeUndefined();
  });

  it("stops at once when Claude starts with an API key", () => {
    const monitor = new ClaudeStreamMonitor();
    expect(monitor.read(initEvent("ANTHROPIC_API_KEY"))?.message).toContain("API key");
    expect(monitor.failure()?.message).toContain("API key");
    expect(new ClaudeStreamMonitor().read(initEvent("none"))).toBeUndefined();
  });

  it("explains a missing login", () => {
    const monitor = new ClaudeStreamMonitor();
    monitor.read(event({ type: "assistant", error: "authentication_failed" }));
    monitor.read(failed("Not logged in · Please run /login"));
    expect(monitor.failure()?.message).toContain("claude auth login");
  });

  it("explains a network failure even though Claude reports a server error last", () => {
    const monitor = new ClaudeStreamMonitor();
    monitor.read(event({ type: "system", subtype: "api_retry", attempt: 1, error: "unknown", error_status: null }));
    monitor.read(event({ type: "assistant", error: "server_error" }));
    monitor.read(failed("API Error: Connection refused"));
    expect(monitor.failure()?.message).toContain("could not reach Claude");
  });

  it("explains a reached plan limit", () => {
    const monitor = new ClaudeStreamMonitor();
    monitor.read(event({ type: "system", subtype: "api_retry", attempt: 1, error: "rate_limit", error_status: 429 }));
    monitor.read(failed("limit"));
    expect(monitor.failure()?.message).toContain("usage limit");
  });

  it("forgets a retry that recovered", () => {
    const monitor = new ClaudeStreamMonitor();
    monitor.read(event({ type: "system", subtype: "api_retry", attempt: 1, error: "overloaded", error_status: 529 }));
    monitor.read(event({ type: "assistant", message: {} }));
    monitor.read(event({ type: "result", is_error: false, result: "ok" }));
    monitor.read("not json");
    expect(monitor.failure()).toBeUndefined();
  });
});
