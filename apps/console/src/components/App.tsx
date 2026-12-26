"use client";

import { useCallback, useEffect, useMemo, useState, type FormEvent, type ReactElement, type ReactNode } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import AppBar from "@mui/material/AppBar";
import Avatar from "@mui/material/Avatar";
import Box from "@mui/material/Box";
import Breadcrumbs from "@mui/material/Breadcrumbs";
import Button from "@mui/material/Button";
import Container from "@mui/material/Container";
import Divider from "@mui/material/Divider";
import Drawer from "@mui/material/Drawer";
import IconButton from "@mui/material/IconButton";
import Link from "@mui/material/Link";
import List from "@mui/material/List";
import ListItemButton from "@mui/material/ListItemButton";
import ListItemIcon from "@mui/material/ListItemIcon";
import ListItemText from "@mui/material/ListItemText";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Stack from "@mui/material/Stack";
import TextField from "@mui/material/TextField";
import Toolbar from "@mui/material/Toolbar";
import Typography from "@mui/material/Typography";
import useMediaQuery from "@mui/material/useMediaQuery";
import { useTheme } from "@mui/material/styles";
import ArrowDropDown from "@mui/icons-material/ArrowDropDown";
import DashboardOutlined from "@mui/icons-material/DashboardOutlined";
import FactCheckOutlined from "@mui/icons-material/FactCheckOutlined";
import FactoryOutlined from "@mui/icons-material/FactoryOutlined";
import HistoryOutlined from "@mui/icons-material/HistoryOutlined";
import InboxOutlined from "@mui/icons-material/InboxOutlined";
import KeyOutlined from "@mui/icons-material/KeyOutlined";
import MenuIcon from "@mui/icons-material/Menu";
import MenuBookOutlined from "@mui/icons-material/MenuBookOutlined";
import MemoryOutlined from "@mui/icons-material/MemoryOutlined";
import OpenInNew from "@mui/icons-material/OpenInNew";
import PlayArrowOutlined from "@mui/icons-material/PlayArrowOutlined";
import PanToolOutlined from "@mui/icons-material/PanToolOutlined";
import PrecisionManufacturingOutlined from "@mui/icons-material/PrecisionManufacturingOutlined";
import ApiOutlined from "@mui/icons-material/ApiOutlined";
import SearchIcon from "@mui/icons-material/Search";
import InputAdornment from "@mui/material/InputAdornment";
import { ColorSchemeToggle, Field, Hint, Notice, PageIcon, Panel, atForge, forgePrefix, setCurrentForge, useHash } from "./ui";
import AccountTreeOutlined from "@mui/icons-material/AccountTreeOutlined";
import BoltOutlined from "@mui/icons-material/BoltOutlined";
import BuildOutlined from "@mui/icons-material/BuildOutlined";
import CallMergeOutlined from "@mui/icons-material/CallMergeOutlined";
import FolderOpenOutlined from "@mui/icons-material/FolderOpenOutlined";
import GradingOutlined from "@mui/icons-material/GradingOutlined";
import PsychologyOutlined from "@mui/icons-material/PsychologyOutlined";
import SettingsOutlined from "@mui/icons-material/SettingsOutlined";
import SmartToyOutlined from "@mui/icons-material/SmartToyOutlined";
import SpeedOutlined from "@mui/icons-material/SpeedOutlined";
import TerminalOutlined from "@mui/icons-material/TerminalOutlined";
import WebhookOutlined from "@mui/icons-material/WebhookOutlined";
import { ForgesContext, connect, forgeById, linked, signedIn, useForges, type Forge, type Forges } from "./forges";
import Runs from "./Runs";
import RunView from "./RunView";
import Runners from "./Runners";
import Deliveries, { DeliveryView } from "./Deliveries";
import Factory from "./Factory";
import Blueprint from "./Blueprint";
import Benchmarks from "./Benchmarks";
import Setup from "./Setup";
import Docs, { DocsFactory } from "./Docs";
import Fleet, { FactoriesPage, FactoryOverview } from "./Fleet";
import { FleetDeliveries, FleetRunners, FleetRuns, History } from "./Lists";
import Access from "./Access";
import { DefinitionList, KINDS } from "./Definitions";
import Settings from "./Settings";
import Contributions, { ContributionView, hasContributions } from "./Contributions";
import Work from "./Work";
import AgentReadiness from "./AgentReadiness";
import RocketLaunchOutlined from "@mui/icons-material/RocketLaunchOutlined";
import Logout from "@mui/icons-material/Logout";
import Login from "@mui/icons-material/Login";

