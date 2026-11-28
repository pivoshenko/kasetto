import { describe, expect, it } from "vitest";
import {
  flatFills,
  ISO,
  MARK_DISPLAY,
  MARK_FAVICONS,
  markBody,
  markShapes,
  markSvg,
  markTileSvg,
  shapeTransform,
  svgDataUri,
  TILE,
} from "@/lib/mark";
import { palette } from "@/lib/palette";

describe("markShapes", () => {
  it("stacks one side layer per half unit of depth under the top face", () => {
    const shapes = markShapes({ detail: 0, depth: 3 });
    const sides = shapes.filter((s) => s.drop !== undefined);
    expect(sides.map((s) => s.drop)).toEqual([3, 2.5, 2, 1.5, 1, 0.5]);
    expect(shapes[sides.length]?.role).toBe("top");
  });

  it("drops detail as the variant shrinks", () => {
    const count = (detail: 0 | 1 | 2) =>
      markShapes({ detail, depth: 1 }).filter((s) => s.drop === undefined).length;
    expect(count(2)).toBeGreaterThan(count(1));
    expect(count(1)).toBe(count(0) + 1);
  });

  it("draws the label only at display detail", () => {
    const hasLabel = (detail: 0 | 1 | 2) =>
      markShapes({ detail, depth: 1 }).some((s) => s.role === "label");
    expect([hasLabel(2), hasLabel(1), hasLabel(0)]).toEqual([true, false, false]);
  });
});

describe("shapeTransform", () => {
  it("translates extrusion layers before the isometric mapping", () => {
    expect(shapeTransform({ el: "rect", role: "side", attrs: {}, drop: 2 })).toBe(
      `translate(0 2) ${ISO}`
    );
    expect(shapeTransform({ el: "rect", role: "top", attrs: {} })).toBe(ISO);
  });
});

describe("markBody", () => {
  it("paints every shape with the fill of its role", () => {
    const fills = { top: "#111", label: "#222", side: "#333", hole: "#444" };
    const body = markBody({ detail: 0, depth: 0.5 }, fills);
    expect(body).toContain(
      `<rect width="64" height="40" rx="3" fill="#333" transform="translate(0 0.5) ${ISO}"/>`
    );
    expect(body).toContain(`fill="#444"`);
    expect(body).not.toContain(`fill="#222"`);
  });
});

describe("markSvg", () => {
  it("uses gradients at display size and flat hex below it", () => {
    const display = markSvg(MARK_DISPLAY);
    expect(display).toContain("<linearGradient");
    expect(display).toContain('fill="url(#k-top)"');

    const favicon = markSvg(MARK_FAVICONS[32]);
    expect(favicon).not.toContain("<defs>");
    expect(favicon).toContain(`fill="${flatFills().top}"`);
  });

  it("fills holes with the surface the mark sits on", () => {
    expect(markSvg(MARK_FAVICONS[16], "#ffffff")).toContain('fill="#ffffff"');
  });
});

describe("markTileSvg", () => {
  it.each([
    [512, true],
    [128, true],
    [64, false],
    [16, false],
  ])("at %ipx uses gradients: %s", (px, gradient) => {
    expect(markTileSvg(px).includes("<linearGradient")).toBe(gradient);
  });

  it("crops the viewbox below 32px so the cassette fills a browser tab", () => {
    expect(markTileSvg(16)).toContain(`viewBox="${TILE.cropViewBox}"`);
    expect(markTileSvg(32)).not.toContain(TILE.cropViewBox);
  });

  it("insets the mark by a rounded fraction of the tile", () => {
    const inset = Math.round(180 * TILE.inset);
    expect(markTileSvg(180)).toContain(
      `x="${inset}" y="${inset}" width="${180 - inset * 2}" height="${180 - inset * 2}"`
    );
  });

  it("sits the holes on the raised tile color, not the page background", () => {
    expect(markTileSvg(32)).not.toContain(`fill="${palette.bg}"`);
    expect(markSvg(MARK_FAVICONS[32])).toContain(`fill="${palette.bg}"`);
  });
});

describe("svgDataUri", () => {
  it("percent-encodes the markup so it is safe in a css url", () => {
    const uri = svgDataUri('<svg a="#1"/>');
    expect(uri).toBe("data:image/svg+xml,%3Csvg%20a%3D%22%231%22%2F%3E");
    expect(decodeURIComponent(uri.slice("data:image/svg+xml,".length))).toBe('<svg a="#1"/>');
  });
});
