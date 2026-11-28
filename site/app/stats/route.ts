import { readStats, type Stats } from "@/lib/stats";

export const dynamic = "force-dynamic";

/**
 * Install and usage counters as JSON.
 *
 * `install` and `install-ps1` count script downloads, so they see only the
 * `curl`/`irm` path and not Homebrew, Scoop or `cargo install`. `ping` counts
 * the CLI's daily update check, so it sees every install channel, and its
 * `uniqueThisWeek` is the active-install figure.
 *
 * `uniqueThisWeek` buckets by ISO week rather than a rolling 7 days, because a
 * machine only counts once per period the digest is stable across.
 *
 * Each kind also carries two series, oldest first, for trend graphs:
 *
 * - `daily`: one `{ date, hits, unique }` per UTC day over the last 90 days,
 *   ending today, with a day that saw no traffic reported as zeros
 * - `weekly`: one `{ week, start, unique }` per ISO week over the last 13
 *   weeks, ending with the current one, where `start` is that week's Monday
 *   (UTC). Weekly uniques come from their own HyperLogLog, so they are not the
 *   sum of the daily ones
 *
 * The 90-day window matches the per-day key retention, so older points no
 * longer exist to report.
 *
 * A successful read is CDN-cached for 15 minutes, since one uncached read costs
 * a few hundred Upstash commands and the route is polled by dashboards. The
 * route stays `force-dynamic` so nothing is prerendered at build time; the
 * cache lives in the CDN, and error responses are never cached.
 *
 * Ungated on purpose: these are vanity counters, not private data.
 */
export async function GET() {
  // `readStats` propagates rather than swallowing, unlike the write helpers:
  // those ride on a request that must succeed regardless, while reporting is
  // this route's whole job, so a dead store has to be distinguishable here
  // from a store that was never configured
  let stats: Stats;
  try {
    stats = await readStats();
  } catch (error) {
    console.error("[stats] failed to read counters", error);
    return Response.json({ error: "stats store unavailable" }, { status: 503 });
  }
  if (!stats) {
    return Response.json({ error: "no stats store configured" }, { status: 503 });
  }
  return Response.json(stats, {
    headers: { "Cache-Control": "public, s-maxage=900, stale-while-revalidate=300" },
  });
}
