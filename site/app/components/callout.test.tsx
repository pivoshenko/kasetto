import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Callout } from "./callout";

type Kind = Parameters<typeof Callout>[0]["type"];

function render(type: Kind, title?: string) {
  return renderToStaticMarkup(
    <Callout type={type} title={title}>
      Body
    </Callout>
  );
}

describe("Callout", () => {
  it.each([
    ["note", "kc-info", "Note"],
    ["success", "kc-tip", "Tip"],
    ["warn", "kc-warn", "Warning"],
    ["error", "kc-danger", "Danger"],
  ] as const)("styles the %s alias as %s with the %s label", (type, cls, label) => {
    const html = render(type);
    expect(html).toContain(`class="kasetto-callout ${cls}"`);
    expect(html).toContain(`<p class="kasetto-callout-title">${label}</p>`);
  });

  it("defaults to an info note", () => {
    expect(render(undefined)).toContain('class="kasetto-callout kc-info"');
  });

  it("falls back to info for a type mdx passes that is not in the map", () => {
    expect(render("caution" as Kind)).toContain('class="kasetto-callout kc-info"');
  });

  it("prefers an explicit title over the label", () => {
    expect(render("tip", "Heads up")).toContain('<p class="kasetto-callout-title">Heads up</p>');
  });
});
