import { Redis } from "@upstash/redis";

/**
 * Install and usage counters backed by Upstash Redis.
 *
 * Counts are durable and additive: totals never expire, per-day keys expire
 * after {@link RETENTION_SECS}. Uniques are HyperLogLogs of a per-day digest,
 * so a machine counts once per day and no digest correlates across days.
 */

export type HitKind = "install" | "install-ps1" | "ping";

const RETENTION_SECS = 90 * 24 * 60 * 60;

let client: Redis | null | undefined;

// The Vercel-native Upstash integration injects KV_*, the direct one UPSTASH_*
function redis(): Redis | null {
  if (client !== undefined) {
    return client;
  }
  const url = process.env.KV_REST_API_URL ?? process.env.UPSTASH_REDIS_REST_URL;
  const token = process.env.KV_REST_API_TOKEN ?? process.env.UPSTASH_REDIS_REST_TOKEN;
  if (!url || !token) {
    console.warn("[stats] no Upstash credentials in env, counters are disabled");
    client = null;
    return client;
  }
  client = new Redis({ url, token });
  return client;
}

const DAY_MS = 86_400_000;
const SERIES_DAYS = 90;
const SERIES_WEEKS = 13;

function today(date = new Date()): string {
  return date.toISOString().slice(0, 10);
}

/** ISO-8601 week stamp, e.g. `2026-W42`. */
function isoWeek(date = new Date()): string {
  const t = new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()));
  const weekday = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - weekday);
  const year = t.getUTCFullYear();
  const week = Math.ceil(((t.getTime() - Date.UTC(year, 0, 1)) / DAY_MS + 1) / 7);
  return `${year}-W${String(week).padStart(2, "0")}`;
}

/** UTC midnight of the Monday opening the ISO week that contains `date`. */
function isoWeekStart(date: Date): Date {
  const weekday = date.getUTCDay() || 7;
  return new Date(
    Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate() - (weekday - 1))
  );
}

/** The last `SERIES_DAYS` UTC day stamps, oldest first, ending with the day of `now`. */
function seriesDays(now: Date): string[] {
  const midnight = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  return Array.from({ length: SERIES_DAYS }, (_, i) =>
    today(new Date(midnight - (SERIES_DAYS - 1 - i) * DAY_MS))
  );
}

/** The last `SERIES_WEEKS` ISO weeks, oldest first, ending with the week of `now`. */
function seriesWeeks(now: Date): { week: string; start: string }[] {
  const monday = isoWeekStart(now).getTime();
  // Stepping Mondays back and stamping each one, rather than decrementing the week number,
  // keeps 53-week years like 2026 correct
  return Array.from({ length: SERIES_WEEKS }, (_, i) => {
    const start = new Date(monday - (SERIES_WEEKS - 1 - i) * 7 * DAY_MS);
    return { week: isoWeek(start), start: today(start) };
  });
}

/**
 * Digest identifying a machine for the lifetime of one `stamp`.
 *
 * `stamp` is inside the hash, so the digest rotates with it and cannot follow a
 * machine beyond it: a day stamp gives daily uniques, a week stamp gives weekly
 * uniques. Counting distinct machines over a period requires a digest stable
 * across that period, so the period is chosen here rather than by unioning
 * shorter buckets, which would count one machine once per bucket.
 *
 * The IP comes only from `x-real-ip` / `x-forwarded-for`, which Vercel's edge
 * overwrites with the connecting client, so a caller cannot choose its own
 * digest. `cf-connecting-ip` is deliberately ignored: kasetto.dev is served by
 * Vercel directly, so that header is whatever the client sent. Putting the
 * domain behind a proxy makes these headers the proxy's IP and needs this
 * revisited.
 */
async function visitorDigest(request: Request, stamp: string): Promise<string> {
  const ip =
    request.headers.get("x-real-ip") ??
    request.headers.get("x-forwarded-for")?.split(",")[0]?.trim() ??
    "unknown";
  const ua = request.headers.get("user-agent") ?? "unknown";
  const salt = process.env.STATS_SALT ?? "";
  const bytes = new TextEncoder().encode(`${stamp}:${ip}:${ua}:${salt}`);
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(hash).slice(0, 16))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

