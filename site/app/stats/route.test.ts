import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readStats } from "@/lib/stats";
import { GET } from "./route";

vi.mock("@/lib/stats", () => ({ readStats: vi.fn() }));

beforeEach(() => {
  vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("GET /stats", () => {
  it("lets the cdn cache a successful read for 15 minutes", async () => {
    vi.mocked(readStats).mockResolvedValueOnce({} as never);
    const res = await GET();
    expect(res.status).toBe(200);
    expect(res.headers.get("cache-control")).toBe(
      "public, s-maxage=900, stale-while-revalidate=300"
    );
  });

  it.each([
    ["an unreachable store", () => vi.mocked(readStats).mockRejectedValueOnce(new Error("down"))],
    ["no configured store", () => vi.mocked(readStats).mockResolvedValueOnce(null)],
  ])("answers 503 without a cache header for %s", async (_, arrange) => {
    arrange();
    const res = await GET();
    expect(res.status).toBe(503);
    expect(res.headers.get("cache-control")).toBeNull();
  });
});