/** Access to the forge and factory a page works on. */
export type Session = {
  api: Client;
  /** The factory in the address. */
  factory: string;
  factories: Schemas["FactoryRecord"][];
  /** Whether the session has admin access. */
  admin: boolean;
  /** `null` for the home forge, else the link id. */
  forge: string | null;
  /** The phases the forge's server implements. */
  phases: number[];
};

/** The sidebar: forge-wide sections, the same on every page. */
const SECTIONS: { key: string; label: string; icon: ReactNode; admin?: boolean }[] = [
  { key: "fleet", label: "Fleet", icon: <DashboardOutlined /> },
  { key: "work", label: "Work on a repo", icon: <RocketLaunchOutlined /> },
  { key: "agent-readiness", label: "Agent Readiness", icon: <FactCheckOutlined /> },
  { key: "factories", label: "Factories", icon: <FactoryOutlined /> },
  { key: "runs", label: "Runs", icon: <PlayArrowOutlined /> },
  { key: "gates", label: "Gates", icon: <PanToolOutlined /> },
  { key: "deliveries", label: "Deliveries", icon: <InboxOutlined /> },
  { key: "runners", label: "Runners", icon: <MemoryOutlined /> },
  { key: "access", label: "Access", icon: <KeyOutlined />, admin: true },
  { key: "history", label: "History", icon: <HistoryOutlined /> },
];

/** The icon of each page under a factory, by its first path segment; the overview's is Factories'. */
const FACTORY_ICONS: Record<string, ReactElement> = {
  runs: <PlayArrowOutlined />,
  gates: <PanToolOutlined />,
  deliveries: <InboxOutlined />,
  contributions: <CallMergeOutlined />,
  blueprint: <AccountTreeOutlined />,
  workers: <SmartToyOutlined />,
  skills: <PsychologyOutlined />,
  automations: <BoltOutlined />,
  webhooks: <WebhookOutlined />,
  scorers: <GradingOutlined />,
  benchmarks: <SpeedOutlined />,
  files: <FolderOpenOutlined />,
  runners: <MemoryOutlined />,
  executors: <TerminalOutlined />,
  settings: <SettingsOutlined />,
  setup: <BuildOutlined />,
  configuration: <SettingsOutlined />,
  prompts: <MenuBookOutlined />,
};

/** The icon for the page at an address, shown beside its title. */
function pageIcon(route: Route): ReactElement | null {
  const [top = "fleet", factory, section] = route.segs;
  if (top === "factories" && factory) return section ? (FACTORY_ICONS[section] ?? <FactoryOutlined />) : <FactoryOutlined />;
  if (top === "docs") return <MenuBookOutlined />;
  const s = SECTIONS.find((x) => x.key === top);
  return s ? (s.icon as ReactElement) : null;
}

/** The pages under a factory, by their first path segment, as the breadcrumbs name them. */
export const FACTORY_PAGES: Record<string, string> = {
  runs: "Runs",
  gates: "Gates",
  deliveries: "Deliveries",
  contributions: "Contributions",
  blueprint: "Blueprint",
  workers: "Workers",
  skills: "Skills",
  automations: "Automations",
  webhooks: "Webhooks",
  scorers: "Scorers",
  benchmarks: "Benchmarks",
  files: "Files",
  runners: "Runners",
  executors: "Executors",
  settings: "Settings",
  setup: "Setup",
  configuration: "Configuration",
  prompts: "Stage prompts",
};

/** An address split into the forge, decoded path segments, and query. */
type Route = { forge: string | null; segs: string[]; query: string; from: string | null };

export function parseHash(hash: string): Route {
  const [path, query = ""] = hash.split("?");
  let segs = path.split("/").filter(Boolean).map((s) => {
    try {
      return decodeURIComponent(s);
    } catch {
      return s;
    }
  });
  let forge: string | null = null;
  if (segs[0] === "forges" && segs[1]) {
    forge = segs[1];
    segs = segs.slice(2);
  }
  const from = new URLSearchParams(query).get("from");
  return { forge, segs, query, from };
}

