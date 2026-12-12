"use client";

import { useEffect, useRef, useState } from "react";
import type { Schemas } from "@/api/client";

/** The part of the location after `#`, which picks the view. Navigation never reloads the page, so
 * the token kept in memory survives it. */
export function useHash(): string {
  const [hash, setHash] = useState("");
  useEffect(() => {
    const read = () => setHash(window.location.hash.replace(/^#/, "") || "/runs");
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, []);
  return hash;
}

/** The hash of a view inside one factory, such as `at("payments", "/runs")`. */
export function at(factory: string, path: string): string {
  return `#/f/${encodeURIComponent(factory)}${path}`;
}

/** Calls `fn` now and every `ms` while `active` holds. */
export function usePoll(fn: () => Promise<void> | void, ms: number, active = true, deps: unknown[] = []) {
  const saved = useRef(fn);
  saved.current = fn;
  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async () => {
      try {
        await saved.current();
      } finally {
        if (!stopped) timer = setTimeout(tick, ms);
      }
    };
    void tick();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ms, active, ...deps]);
}

export function Status({ value }: { value: string }) {
  return <span className={`status ${value}`}>{value}</span>;
}

export function When({ at }: { at?: string | null }) {
  if (!at) return <span className="muted">-</span>;
  const d = new Date(at);
  return <time dateTime={at} title={at}>{d.toLocaleString()}</time>;
}

export function Diagnostics({ items }: { items?: Schemas["Diagnostic"][] }) {
  if (!items || items.length === 0) return null;
  return (
    <ul className="diags" aria-label="Diagnostics">
      {items.map((d, i) => (
        <li key={i} className={d.severity === "error" ? "bad" : d.severity === "warning" ? "warn" : "muted"}>
          <strong>{d.severity}</strong> <code>{d.rule}</code> {d.file ? <code>{d.file}{d.line ? `:${d.line}` : ""}</code> : null}
          {d.pointer ? <code> {d.pointer}</code> : null}: {d.message}
        </li>
      ))}
    </ul>
  );
}

export function Notice({ tone, children }: { tone: "bad" | "good" | "warn"; children: React.ReactNode }) {
  return (
    <div className={`notice ${tone}`} role={tone === "bad" ? "alert" : "status"}>
      {children}
    </div>
  );
}
