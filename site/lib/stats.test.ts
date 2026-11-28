import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// In-memory stand-in for Upstash: just enough of INCR, PFADD, PFCOUNT, GET and SET
// to read back what `recordHit` wrote
const store = vi.hoisted(() => ({
  counters: new Map<string, number>(),
  sets: new Map<string, Set<string>>(),
  values: new Map<string, unknown>(),
  ttl: new Map<string, number>(),
  fail: false,
}));

vi.mock("@upstash/redis", () => {
  class Redis {
    pipeline() {
      const ops: (() => void)[] = [];
      const chain = {
        incr: (key: string) => {
          ops.push(() => store.counters.set(key, (store.counters.get(key) ?? 0) + 1));
          return chain;
        },
        expire: (key: string, secs: number) => {
          ops.push(() => store.ttl.set(key, secs));
          return chain;
        },
        pfadd: (key: string, member: string) => {
          ops.push(() => store.sets.set(key, (store.sets.get(key) ?? new Set()).add(member)));
          return chain;
        },
        exec: async () => {
          if (store.fail) throw new Error("connection reset");
          for (const op of ops) op();
        },
      };
      return chain;
    }
    async get(key: string) {
      if (store.fail) throw new Error("connection reset");
      return store.counters.get(key) ?? store.values.get(key) ?? null;
    }
    async set(key: string, value: unknown) {
      store.values.set(key, value);
    }
    async pfcount(key: string) {
      return store.sets.get(key)?.size ?? 0;
    }
  }
  return { Redis };
});

// The module caches its client, so each test imports a fresh copy
async function load() {
  vi.resetModules();
  return import("@/lib/stats");
}

function hit(headers: Record<string, string>) {
  return new Request("https://kasetto.dev/install", { headers });
}

beforeEach(() => {
  store.counters.clear();
  store.sets.clear();
  store.values.clear();
  store.ttl.clear();
  store.fail = false;
  vi.stubEnv("KV_REST_API_URL", "https://redis.test");
  vi.stubEnv("KV_REST_API_TOKEN", "token");
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-11-28T12:00:00Z"));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

describe("without credentials", () => {
  beforeEach(() => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    vi.stubEnv("KV_REST_API_URL", "");
    vi.stubEnv("KV_REST_API_TOKEN", "");
    vi.stubEnv("UPSTASH_REDIS_REST_URL", "");
    vi.stubEnv("UPSTASH_REDIS_REST_TOKEN", "");
  });

  it("reports no store and records nothing", async () => {
    const stats = await load();
    await stats.recordHit("install", hit({}));
    expect(await stats.readStats()).toBeNull();
    expect(await stats.lastKnownTag()).toBeNull();
    expect(store.counters.size).toBe(0);
  });
});

describe("recordHit and readStats", () => {
  it("counts hits and distinct machines per kind", async () => {
    const stats = await load();
    const a = { "x-real-ip": "203.0.113.1", "user-agent": "curl/8" };
    const b = { "x-real-ip": "203.0.113.2", "user-agent": "curl/8" };
    await stats.recordHit("install", hit(a));
    await stats.recordHit("install", hit(a));
    await stats.recordHit("install", hit(b));
    await stats.recordHit("ping", hit(a));

    const read = await stats.readStats();
    expect(read?.install).toEqual({ total: 3, hitsToday: 3, uniqueToday: 2, uniqueThisWeek: 2 });
    expect(read?.ping).toEqual({ total: 1, hitsToday: 1, uniqueToday: 1, uniqueThisWeek: 1 });
    expect(read?.["install-ps1"]).toEqual({
      total: 0,
      hitsToday: 0,
      uniqueToday: 0,
      uniqueThisWeek: 0,
    });
  });

  it("keys day buckets by utc date and week buckets by iso week", async () => {
    const stats = await load();
    await stats.recordHit("install", hit({}));
    expect([...store.counters.keys()]).toEqual([
      "kasetto:install:total",
      "kasetto:install:day:2026-11-28",
    ]);
    expect([...store.sets.keys()]).toEqual([
      "kasetto:install:uniq:2026-11-28",
      "kasetto:install:uniq:week:2026-W48",
    ]);
  });

  it.each([
    ["2026-01-01T00:00:00Z", "2026-W01"],
    ["2027-01-01T00:00:00Z", "2026-W53"],
    ["2024-12-30T00:00:00Z", "2025-W01"],
    ["2026-12-27T23:59:59Z", "2026-W52"],
  ])("puts %s in week %s", async (now, week) => {
    vi.setSystemTime(new Date(now));
    const stats = await load();
    await stats.recordHit("ping", hit({}));
    expect(store.sets.has(`kasetto:ping:uniq:week:${week}`)).toBe(true);
  });

  it("expires the per-day keys but never the total", async () => {
    const stats = await load();
    await stats.recordHit("install", hit({}));
    expect(store.ttl.has("kasetto:install:total")).toBe(false);
    expect(store.ttl.get("kasetto:install:day:2026-11-28")).toBe(90 * 24 * 60 * 60);
  });

  it("counts a machine again on a new day, so digests do not correlate across days", async () => {
    const stats = await load();
    const headers = { "x-real-ip": "203.0.113.1", "user-agent": "curl/8" };
    await stats.recordHit("install", hit(headers));
    vi.setSystemTime(new Date("2026-11-29T12:00:00Z"));
    await stats.recordHit("install", hit(headers));

    const [day1] = store.sets.get("kasetto:install:uniq:2026-11-28") ?? [];
    const [day2] = store.sets.get("kasetto:install:uniq:2026-11-29") ?? [];
    expect(day1).toMatch(/^[0-9a-f]{32}$/);
    expect(day2).not.toBe(day1);
  });

  it("identifies the client by x-real-ip, then the first x-forwarded-for hop", async () => {
    const stats = await load();
    const ua = { "user-agent": "curl/8" };
    await stats.recordHit("install", hit({ ...ua, "x-real-ip": "203.0.113.1" }));
    await stats.recordHit(
      "install",
      hit({ ...ua, "x-forwarded-for": "198.51.100.9, 10.0.0.1", "x-real-ip": "203.0.113.1" })
    );
    await stats.recordHit("install", hit({ ...ua, "x-forwarded-for": " 203.0.113.1 , 10.0.0.1" }));
    expect(store.sets.get("kasetto:install:uniq:2026-11-28")?.size).toBe(1);
  });

  it("ignores cf-connecting-ip, which the client controls on vercel", async () => {
    const stats = await load();
    await stats.recordHit("install", hit({ "cf-connecting-ip": "198.51.100.1" }));
    await stats.recordHit("install", hit({ "cf-connecting-ip": "198.51.100.2" }));
    expect(store.sets.get("kasetto:install:uniq:2026-11-28")?.size).toBe(1);
  });

  it("swallows a store failure instead of failing the request", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const stats = await load();
    store.fail = true;
    await expect(stats.recordHit("install", hit({}))).resolves.toBeUndefined();
  });

  it("lets a read failure propagate so the route can answer 503", async () => {
    const stats = await load();
    store.fail = true;
    await expect(stats.readStats()).rejects.toThrow("connection reset");
  });
});

describe("rememberTag and lastKnownTag", () => {
  it("round-trips the last release tag", async () => {
    const stats = await load();
    expect(await stats.lastKnownTag()).toBeNull();
    await stats.rememberTag("v3.13.1");
    expect(await stats.lastKnownTag()).toBe("v3.13.1");
  });

  it("returns null when the store cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const stats = await load();
    store.fail = true;
    expect(await stats.lastKnownTag()).toBeNull();
  });
});