/** The phase 4b address `#/f/{factory}/{section}/...`, moved to `#/factories/{factory}/...`. The
 * old Factory section is Files now. */
export function redirectOld(hash: string): string | null {
  const m = hash.match(/^\/f\/([^/?]+)(?:\/([^/?]*))?(.*)$/);
  if (!m) return null;
  const section = m[2] === "factory" ? "files" : m[2] || "runs";
  return `#/factories/${m[1]}/${section}${m[3]}`;
}

/** Connects to the home forge, then shows the page the hash names. Deep links
 * `/console/f/{factory}/...` and `#/f/{factory}/...` move to `#/factories/{factory}/...`. Every
 * token is kept in memory only and cleared on reload. */
export default function App() {
  const [forges, setForges] = useState<Forge[]>([]);
  const [checkingHome, setCheckingHome] = useState(true);
  const hash = useHash();
  useEffect(() => {
    // `/console/f/payments/runs` opens `#/factories/payments/runs`.
    const m = window.location.pathname.match(/\/console\/(f\/.+?)\/?$/);
    if (m) {
      window.history.replaceState(null, "", `/console/${redirectOld(`/${m[1]}`) ?? "#/fleet"}`);
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    }
  }, []);

  const home = forgeById(forges, null);
  const loadLinks = useCallback(async (api: Client) => {
    const { data } = await api.GET("/forge-links");
    const links = data?.links ?? [];
    setForges((prev) => {
      const kept = prev.filter((f) => f.id === null);
      for (const l of links) {
        const old = prev.find((f) => f.id === l.id);
        kept.push(old && old.url === l.url.replace(/\/+$/, "") ? { ...old, label: l.label } : linked(l));
      }
      return kept;
    });
  }, []);

  useEffect(() => {
    let active = true;
    void connect({ id: null, label: "This forge", url: window.location.origin }, null).then((next) => {
      if (!active) return;
      if (next.state === "ok" && next.api) {
        setForges([next]);
        void loadLinks(next.api);
      }
      setCheckingHome(false);
    });
    return () => { active = false; };
  }, [loadLinks]);

  const value: Forges = useMemo(
    () => ({
      forges,
      async signIn(id, token) {
        const base = id === null ? { id: null, label: "This forge", url: window.location.origin } : forgeById(forges, id);
        if (!base) return "There is no such forge link.";
        const next = await connect(base, token);
        if (next.state !== "ok") return next.detail ?? "Sign-in failed.";
        setForges((prev) => (prev.some((f) => f.id === id) ? prev.map((f) => (f.id === id ? next : f)) : [next, ...prev]));
        if (id === null && next.api) await loadLinks(next.api);
        return null;
      },
      signOut(id) {
        if (id === null) setForges([]);
        else setForges((prev) => prev.map((f) => (f.id === id ? { ...f, api: null, token: null, factories: [], state: "signed-out" } : f)));
      },
      async refresh(id) {
        const f = forgeById(forges, id);
        if (!f?.api) return;
        const next = await connect(f, f.token);
        setForges((prev) => prev.map((p) => (p.id === id ? { ...next, label: p.label } : p)));
        if (id === null && next.api) await loadLinks(next.api);
      },
    }),
    [forges, loadLinks],
  );

  if (!home || home.state !== "ok") {
    const { forge, segs: [page, slug, section] } = parseHash(hash);
    if (forge === null && page === "docs") {
      return (
        <Container component="main" maxWidth="lg" sx={{ py: 3 }}>
          <Docs factory={null} slug={slug} section={section} />
        </Container>
      );
    }
    if (checkingHome) {
      return <Container component="main" sx={{ py: 3 }}><Typography role="status">Connecting to Forge…</Typography></Container>;
    }
    return (
      <ForgesContext.Provider value={value}>
        <SignIn />
      </ForgesContext.Provider>
    );
  }
  const old = redirectOld(hash);
  if (old) {
    window.location.replace(old);
    return null;
  }
  const route = parseHash(hash);
  setCurrentForge(route.forge);
  return (
    <ForgesContext.Provider value={value}>
      <Shell route={route} />
    </ForgesContext.Provider>
  );
}

