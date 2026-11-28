import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AGENT_ICONS } from "@/lib/agent-icons";
import { AgentIcon } from "./agent-icon";

describe("AgentIcon", () => {
  it("renders the preset's mark as a decorative svg", () => {
    const html = renderToStaticMarkup(<AgentIcon preset="cursor" name="Cursor" className="i" />);
    expect(html).toMatch(/^<svg /);
    expect(html).toContain(`viewBox="${AGENT_ICONS.cursor?.viewBox}"`);
    expect(html).toContain('aria-hidden="true"');
    expect(html).toContain(AGENT_ICONS.cursor?.body ?? "missing");
  });

  it("falls back to a monogram of the name for a preset without a mark", () => {
    const html = renderToStaticMarkup(<AgentIcon preset="augment" name="Augment" className="i" />);
    expect(html).toBe('<span class="lp-monogram i" aria-hidden="true">A</span>');
  });
});
