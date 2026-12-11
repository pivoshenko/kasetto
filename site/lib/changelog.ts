/**
 * The CLI releases behind /changelog, read from the root CHANGELOG.md that git-cliff writes.
 *
 * The page fetches the file from `main` instead of bundling it: the site deploys only on its own
 * release, while Release CLI pushes a new entry to `main` the moment it tags, so a live read is
 * what keeps the page current without redeploying.
 */

const SOURCE = "https://raw.githubusercontent.com/pivoshenko/kasetto/main/CHANGELOG.md";

export type Kind = "New" | "Improved" | "Fixed";
export type Note = { kind: Kind; scope: string | null; text: string };
export type Release = { version: string; date: string; notes: Note[] };

// The git-cliff groups in cliff.toml whose commits a CLI user can notice. The rest describe the repository
const KINDS: Record<string, Kind> = {
  Features: "New",
  Performance: "Improved",
  "Bug fixes": "Fixed",
};
const ORDER: Kind[] = ["New", "Improved", "Fixed"];

// Before the site had its own unit, its commits and the repository's tooling landed in CLI releases too
const HIDDEN_SCOPES = new Set([
  "branding",
  "ci",
  "deps",
  "docs",
  "justfile",
  "landing",
  "lint",
  "site",
  "stats",
  "tests",
]);

/** The `cli` releases with at least one note for users, newest first as the file orders them. */
export function parseChangelog(markdown: string): Release[] {
  const releases: Release[] = [];
  let release: Release | undefined;
  let kind: Kind | undefined;
  for (const line of markdown.split("\n")) {
    const heading = line.match(/^## \[(\w+) (\d+\.\d+\.\d+)\] - (\d{4}-\d{2}-\d{2})$/);
    if (heading) {
      release =
        heading[1] === "cli" ? { version: heading[2], date: heading[3], notes: [] } : undefined;
      if (release) releases.push(release);
      kind = undefined;
      continue;
    }
    const group = line.match(/^### (.+)$/);
    if (group) {
      kind = KINDS[group[1]];
      continue;
    }
    const item = line.match(/^- (?:\[([^\]]+)\] )?(.+)$/);
    if (!item || !release || !kind) continue;
    const scope = item[1] ?? null;
    if (scope && HIDDEN_SCOPES.has(scope)) continue;
    // A change that landed as two commits under one subject reaches git-cliff twice
    const text = item[2];
    if (release.notes.some((n) => n.kind === kind && n.scope === scope && n.text === text))
      continue;
    release.notes.push({ kind, scope, text });
  }
  for (const each of releases)
    each.notes.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  return releases.filter((each) => each.notes.length > 0);
}

/**
 * Throws rather than returning nothing, so a failed revalidation keeps serving the last good page
 * instead of caching an empty one for the whole window.
 */
export async function getReleases(revalidate = 3600): Promise<Release[]> {
  const res = await fetch(SOURCE, { next: { revalidate } });
  if (!res.ok) {
    throw new Error(`[changelog] ${SOURCE} answered ${res.status}`);
  }
  const releases = parseChangelog(await res.text());
  if (releases.length === 0) {
    throw new Error(
      "[changelog] CHANGELOG.md held no cli release, so its heading format has drifted"
    );
  }
  return releases;
}
