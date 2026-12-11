"use client";

import { useEffect, useState } from "react";

const SECRET = "teto";

const ART_URL = "https://static.zerochan.net/Kasane.Teto.1024.4077055.webp";
const CREDIT_URL = "https://twitter.com/yachima_tana/status/1647153787923234816";
const CREDIT = "Kasane Teto, artwork by yachima tana";

/** Appends a typed key to the trailing buffer, keeping only as many characters as the secret has. */
export function pushKey(buffer: string, key: string): string {
  if (key.length !== 1) return buffer;
  return (buffer + key.toLowerCase()).slice(-SECRET.length);
}

export function isSecret(buffer: string): boolean {
  return buffer === SECRET;
}

// Typing in the docs search or any other field must never summon it
function isEditable(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))
  );
}

// "out" plays the slide back behind the edge; the element unmounts when that animation ends
type Peek = "hidden" | "in" | "out";

export function Teto() {
  const [peek, setPeek] = useState<Peek>("hidden");

  useEffect(() => {
    let buffer = "";
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPeek((p) => (p === "in" ? "out" : p));
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey || isEditable(e.target)) return;
      buffer = pushKey(buffer, e.key);
      if (isSecret(buffer)) {
        buffer = "";
        setPeek("in");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (peek === "hidden") return null;

  return (
    <aside
      className="teto"
      data-peek={peek}
      aria-label="Kasane Teto"
      onAnimationEnd={(e) => {
        if (e.target === e.currentTarget && peek === "out") setPeek("hidden");
      }}
    >
      {/* The credit rides on the bubble link, the alt text, and the tooltip instead of a visible label */}
      <a className="teto-bubble" href={CREDIT_URL} target="_blank" rel="noopener noreferrer">
        おはよう!
      </a>
      <button
        type="button"
        className="teto-peek"
        onClick={() => setPeek("out")}
        aria-label="Send Teto back"
        title={CREDIT}
      >
        <img src={ART_URL} alt={CREDIT} width={354} height={354} />
      </button>
    </aside>
  );
}
