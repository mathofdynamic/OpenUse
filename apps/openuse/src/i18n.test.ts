import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { failureTexts, setLocale, stepTemplates, stepText, t, translations } from "./i18n";

describe("Persian", () => {
  it("has every text of the interface", () => {
    const folder = new URL(".", import.meta.url);
    const source = readdirSync(folder).filter((name) => name.endsWith(".tsx") || name === "i18n.ts").map((name) => readFileSync(new URL(name, folder), "utf8")).join("\n");
    const used = [...source.matchAll(/\bt\(\s*"([^"]+)"/g)].map((match) => match[1]!);
    for (const match of source.matchAll(/\bt\([^")]*\? "([^"]+)" : "([^"]+)"/g)) used.push(match[1]!, match[2]!);
    expect(used.length).toBeGreaterThan(60);
    expect([...used, ...failureTexts, ...stepTemplates].filter((text) => !translations[text])).toEqual([]);
  });
  it("keeps the placeholders", () => {
    const holes = (text: string) => [...text.matchAll(/\{\w+\}/g)].map(String).sort().join();
    for (const [english, persian] of Object.entries(translations)) expect(holes(persian), english).toBe(holes(english));
  });
});

describe("steps", () => {
  it("reads naturally", () => {
    setLocale("en");
    expect(stepText({ verb: "click", target: "Save" })).toBe("Click Save");
    expect(stepText({ verb: "click", target: "10, 20" })).toBe("Click a point on the screen");
    expect(stepText({ verb: "type", target: "" })).toBe("Type text");
    expect(t("{n} steps", { n: "3" })).toBe("3 steps");
  });
});
