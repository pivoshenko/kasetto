import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// In-memory stand-in for Upstash: just enough of INCR, PFADD, PFCOUNT, GET, MGET and SET
// to read back what `recordHit` wrote
const store = vi.hoisted(() => ({
  counters: new Map<string, number>(),
  sets: new Map<string, Set<string>>(),
  values: new Map<string, unknown>(),
  ttl: new Map<string, number>(),
  fail: false,
  pipelines: [] as string[][],
}));

vi.mock("@upstash/redis", () => {
  class Redis {
    pipeline() {
      const ops: (() => unknown)[] = [];
      const names: string[] = [];
      const chain = {
        incr: (key: string) => {
          names.push("incr");
          ops.push(() => store.counters.set(key, (store.counters.get(key) ?? 0) + 1));
          return chain;
        },
        expire: (key: string, secs: number) => {
          names.push("expire");
          ops.push(() => store.ttl.set(key, secs));
          return chain;
        },
        pfadd: (key: string, member: string) => {
          names.push("pfadd");
          ops.push(() => store.sets.set(key, (store.sets.get(key) ?? new Set()).add(member)));
          return chain;
        },
        pfcount: (key: string) => {
          names.push("pfcount");
          ops.push(() => store.sets.get(key)?.size ?? 0);
          return chain;
        },
        mget: (keys: string[]) => {
          names.push("mget");
          ops.push(() => keys.map((key) => store.counters.get(key) ?? null));
          return chain;
        },
        exec: async () => {
          if (store.fail) throw new Error("connection reset");
          store.pipelines.push(names);
          return ops.map((op) => op());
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
  store.pipelines = [];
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
    expect(read?.install).toMatchObject({
      total: 3,
      hitsToday: 3,
      uniqueToday: 2,
      uniqueThisWeek: 2,
    });
    expect(read?.ping).toMatchObject({ total: 1, hitsToday: 1, uniqueToday: 1, uniqueThisWeek: 1 });
    expect(read?.["install-ps1"]).toMatchObject({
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

describe("readStats series", () => {
  // Hits recorded at each instant, with a distinct machine per instant
  async function recordAt(stats: Awaited<ReturnType<typeof load>>, instants: string[]) {
    for (const [i, instant] of instants.entries()) {
      vi.setSystemTime(new Date(instant));
      await stats.recordHit("ping", hit({ "x-real-ip": `203.0.113.${i + 1}` }));
    }
  }

  it("covers 90 utc days, oldest first, ending today, with missing days as zeros", async () => {
    const stats = await load();
    await recordAt(stats, [
      "2026-08-31T00:00:00Z",
      "2026-11-26T08:00:00Z",
      "2026-11-26T09:00:00Z",
      "2026-11-28T23:59:59Z",
    ]);
    vi.setSystemTime(new Date("2026-11-28T23:59:59Z"));

    const { daily } = (await stats.readStats())?.ping ?? { daily: [] };
    expect(daily).toHaveLength(90);
    expect(daily[0]).toEqual({ date: "2026-08-31", hits: 1, unique: 1 });
    expect(daily.slice(-3)).toEqual([
      { date: "2026-11-26", hits: 2, unique: 2 },
      { date: "2026-11-27", hits: 0, unique: 0 },
      { date: "2026-11-28", hits: 1, unique: 1 },
    ]);
    const dates = daily.map((point) => point.date);
    expect(dates).toEqual([...dates].sort());
    expect(new Set(dates).size).toBe(90);
  });

  it("covers 13 iso weeks, oldest first, each starting on its monday", async () => {
    const stats = await load();
    await recordAt(stats, ["2026-11-23T00:00:00Z", "2026-11-28T12:00:00Z"]);

    const { weekly } = (await stats.readStats())?.ping ?? { weekly: [] };
    expect(weekly).toHaveLength(13);
    expect(weekly[0]).toEqual({ week: "2026-W36", start: "2026-08-31", unique: 0 });
    expect(weekly.slice(-2)).toEqual([
      { week: "2026-W47", start: "2026-11-16", unique: 0 },
      { week: "2026-W48", start: "2026-11-23", unique: 2 },
    ]);
    for (const { start } of weekly) {
      expect(new Date(`${start}T00:00:00Z`).getUTCDay()).toBe(1);
    }
  });

  it("derives the snapshot fields from the last points of the series", async () => {
    const stats = await load();
    await recordAt(stats, ["2026-11-24T12:00:00Z", "2026-11-28T12:00:00Z"]);
    await stats.recordHit("ping", hit({ "x-real-ip": "203.0.113.2" }));

    const ping = (await stats.readStats())?.ping;
    expect(ping).toMatchObject({ total: 3, hitsToday: 2, uniqueToday: 1, uniqueThisWeek: 2 });
    expect(ping?.daily.at(-1)).toEqual({ date: "2026-11-28", hits: 2, unique: 1 });
    expect(ping?.weekly.at(-1)?.unique).toBe(2);
  });

  it("keeps a week together across the year boundary", async () => {
    const stats = await load();
    await recordAt(stats, ["2026-12-31T12:00:00Z", "2027-01-01T12:00:00Z"]);

    const ping = (await stats.readStats())?.ping;
    expect(ping?.daily.slice(-2)).toEqual([
      { date: "2026-12-31", hits: 1, unique: 1 },
      { date: "2027-01-01", hits: 1, unique: 1 },
    ]);
    expect(ping?.weekly.slice(-2)).toEqual([
      { week: "2026-W52", start: "2026-12-21", unique: 0 },
      { week: "2026-W53", start: "2026-12-28", unique: 2 },
    ]);
  });

  it("starts week 1 on the first monday of the new iso year", async () => {
    vi.setSystemTime(new Date("2027-01-04T00:00:00Z"));
    const stats = await load();

    const { weekly } = (await stats.readStats())?.ping ?? { weekly: [] };
    expect(weekly.slice(-2).map(({ week, start }) => ({ week, start }))).toEqual([
      { week: "2026-W53", start: "2026-12-28" },
      { week: "2027-W01", start: "2027-01-04" },
    ]);
  });

  it("reads everything in one round trip with one mget and a pfcount per key", async () => {
    const stats = await load();
    await stats.readStats();

    expect(store.pipelines).toHaveLength(1);
    const [commands = []] = store.pipelines;
    expect(commands.filter((name) => name === "mget")).toHaveLength(1);
    expect(commands.filter((name) => name === "pfcount")).toHaveLength(3 * (90 + 13));
    expect(commands).toHaveLength(1 + 3 * (90 + 13));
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
