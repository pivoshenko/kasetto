import { afterEach, describe, expect, it, vi } from "vitest";
import { getLatestRelease, getStars } from "@/lib/github";

function respond(body: unknown, status = 200) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(JSON.stringify(body), { status }))
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("getStars", () => {
  it.each([
    [0, "0"],
    [212, "212"],
    [999, "999"],
    [1000, "1.0K"],
    [1250, "1.3K"],
    [12_340, "12.3K"],
  ])("formats %i stars as %s", async (count, shown) => {
    respond({ stargazers_count: count });
    expect(await getStars()).toBe(shown);
  });

  it("returns null when github answers with an error status", async () => {
    respond({ message: "rate limited" }, 403);
    expect(await getStars()).toBeNull();
  });

  it("returns null instead of throwing when the network fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new TypeError("fetch failed");
      })
    );
    expect(await getStars()).toBeNull();
  });
});

describe("getLatestRelease", () => {
  it("returns the tag of the latest release", async () => {
    respond({ tag_name: "v3.13.1" });
    expect(await getLatestRelease()).toBe("v3.13.1");
  });

  it("returns null when the release has no tag", async () => {
    respond({});
    expect(await getLatestRelease()).toBeNull();
  });

  it("returns null when there is no release yet", async () => {
    respond({ message: "Not Found" }, 404);
    expect(await getLatestRelease()).toBeNull();
  });
});