const DRAWER = 220;

function Shell({ route }: { route: Route }) {
  const theme = useTheme();
  const wide = useMediaQuery(theme.breakpoints.up("md"));
  const [open, setOpen] = useState(false);
  const { forges, signOut } = useForges();
  const top = route.segs[0] ?? "fleet";
  // A page under a factory keeps the sidebar section it was opened from.
  const selected = route.from ?? (top === "factories" && route.segs[1] ? "factories" : top);
  const sidebar = (
    <Box component="nav" aria-label="Sections" sx={{ pt: 1 }}>
      <List dense>
        {SECTIONS.filter((s) => !s.admin || forges.some((f) => f.state === "ok" && f.admin)).map((s) => {
          const current = s.key === selected;
          return (
            <ListItemButton
              key={s.key}
              component="a"
              href={`#/${s.key}`}
              selected={current}
              aria-current={current ? "page" : undefined}
              onClick={() => setOpen(false)}
              sx={{ borderRadius: 1, mx: 1 }}
            >
              <ListItemIcon sx={{ minWidth: 36 }}>{s.icon}</ListItemIcon>
              <ListItemText primary={s.label} />
            </ListItemButton>
          );
        })}
      </List>
      <Divider sx={{ my: 1 }} />
      <List dense>
        <ListItemButton component="a" href="#/docs" selected={selected === "docs"} sx={{ borderRadius: 1, mx: 1 }}>
          <ListItemIcon sx={{ minWidth: 36 }}>
            <MenuBookOutlined />
          </ListItemIcon>
          <ListItemText primary="Docs" />
        </ListItemButton>
      </List>
    </Box>
  );
  return (
    <Box sx={{ display: "flex", minHeight: "100vh" }}>
      <AppBar position="fixed" component="header" sx={{ zIndex: (t) => t.zIndex.drawer + 1 }}>
        <Toolbar variant="dense" sx={{ gap: 2, py: 1 }}>
          {wide ? null : (
            <IconButton aria-label="Open the menu" onClick={() => setOpen(true)} edge="start" color="inherit">
              <MenuIcon />
            </IconButton>
          )}
          <Stack direction="row" spacing={1} sx={{ alignItems: "center", mr: 1 }}>
            <PrecisionManufacturingOutlined aria-hidden />
            <Typography component="strong" variant="h2" sx={{ fontWeight: 500, letterSpacing: "0.02em" }}>
              Forge
            </Typography>
          </Stack>
          <Search />
          <Box sx={{ flex: 1 }} />
          <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
            <Button href="/docs" target="_blank" rel="noreferrer" color="inherit" size="medium" startIcon={<ApiOutlined />} endIcon={<OpenInNew fontSize="small" />} sx={{ display: { xs: "none", sm: "inline-flex" } }}>
              API docs
            </Button>
            <ColorSchemeToggle onBar />
            {forgeById(forges, null)?.token && (
              <Button startIcon={<Logout />} variant="outlined" color="inherit" size="medium" onClick={() => signOut(null)} sx={{ borderColor: "rgba(255,255,255,0.5)" }}>
                Sign out
              </Button>
            )}
          </Stack>
        </Toolbar>
      </AppBar>
      <Drawer
        variant={wide ? "permanent" : "temporary"}
        open={wide || open}
        onClose={() => setOpen(false)}
        sx={{ width: DRAWER, flexShrink: 0, "& .MuiDrawer-paper": { width: DRAWER, boxSizing: "border-box" } }}
      >
        <Toolbar variant="dense" sx={{ py: 1 }} />
        {sidebar}
      </Drawer>
      <Container component="main" maxWidth="lg" sx={{ py: 3, flex: 1, minWidth: 0 }}>
        <Toolbar variant="dense" sx={{ py: 1 }} />
        <PageIcon.Provider value={pageIcon(route)}>
          <Page route={route} />
        </PageIcon.Provider>
      </Container>
    </Box>
  );
}

