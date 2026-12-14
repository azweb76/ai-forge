"use client";

import { createContext, useContext } from "react";
import { client, describe, type Client, type Schemas } from "@/api/client";

/** Why a forge shows no factories. */
export type ForgeState = "ok" | "signed-out" | "unreachable" | "rejected" | "too-old";

/** One forge the console watches: the home forge, which serves the console, or a linked forge. */
export type Forge = {
  /** `null` for the home forge, else the link id. */
  id: string | null;
  label: string;
  /** Base URL of its API. */
  url: string;
  api: Client | null;
  token: string | null;
  admin: boolean;
  factories: Schemas["FactoryRecord"][];
  /** The phases the forge's server implements, from `getFleet`. */
  phases: number[];
  state: ForgeState;
  /** Text for `state`, when it is not `ok`. */
  detail?: string;
};

export type Forges = {
  forges: Forge[];
  /** Signs in to a forge with a token; resolves to an error text, or null when signed in. */
  signIn: (id: string | null, token: string) => Promise<string | null>;
  signOut: (id: string | null) => void;
  /** Reloads a forge's factories, and for the home forge its links. */
  refresh: (id: string | null) => Promise<void>;
};

export const ForgesContext = createContext<Forges | null>(null);

export function useForges(): Forges {
  const f = useContext(ForgesContext);
  if (!f) throw new Error("no ForgesContext");
  return f;
}

export function forgeById(forges: Forge[], id: string | null): Forge | undefined {
  return forges.find((f) => f.id === id);
}

/** The forges that answer with a token: the ones whose pages can load. */
export function signedIn(forges: Forge[]): (Forge & { api: Client })[] {
  return forges.filter((f): f is Forge & { api: Client } => f.state === "ok" && f.api !== null);
}

/** `listFactories` with a token, on the forge at `url`. Resolves to the forge's new state. */
export async function connect(
  base: Pick<Forge, "id" | "label" | "url">,
  token: string,
): Promise<Forge> {
  const api = client(token, base.url);
  const empty = { ...base, api: null, token: null, admin: false, factories: [], phases: [] };
  try {
    const { data, error, response } = await api.GET("/factories");
    if (response.status === 401) {
      return { ...empty, state: "rejected", detail: "That is not an operator or admin token for this forge." };
    }
    if (!data) return { ...empty, state: "unreachable", detail: describe(error) };
    const fleet = await api.GET("/fleet");
    // A linked forge must be new enough to have the fleet view.
    if (base.id !== null && (fleet.response.status === 404 || fleet.response.status === 501)) {
      return { ...empty, state: "too-old", detail: "This forge has no fleet view (phase 11). Upgrade it to watch it here." };
    }
    const phases = fleet.data?.forge.builtPhases ?? [];
    return { ...base, api, token, admin: data.admin, factories: data.factories, phases, state: "ok" };
  } catch (err) {
    return {
      ...empty,
      state: "unreachable",
      detail:
        base.id === null
          ? describe(err, "The server did not answer.")
          : `The forge did not answer, or it refused this console's origin. Its FORGE_CONSOLE_ORIGINS must list ${window.location.origin}.`,
    };
  }
}

/** A linked forge with no token yet. */
export function linked(link: Schemas["ForgeLink"]): Forge {
  return {
    id: link.id,
    label: link.label,
    url: link.url.replace(/\/+$/, ""),
    api: null,
    token: null,
    admin: false,
    factories: [],
    phases: [],
    state: "signed-out",
  };
}

/** What a forge's state means, in a few words. */
export function stateText(f: Forge): string {
  switch (f.state) {
    case "ok":
      return "signed in";
    case "signed-out":
      return "signed out";
    case "unreachable":
      return "unreachable";
    case "rejected":
      return "token rejected";
    case "too-old":
      return "too old";
  }
}
