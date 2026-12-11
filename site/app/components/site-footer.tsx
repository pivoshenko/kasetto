import Link from "next/link";
import { FaGithub, FaGlobe, FaLinkedinIn } from "react-icons/fa";
import { REPO_URL as REPO } from "@/lib/site";
import { BrandLogo } from "./brand-mark";

const FOOTER = [
  {
    title: "Docs",
    links: [
      { label: "Quick start", href: "/docs" },
      { label: "Installation", href: "/docs/installation" },
      { label: "Configuration", href: "/docs/configuration" },
      { label: "Commands", href: "/docs/commands" },
      { label: "Cookbook", href: "/docs/cookbook" },
    ],
  },
  {
    title: "More",
    links: [
      { label: "Supported agents", href: "/docs/agents" },
      { label: "FAQ", href: "/docs/faq" },
      { label: "Security", href: "/docs/security" },
      { label: "CI & automation", href: "/docs/ci" },
    ],
  },
];

function External({
  href,
  label,
  children,
}: {
  href: string;
  label?: string;
  children: React.ReactNode;
}) {
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" aria-label={label}>
      {children}
    </a>
  );
}

export function SiteFooter() {
  return (
    <footer className="lp-footer">
      <div className="lp-footer-brand">
        <Link href="/" className="lp-footer-name display" aria-label="Kasetto home">
          <BrandLogo className="brand-logo" /> kasetto
        </Link>
        <p className="lp-footer-meta">&copy; 2026 Volodymyr Pivoshenko</p>
        <a href="mailto:contact@pivoshenko.dev" className="lp-footer-meta">
          contact@pivoshenko.dev
        </a>
        <div className="lp-footer-social">
          <External href="https://pivoshenko.dev" label="Author's blog">
            <FaGlobe aria-hidden />
          </External>
          <External href={REPO} label="GitHub">
            <FaGithub aria-hidden />
          </External>
          <External href="https://linkedin.com/in/pivoshenko" label="LinkedIn">
            <FaLinkedinIn aria-hidden />
          </External>
          <a
            href="https://backlinklog.com/listing/kasetto.dev?utm_source=backlinklog&utm_medium=badge"
            className="lp-footer-badge"
          >
            <img
              src="https://backlinklog.com/badge/kasetto.dev.svg"
              alt="Listed on BacklinkLog"
              width={112}
              height={28}
            />
          </a>
        </div>
      </div>

      <div className="lp-footer-cols">
        {FOOTER.map((col) => (
          <nav key={col.title} className="lp-footer-col" aria-label={col.title}>
            <h3 className="lp-footer-title">{col.title}</h3>
            <ul>
              {col.links.map((l) => (
                <li key={l.label}>
                  {l.href.startsWith("http") ? (
                    <External href={l.href}>{l.label}</External>
                  ) : (
                    <Link href={l.href}>{l.label}</Link>
                  )}
                </li>
              ))}
            </ul>
          </nav>
        ))}
      </div>
    </footer>
  );
}