/** The page for an address. */
function Page({ route }: { route: Route }) {
  const { forges } = useForges();
  const [top, ...rest] = route.segs.length ? route.segs : ["fleet"];
  if (route.forge !== null) {
    const f = forgeById(forges, route.forge);
    if (!f) return <Notice tone="bad">There is no forge link {route.forge}.</Notice>;
    if (f.state !== "ok") {
      return (
        <>
          <Crumbs items={[["Forges", "#/fleet"], [f.label, null]]} />
          <ForgeSignIn forge={f} />
        </>
      );
    }
  }
  switch (top) {
    case "fleet":
      return <Fleet />;
    case "factories":
      if (!rest[0]) return <FactoriesPage />;
      return <FactoryPage route={route} factory={rest[0]} rest={rest.slice(1)} />;
    case "work":
      return <Work />;
    case "agent-readiness":
      return <AgentReadiness key={route.query} />;
    case "runs":
      return <FleetRuns />;
    case "gates":
      return <FleetRuns gates />;
    case "deliveries":
      return <FleetDeliveries />;
    case "runners":
      return <FleetRunners />;
    case "access":
      return <Access />;
    case "history":
      return <History />;
    case "docs":
      return <Docs factory={null} slug={rest[0]} section={rest[1]} />;
    default:
      return <Notice tone="bad">There is no page {route.segs.join("/")}.</Notice>;
  }
}

/** A page under `#/factories/{factory}/...`, with its breadcrumbs. */
function FactoryPage({ route, factory, rest }: { route: Route; factory: string; rest: string[] }) {
  const { forges, refresh } = useForges();
  const forge = forgeById(forges, route.forge)!;
  const ids = forge.factories.map((f) => f.id);
  const [section, ...more] = rest;
  const id = more.join("/");
  const crumbs: [string, string | null][] = [];
  if (forge.id !== null) crumbs.push(["Forges", "#/fleet"], [forge.label, null]);
  crumbs.push(["Factories", `#${forgePrefix(forge.id)}/factories`]);
  const crumbsWithFactory = (
    <Crumbs
      items={crumbs}
      factory={{ forge, factory, section: rest.length ? `/${section}` : "", others: ids }}
      tail={[
        ...(section ? [[FACTORY_PAGES[section] ?? section, more.length ? atForge(forge.id, factory, `/${section}`) : null] as [string, string | null]] : []),
        ...(more.length ? [[section === "configuration" && id === "repositories" ? "Repositories" : section === "configuration" && id === "blueprint" ? "Blueprint fields" : id, null] as [string, string | null]] : []),
      ]}
    />
  );
  if (!ids.includes(factory)) {
    return (
      <>
        {crumbsWithFactory}
        <Notice tone="bad">There is no factory {factory} that this token can see.</Notice>
      </>
    );
  }
  const session: Session = {
    api: forge.api!,
    factory,
    factories: forge.factories,
    admin: forge.admin,
    forge: forge.id,
    phases: forge.phases,
  };
  const onChanged = () => refresh(forge.id);
  let view: ReactNode;
  switch (section) {
    case undefined:
      view = <FactoryOverview session={session} />;
      break;
    case "runs":
      view = id ? <RunView session={session} runId={id} /> : <Runs session={session} />;
      break;
    case "gates":
      view = <FleetRuns gates factory={session} />;
      break;
    case "deliveries":
      view = id ? <DeliveryView session={session} deliveryId={id} /> : <Deliveries session={session} />;
      break;
    case "contributions":
      view = !hasContributions(session.phases) ? (
        <Notice tone="warn">This forge has no contributions: its server does not have phase 10.</Notice>
      ) : id ? (
        <ContributionView session={session} id={id} />
      ) : (
        <Contributions session={session} />
      );
      break;
    case "runners":
      view = id ? <Factory session={session} resource={`runners/${id}`} /> : <Runners session={session} />;
      break;
    case "files":
      view = <Factory session={session} resource={id || null} />;
      break;
    case "blueprint":
      view = <Blueprint session={session} />;
      break;
    case "benchmarks":
      view = <Benchmarks session={session} suite={id || null} />;
      break;
    case "executors":
      view = <Setup session={session} onFactoriesChanged={onChanged} />;
      break;
    case "settings":
      view = <Settings session={session} tab={more[0] ?? "general"} onFactoriesChanged={onChanged} />;
      break;
    case "configuration":
      view = <Setup session={session} onFactoriesChanged={onChanged} configuration section={id} />;
      break;
    case "setup":
      view = <Setup session={session} onFactoriesChanged={onChanged} />;
      break;
    default:
      if (KINDS[section]) {
        view = id ? (
          <Factory session={session} resource={`${section}/${id}`} />
        ) : (
          <DefinitionList session={session} kind={section} />
        );
      } else view = <Notice tone="bad">There is no page {section} under a factory.</Notice>;
  }
  return (
    <>
      {crumbsWithFactory}
      <DocsFactory.Provider value={factory}>
        <Box key={`${forge.id}/${factory}`}>{view}</Box>
      </DocsFactory.Provider>
    </>
  );
}

