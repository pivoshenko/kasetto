import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { getReleases, parseChangelog } from "@/lib/changelog";

const SAMPLE = `# Changelog

## [site 1.0.0] - 2026-12-11

### Features

- [site] Add a changelog page

## [cli 3.16.0] - 2026-12-10

### Bug fixes

- [sync] Keep grok cleanup in step with other agents

### Documentation

- [contributors] Add Grace Mejia

### Features

- [agent] Add grok support
- Print the lock path

## [cli 3.15.1] - 2026-12-09

### Build

- Update cargo dependencies

### Features

- [site] Rebrand the site

## [cli 3.15.0] - 2026-12-08

### Performance

- [tui] Draw only the rows that changed
`;

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("parseChangelog", () => {
  it("keeps cli releases and the notes a user can notice, new before fixed", () => {
    expect(parseChangelog(SAMPLE)).toEqual([
      {
        version: "3.16.0",
        date: "2026-12-10",
        notes: [
          { kind: "New", scope: "agent", text: "Add grok support" },
          { kind: "New", scope: null, text: "Print the lock path" },
          { kind: "Fixed", scope: "sync", text: "Keep grok cleanup in step with other agents" },
        ],
      },
      {
        version: "3.15.0",
        date: "2026-12-08",
        notes: [{ kind: "Improved", scope: "tui", text: "Draw only the rows that changed" }],
      },
    ]);
  });

  it("reads every cli release in the real CHANGELOG.md", () => {
    const markdown = readFileSync(join(import.meta.dirname, "../../CHANGELOG.md"), "utf8");
    const versions = [
      ...markdown.matchAll(/^## \[cli (\d+\.\d+\.\d+)\] - \d{4}-\d{2}-\d{2}$/gm),
    ].map((match) => match[1]);
    const releases = parseChangelog(markdown);

    expect(releases.length).toBeGreaterThan(0);
    expect(versions).toEqual(expect.arrayContaining(releases.map((release) => release.version)));
    for (const release of releases) {
      for (const note of release.notes) expect(note.text).not.toMatch(/^\[/);
    }
  });

  it("lists a commit subject once per release, even when git-cliff wrote it twice", () => {
    const markdown = readFileSync(join(import.meta.dirname, "../../CHANGELOG.md"), "utf8");
    for (const release of parseChangelog(markdown)) {
      const keys = release.notes.map((note) => `${note.kind}-${note.scope}-${note.text}`);
      expect(keys).toEqual([...new Set(keys)]);
    }
  });
});

describe("getReleases", () => {
  it("throws when github answers with an error status, so the cached page survives", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("", { status: 503 }))
    );
    await expect(getReleases()).rejects.toThrow("503");
  });

  it("throws when the file holds no cli release", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("# Changelog\n"))
    );
    await expect(getReleases()).rejects.toThrow("drifted");
  });
});