/** Record one hit. Never throws: a counter failure must not fail the request it rode in on. */
export async function recordHit(kind: HitKind, request: Request): Promise<void> {
  const db = redis();
  if (!db) {
    return;
  }
  try {
    const day = today();
    const week = isoWeek();
    const dayKey = `kasetto:${kind}:day:${day}`;
    const dayUniqKey = `kasetto:${kind}:uniq:${day}`;
    const weekUniqKey = `kasetto:${kind}:uniq:week:${week}`;
    await db
      .pipeline()
      .incr(`kasetto:${kind}:total`)
      .incr(dayKey)
      .expire(dayKey, RETENTION_SECS)
      .pfadd(dayUniqKey, await visitorDigest(request, day))
      .expire(dayUniqKey, RETENTION_SECS)
      .pfadd(weekUniqKey, await visitorDigest(request, week))
      .expire(weekUniqKey, RETENTION_SECS)
      .exec();
  } catch (error) {
    console.error("[stats] failed to record hit", error);
  }
}

/** Remember the last release tag GitHub served, so /latest can fall back to it. */
export async function rememberTag(tag: string): Promise<void> {
  const db = redis();
  if (!db) {
    return;
  }
  try {
    await db.set("kasetto:latest-tag", tag);
  } catch (error) {
    console.error("[stats] failed to remember tag", error);
  }
}

export async function lastKnownTag(): Promise<string | null> {
  const db = redis();
  if (!db) {
    return null;
  }
  try {
    return await db.get<string>("kasetto:latest-tag");
  } catch (error) {
    console.error("[stats] failed to read tag", error);
    return null;
  }
}

export type DailyPoint = { date: string; hits: number; unique: number };

export type WeeklyPoint = { week: string; start: string; unique: number };

export type KindStats = {
  total: number;
  /** Distinct machines today. */
  uniqueToday: number;
  /** Distinct machines this ISO week, not a rolling 7-day window. */
  uniqueThisWeek: number;
  hitsToday: number;
  /** One entry per UTC day over the last 90 days, oldest first, ending today. */
  daily: DailyPoint[];
  /** One entry per ISO week over the last 13 weeks, oldest first, ending this week. */
  weekly: WeeklyPoint[];
};

export type Stats = Record<HitKind, KindStats> | null;

const KINDS: HitKind[] = ["install", "install-ps1", "ping"];

/**
 * Read every counter back, including the daily and weekly series. Returns null when no
 * store is configured.
 *
 * Everything goes out as one pipeline: a single MGET for the totals and every day
 * counter, then one PFCOUNT per HyperLogLog, because a multi-key PFCOUNT returns the
 * cardinality of the union rather than one count per key. The snapshot fields are the
 * last points of the series, so both always come from the same instant.
 */
export async function readStats(): Promise<Stats> {
  const db = redis();
  if (!db) {
    return null;
  }
  const now = new Date();
  const days = seriesDays(now);
  const weeks = seriesWeeks(now);

  const counterKeys = KINDS.flatMap((kind) => [
    `kasetto:${kind}:total`,
    ...days.map((day) => `kasetto:${kind}:day:${day}`),
  ]);
  const uniqueKeys = KINDS.flatMap((kind) => [
    ...days.map((day) => `kasetto:${kind}:uniq:${day}`),
    ...weeks.map(({ week }) => `kasetto:${kind}:uniq:week:${week}`),
  ]);
  const pipeline = db.pipeline().mget(counterKeys);
  for (const key of uniqueKeys) {
    pipeline.pfcount(key);
  }
  const [counters, ...uniques] = await pipeline.exec<[(number | null)[], ...number[]]>();

  const counterStride = 1 + days.length;
  const uniqueStride = days.length + weeks.length;
  const entries = KINDS.map((kind, k) => {
    const hits = counters.slice(k * counterStride, (k + 1) * counterStride);
    const kindUniques = uniques.slice(k * uniqueStride, (k + 1) * uniqueStride);
    const daily = days.map((date, i) => ({
      date,
      hits: hits[1 + i] ?? 0,
      unique: kindUniques[i] ?? 0,
    }));
    const weekly = weeks.map(({ week, start }, i) => ({
      week,
      start,
      unique: kindUniques[days.length + i] ?? 0,
    }));
    const lastDay = daily[daily.length - 1];
    const lastWeek = weekly[weekly.length - 1];
    return [
      kind,
      {
        total: hits[0] ?? 0,
        hitsToday: lastDay?.hits ?? 0,
        uniqueToday: lastDay?.unique ?? 0,
        uniqueThisWeek: lastWeek?.unique ?? 0,
        daily,
        weekly,
      },
    ] as const;
  });
  return Object.fromEntries(entries) as Record<HitKind, KindStats>;
}