/** Breadcrumbs: forge-wide crumbs, then the factory with a menu of the others, then the tail. */
function Crumbs({
  items,
  factory,
  tail = [],
}: {
  items: [string, string | null][];
  factory?: { forge: Forge; factory: string; section: string; others: string[] };
  tail?: [string, string | null][];
}) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const crumb = ([label, href]: [string, string | null], i: number, last: boolean) =>
    href && !last ? (
      <Link key={i} href={href} underline="hover" color="inherit">
        {label}
      </Link>
    ) : (
      <Typography key={i} color={last ? "text.primary" : "inherit"} aria-current={last ? "page" : undefined}>
        {label}
      </Typography>
    );
  const all = [...items];
  return (
    <Breadcrumbs aria-label="Breadcrumbs" sx={{ mb: 2 }}>
      {all.map((c, i) => crumb(c, i, !factory && i === all.length - 1))}
      {factory ? (
        <Stack key="factory" direction="row" sx={{ alignItems: "center" }}>
          {tail.length ? (
            <Link href={atForge(factory.forge.id, factory.factory, "")} underline="hover" color="inherit">
              {factory.factory}
            </Link>
          ) : (
            <Typography color="text.primary" aria-current="page">
              {factory.factory}
            </Typography>
          )}
          {factory.others.length > 1 ? (
            <>
              <IconButton size="small" aria-label="Other factories" onClick={(e) => setAnchor(e.currentTarget)} sx={{ p: 0.25 }}>
                <ArrowDropDown fontSize="small" />
              </IconButton>
              <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)}>
                {factory.others.map((o) => (
                  <MenuItem
                    key={o}
                    selected={o === factory.factory}
                    component="a"
                    href={atForge(factory.forge.id, o, factory.section)}
                    onClick={() => setAnchor(null)}
                  >
                    {o}
                  </MenuItem>
                ))}
              </Menu>
            </>
          ) : null}
        </Stack>
      ) : null}
      {factory ? tail.map((c, i) => crumb(c, 100 + i, i === tail.length - 1)) : null}
    </Breadcrumbs>
  );
}

