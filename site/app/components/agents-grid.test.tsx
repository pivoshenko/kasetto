import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AGENT_ICONS } from "@/lib/agent-icons";
import { AGENTS, AgentsGrid } from "./agents-grid";

describe("AGENTS", () => {
  it("lists each preset once", () => {
    const values = AGENTS.map((a) => a.value);
    expect(new Set(values).size).toBe(values.length);
  });

  it("has a roster entry for every icon, so no icon is orphaned by a rename", () => {
    const presets = new Set(AGENTS.map((a) => a.value));
    expect(Object.keys(AGENT_ICONS).filter((key) => !presets.has(key))).toEqual([]);
  });
});

describe("AgentsGrid", () => {
  it("renders one cell per agent plus the request cell", () => {
    const html = renderToStaticMarkup(<AgentsGrid />);
    expect(html.match(/<li /g)).toHaveLength(AGENTS.length + 1);
    expect(html).toContain('href="https://github.com/pivoshenko/kasetto/issues"');
  });
});
