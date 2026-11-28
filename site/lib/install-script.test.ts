import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { serveInstallScript } from "@/lib/install-script";

// `after` throws outside a Next request scope, and the counter has its own tests
vi.mock("next/server", () => ({ after: () => {} }));
vi.mock("@/lib/stats", () => ({ recordHit: async () => {} }));

const request = new Request("https://kasetto.dev/install");

beforeEach(() => {
  vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("serveInstallScript", () => {
  it("passes the script through as plain text", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("#!/bin/sh\necho hi\n"))
    );
    const res = await serveInstallScript(request, "install.sh", "install");
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toBe("text/plain; charset=utf-8");
    expect(await res.text()).toBe("#!/bin/sh\necho hi\n");
  });

  it("answers a github error with a 502 that fails the piped shell cleanly", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("<html>404</html>", { status: 404 }))
    );
    const res = await serveInstallScript(request, "install.sh", "install");
    expect(res.status).toBe(502);
    const body = await res.text();
    expect(body).not.toContain("<html>");
    expect(body).toBe(
      'echo "kasetto: install.sh is unavailable right now, try again later" >&2; exit 1\n'
    );
  });

  it("answers an unreachable github with the same 502", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new TypeError("fetch failed");
      })
    );
    const res = await serveInstallScript(request, "install.ps1", "install-ps1");
    expect(res.status).toBe(502);
    expect(await res.text()).toContain("kasetto: install.ps1 is unavailable");
  });
});