/** Finds a factory by id or name, or a run by id, across the signed-in forges. */
function Search() {
  const { forges } = useForges();
  const [q, setQ] = useState("");
  const [miss, setMiss] = useState(false);
  async function go(e: FormEvent) {
    e.preventDefault();
    const term = q.trim();
    if (!term) return;
    setMiss(false);
    const live = signedIn(forges);
    for (const f of live) {
      const hit = f.factories.find((x) => x.id === term || x.displayName.toLowerCase() === term.toLowerCase());
      if (hit) {
        window.location.hash = atForge(f.id, hit.id, "");
        return;
      }
    }
    for (const f of live) {
      for (const fac of f.factories) {
        const { data } = await f.api.GET("/factories/{factory}/runs/{runId}", { params: { path: { factory: fac.id, runId: term } } });
        if (data) {
          window.location.hash = atForge(f.id, fac.id, `/runs/${encodeURIComponent(term)}`);
          return;
        }
      }
    }
    const slash = term.indexOf("/");
    if (slash > 0) {
      // `payments/workers/implementer`: a resource of a factory.
      const fac = term.slice(0, slash);
      const f = live.find((x) => x.factories.some((y) => y.id === fac));
      if (f) {
        window.location.hash = atForge(f.id, fac, `/files/${term.slice(slash + 1)}`);
        return;
      }
    }
    setMiss(true);
  }
  return (
    <Box component="form" role="search" onSubmit={go} sx={{ display: { xs: "none", sm: "block" }, ml: { md: 6 } }}>
      <TextField
        size="small"
        margin="none"
        placeholder="Factory, run or factory/resource"
        value={q}
        error={miss}
        title={miss ? "Nothing found" : undefined}
        onChange={(e) => {
          setQ(e.target.value);
          setMiss(false);
        }}
        slotProps={{
          htmlInput: { "aria-label": "Search", spellCheck: false },
          input: {
            startAdornment: (
              <InputAdornment position="start" sx={{ color: "inherit" }}>
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          },
        }}
        sx={{
          width: 340,
          "& .MuiOutlinedInput-root": {
            color: "inherit",
            bgcolor: "rgba(255,255,255,0.15)",
            "&:hover": { bgcolor: "rgba(255,255,255,0.25)" },
            "& fieldset": { border: 0 },
            "&.Mui-focused": { bgcolor: "rgba(255,255,255,0.25)" },
            "&.Mui-error fieldset": { border: 2, borderColor: "#ffcdd2" },
          },
          "& .MuiInputAdornment-root": { color: "inherit" },
          "& input::placeholder": { color: "inherit", opacity: 0.8 },
        }}
      />
    </Box>
  );
}

/** Signs in to a linked forge with a token that forge issued. */
export function ForgeSignIn({ forge, compact }: { forge: Forge; compact?: boolean }) {
  const { signIn } = useForges();
  const [token, setToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const err = await signIn(forge.id, token.trim());
    setBusy(false);
    if (err) setError(err);
    else setToken("");
  }
  return (
    <Box component="form" onSubmit={submit} aria-label={`Sign in to ${forge.label}`}>
      {compact ? null : (
        <Hint>
          Paste an operator or admin token that <code>{forge.url}</code> issued. It is kept in this tab&apos;s memory and is
          sent only to that forge.
        </Hint>
      )}
      <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
        <TextField
          size="small"
          margin="none"
          type="password"
          autoComplete="off"
          placeholder="forge_op_..."
          value={token}
          onChange={(e) => setToken(e.target.value)}
          slotProps={{ htmlInput: { "aria-label": `Token for ${forge.label}`, spellCheck: false } }}
          sx={{ width: 260 }}
        />
        <Button startIcon={<Login />} variant="outlined" type="submit" disabled={busy || !token.trim()}>
          Sign in
        </Button>
      </Stack>
      {error || forge.detail ? (
        <Box sx={{ mt: 1 }}>
          <Notice tone="bad">{error ?? forge.detail}</Notice>
        </Box>
      ) : null}
    </Box>
  );
}

function SignIn() {
  const { signIn } = useForges();
  const [token, setToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const err = await signIn(null, token.trim());
      if (err) setError(err === "That is not an operator or admin token for this forge." ? "That is not an operator or admin token for this server." : err);
    } catch (err) {
      setError(describe(err, "The server did not answer."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Container component="main" maxWidth="sm" sx={{ py: 8 }}>
      <Stack direction="row" sx={{ justifyContent: "flex-end", mb: 2 }}>
        <ColorSchemeToggle />
      </Stack>
      <Panel sx={{ p: 4, borderTop: 4, borderTopColor: "primary.main" }}>
        <Stack direction="row" spacing={1.5} sx={{ alignItems: "center", mb: 1.5 }}>
          <Avatar sx={{ bgcolor: "primary.main", color: "primary.contrastText" }}>
            <PrecisionManufacturingOutlined />
          </Avatar>
          <Typography variant="h1">Sign in to Forge</Typography>
        </Stack>
        <Hint>
          Paste the admin token that <code>forge serve</code> printed on first start, or an operator token from{" "}
          <code>forge token create</code> (<code>FORGE_TOKEN</code>). It stays in this tab&apos;s memory and is never
          saved.
        </Hint>
        <form onSubmit={submit}>
          <Field
            id="token"
            label="Operator token"
            type="password"
            autoComplete="off"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder="forge_op_..."
            slotProps={{ htmlInput: { spellCheck: false } }}
          />
          {error ? <Notice tone="bad">{error}</Notice> : null}
          <Button startIcon={<Login />} variant="contained" type="submit" size="medium" disabled={busy || !token.trim()} sx={{ mt: 1 }}>
            Sign in
          </Button>
        </form>
      </Panel>
    </Container>
  );
}
