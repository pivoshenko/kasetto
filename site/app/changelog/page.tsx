import type { Metadata } from "next";
import { GoArrowUpRight } from "react-icons/go";
import { getReleases } from "@/lib/changelog";
import { REPO_URL } from "@/lib/site";

// Matches the fetch in getReleases; a new CLI release shows up within the hour without a deploy
export const revalidate = 3600;

const DESCRIPTION = "What changed in each release of the kasetto CLI.";

export const metadata: Metadata = {
  title: "Changelog",
  description: DESCRIPTION,
  alternates: { canonical: "/changelog" },
  openGraph: { url: "/changelog", title: "Changelog - Kasetto", description: DESCRIPTION },
  twitter: { title: "Changelog - Kasetto", description: DESCRIPTION },
};

const DATE = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeZone: "UTC" });

export default async function Changelog() {
  const releases = await getReleases(revalidate);

  return (
    <div className="lp">
      <main className="lp-section cl">
        <header className="cl-head">
          <h1 className="lp-h2 display">Changelog</h1>
          <p className="cl-lede">
            New features, improvements, and fixes in each release of <code>kst</code>. Run{" "}
            <code>kst self update</code> to get the latest.
          </p>
        </header>

        <ol className="cl-list">
          {releases.map((release, index) => {
            const id = `v${release.version.replaceAll(".", "-")}`;
            return (
              <li
                key={release.version}
                id={id}
                className="cl-release"
                aria-labelledby={`${id}-title`}
              >
                <div className="cl-meta">
                  <h2 id={`${id}-title`} className="cl-version">
                    <a href={`#${id}`}>v{release.version}</a>
                  </h2>
                  <time className="cl-date" dateTime={release.date}>
                    {DATE.format(new Date(release.date))}
                  </time>
                  {index === 0 && <span className="cl-latest">Latest</span>}
                  <a
                    className="cl-tag"
                    href={`${REPO_URL}/releases/tag/v${release.version}`}
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    Release notes
                    <GoArrowUpRight aria-hidden />
                  </a>
                </div>
                <ul className="cl-notes">
                  {release.notes.map((note) => (
                    <li key={`${note.kind}-${note.scope}-${note.text}`} className="cl-note">
                      <span className="cl-kind" data-kind={note.kind.toLowerCase()}>
                        {note.kind}
                      </span>
                      <span className="cl-text">
                        {note.scope && <span className="cl-scope">{note.scope}</span>}
                        {note.text}
                      </span>
                    </li>
                  ))}
                </ul>
              </li>
            );
          })}
        </ol>
      </main>
    </div>
  );
}
