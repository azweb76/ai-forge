"use client";

import { createContext, useContext, useEffect, useRef, useState, type ReactElement, type ReactNode } from "react";
import Alert from "@mui/material/Alert";
import Box from "@mui/material/Box";
import Chip, { type ChipProps } from "@mui/material/Chip";
import Link from "@mui/material/Link";
import Paper from "@mui/material/Paper";
import Table from "@mui/material/Table";
import TableContainer from "@mui/material/TableContainer";
import TextField, { type TextFieldProps } from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Typography, { type TypographyProps } from "@mui/material/Typography";
import { useColorScheme } from "@mui/material/styles";
import type { SxProps, Theme } from "@mui/material/styles";
import BrightnessAuto from "@mui/icons-material/BrightnessAuto";
import DarkModeOutlined from "@mui/icons-material/DarkModeOutlined";
import Stack from "@mui/material/Stack";
import CheckCircleOutlined from "@mui/icons-material/CheckCircleOutlined";
import ErrorOutlined from "@mui/icons-material/ErrorOutlined";
import WarningAmberOutlined from "@mui/icons-material/WarningAmberOutlined";
import PauseCircleOutlined from "@mui/icons-material/PauseCircleOutlined";
import PlayCircleOutlined from "@mui/icons-material/PlayCircleOutlined";
import HourglassEmptyOutlined from "@mui/icons-material/HourglassEmptyOutlined";
import ScheduleOutlined from "@mui/icons-material/ScheduleOutlined";
import CancelOutlined from "@mui/icons-material/CancelOutlined";
import BlockOutlined from "@mui/icons-material/BlockOutlined";
import SendOutlined from "@mui/icons-material/SendOutlined";
import SkipNextOutlined from "@mui/icons-material/SkipNextOutlined";
import DoNotDisturbOnOutlined from "@mui/icons-material/DoNotDisturbOnOutlined";
import FiberManualRecord from "@mui/icons-material/FiberManualRecord";
import LightModeOutlined from "@mui/icons-material/LightModeOutlined";
import type { Schemas } from "@/api/client";
import { monospace } from "@/app/theme";

/** The part of the location after `#`, which picks the view. Navigation never reloads the page, so
 * the token kept in memory survives it. */
export function useHash(): string {
  const [hash, setHash] = useState("");
  useEffect(() => {
    const read = () => setHash(window.location.hash.replace(/^#/, "") || "/fleet");
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, []);
  return hash;
}

/** The forge the page in view belongs to: `null` for the home forge, or a link id. App sets it
 * before each render, so `at` links stay on the same forge. */
let currentForge: string | null = null;
export function setCurrentForge(forge: string | null) {
  currentForge = forge;
}

/** The hash prefix of a forge: empty for the home forge, `/forges/{link}` for a linked one. */
export function forgePrefix(forge: string | null): string {
  return forge ? `/forges/${encodeURIComponent(forge)}` : "";
}

/** The hash of a page under a factory of a given forge. */
export function atForge(forge: string | null, factory: string, path: string, from?: string): string {
  return `#${forgePrefix(forge)}/factories/${encodeURIComponent(factory)}${path}${from ? `?from=${from}` : ""}`;
}

/** The hash of a page under a factory of the forge in view, such as `at("payments", "/runs")`. */
export function at(factory: string, path: string, from?: string): string {
  return atForge(currentForge, factory, path, from);
}

const HEALTH_COLOR: Record<string, ChipProps["color"]> = {
  healthy: "success",
  attention: "warning",
  broken: "error",
  disabled: "default",
};

const HEALTH_ICON: Record<string, ReactElement> = {
  healthy: <CheckCircleOutlined />,
  attention: <WarningAmberOutlined />,
  broken: <ErrorOutlined />,
  disabled: <DoNotDisturbOnOutlined />,
};

/** A factory's health as a chip, with its reasons as the tooltip. */
export function HealthChip({ health, reasons }: { health: string; reasons?: { message: string }[] }) {
  const title = reasons?.map((r) => r.message).join("\n") ?? "";
  return (
    <Chip
      component="span"
      label={health}
      icon={HEALTH_ICON[health]}
      color={HEALTH_COLOR[health] ?? "default"}
      variant={health === "disabled" ? "outlined" : "filled"}
      title={title || undefined}
      sx={{ verticalAlign: "middle" }}
    />
  );
}

/** Calls `fn` now and every `ms` while the tab is visible. */
export function useVisiblePoll(fn: (signal: AbortSignal) => Promise<void> | void, ms: number, deps: unknown[] = []) {
  const [visible, setVisible] = useState(true);
  useEffect(() => {
    const read = () => setVisible(document.visibilityState !== "hidden");
    read();
    document.addEventListener("visibilitychange", read);
    return () => document.removeEventListener("visibilitychange", read);
  }, []);
  usePoll(fn, ms, visible, deps);
}

/** "3m", "2h 5m", "4d": how long ago `iso` was, or how long from `iso` to `until`. */
export function age(iso?: string | null, until?: number): string {
  if (!iso) return "-";
  const s = Math.max(0, Math.round(((until ?? Date.now()) - new Date(iso).getTime()) / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d`;
}

/** Calls `fn` now and every `ms` while `active` holds. */
export function usePoll(fn: (signal: AbortSignal) => Promise<void> | void, ms: number, active = true, deps: unknown[] = []) {
  const saved = useRef(fn);
  saved.current = fn;
  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async () => {
      try {
        await saved.current(controller.signal);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(tick, ms);
      }
    };
    void tick();
    return () => {
      controller.abort();
      if (timer) clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ms, active, ...deps]);
}

const STATUS_COLOR: Record<string, ChipProps["color"]> = {
  running: "primary",
  preparing: "primary",
  active: "primary",
  gated: "warning",
  ready: "warning",
  dispatched: "primary",
  done: "success",
  finished: "success",
  pass: "success",
  failed: "error",
  fail: "error",
  cancelled: "error",
  skipped: "default",
  queued: "warning",
  scored: "success",
};

const STATUS_ICON: Record<string, ReactElement> = {
  running: <PlayCircleOutlined />,
  preparing: <HourglassEmptyOutlined />,
  active: <PlayCircleOutlined />,
  gated: <PauseCircleOutlined />,
  ready: <ScheduleOutlined />,
  dispatched: <SendOutlined />,
  done: <CheckCircleOutlined />,
  finished: <CheckCircleOutlined />,
  pass: <CheckCircleOutlined />,
  failed: <ErrorOutlined />,
  fail: <ErrorOutlined />,
  cancelled: <CancelOutlined />,
  skipped: <SkipNextOutlined />,
  queued: <ScheduleOutlined />,
  scored: <CheckCircleOutlined />,
  unmatched: <BlockOutlined />,
};

/** A run, session, visit or delivery status as a chip, with an icon for its state. */
export function Status({ value }: { value: string }) {
  const color = STATUS_COLOR[value] ?? "default";
  return (
    <Chip
      component="span"
      label={value}
      icon={STATUS_ICON[value] ?? <FiberManualRecord sx={{ fontSize: "0.6rem !important" }} />}
      color={color}
      variant={color === "default" ? "outlined" : "filled"}
      sx={{ verticalAlign: "middle" }}
    />
  );
}

/** The icon of the page in view: App sets it from the address, and the page's title shows it. */
export const PageIcon = createContext<ReactElement | null>(null);

/** A page's title, with the page's icon in a tinted square beside it. The icon stays outside the
 * heading, so the heading's accessible name is its own text. `after` sits beside the title, such
 * as a help button or a health chip. */
export function PageTitle({ children, after, mb = 2 }: { children: ReactNode; after?: ReactNode; mb?: number }) {
  const icon = useContext(PageIcon);
  return (
    <Stack direction="row" spacing={1.5} sx={{ alignItems: "center", mb }}>
      {icon ? (
        <Box
          aria-hidden
          sx={{
            display: "inline-flex",
            alignItems: "center",
            justifyContent: "center",
            width: 40,
            height: 40,
            borderRadius: 2,
            flexShrink: 0,
            color: "primary.main",
            bgcolor: "rgba(var(--mui-palette-primary-mainChannel) / 0.12)",
          }}
        >
          {icon}
        </Box>
      ) : null}
      <Typography variant="h1" sx={{ minWidth: 0, overflowWrap: "anywhere" }}>
        {children}
      </Typography>
      {after}
    </Stack>
  );
}

export function When({ at }: { at?: string | null }) {
  if (!at) return <Muted>-</Muted>;
  const d = new Date(at);
  return (
    <time dateTime={at} title={at}>
      {d.toLocaleString()}
    </time>
  );
}

/** Secondary text, inline. */
export function Muted({ children, ...rest }: { children: ReactNode } & Omit<TypographyProps<"span">, "children">) {
  return (
    <Typography component="span" variant="inherit" color="text.secondary" {...rest}>
      {children}
    </Typography>
  );
}

/** Text in a tone, inline: `bad` for errors, `warn`, `good`. */
export function Tone({ tone, children, strong }: { tone: "bad" | "good" | "warn"; children: ReactNode; strong?: boolean }) {
  const color = tone === "bad" ? "error.main" : tone === "warn" ? "warning.main" : "success.main";
  return (
    <Typography component={strong ? "strong" : "span"} variant="inherit" sx={{ color, fontWeight: strong ? 600 : undefined }}>
      {children}
    </Typography>
  );
}

/** A paragraph of secondary text. */
export function Hint({ children, sx }: { children: ReactNode; sx?: SxProps<Theme> }) {
  return (
    <Typography color="text.secondary" variant="body2" sx={{ mb: 1.5, ...sx }}>
      {children}
    </Typography>
  );
}

/** One section of a page. */
export function Panel({ children, label, sx }: { children: ReactNode; label?: string; sx?: SxProps<Theme> }) {
  return (
    <Paper component="section" aria-label={label} sx={{ p: 2, mb: 2, ...sx }}>
      {children}
    </Paper>
  );
}

/** A table named for assistive tech and the tests, scrolling sideways on a narrow screen. */
export function DataTable({ label, children }: { label: string; children: ReactNode }) {
  return (
    <TableContainer>
      <Table aria-label={label}>{children}</Table>
    </TableContainer>
  );
}

/** A labelled text field. `mono` sets code text, as in the file editors. */
export function Field({
  mono,
  rows,
  ...props
}: Omit<TextFieldProps, "variant"> & { mono?: boolean; rows?: number }) {
  return (
    <TextField
      {...props}
      multiline={props.multiline ?? rows !== undefined}
      minRows={rows}
      sx={mono ? { "& textarea, & input": { fontFamily: monospace, fontSize: "0.85rem" }, ...props.sx } : props.sx}
    />
  );
}

/** A native select: keyboard-friendly, and `selectOption` works on it in the tests. */
export function SelectField({
  children,
  ariaLabel,
  ...props
}: Omit<TextFieldProps, "variant" | "select"> & { ariaLabel?: string; children: ReactNode }) {
  return (
    <TextField
      {...props}
      select
      slotProps={{
        select: { native: true },
        inputLabel: { shrink: true },
        htmlInput: ariaLabel ? { "aria-label": ariaLabel } : undefined,
      }}
    >
      {children}
    </TextField>
  );
}

/** A link inside the console. */
export function A({ href, children, ...rest }: { href: string; children: ReactNode; target?: string; rel?: string }) {
  return (
    <Link href={href} {...rest}>
      {children}
    </Link>
  );
}

/** A dark, scrolling block of log or token text. */
export function Pre({
  children,
  log,
  ...rest
}: { children: ReactNode; log?: boolean } & React.HTMLAttributes<HTMLPreElement> & { ref?: React.Ref<HTMLPreElement> }) {
  return (
    <Box
      component="pre"
      {...rest}
      sx={
        log
          ? {
              bgcolor: "#0d0d10",
              color: "#e4e4e8",
              p: 1.5,
              borderRadius: 1,
              maxHeight: "26rem",
              overflow: "auto",
              whiteSpace: "pre-wrap",
              fontSize: "0.8rem",
              m: 0,
            }
          : {
              bgcolor: "action.hover",
              border: 1,
              borderColor: "divider",
              p: 1,
              borderRadius: 1,
              overflow: "auto",
              whiteSpace: "pre-wrap",
              fontSize: "0.8rem",
            }
      }
    >
      {children}
    </Box>
  );
}

export function Diagnostics({ items }: { items?: Schemas["Diagnostic"][] }) {
  if (!items || items.length === 0) return null;
  return (
    <Box component="ul" aria-label="Diagnostics" sx={{ pl: 2.5, my: 1 }}>
      {items.map((d, i) => (
        <Typography
          component="li"
          variant="body2"
          key={i}
          color={d.severity === "error" ? "error.main" : d.severity === "warning" ? "warning.main" : "text.secondary"}
        >
          <strong>{d.severity}</strong> <code>{d.rule}</code> {d.file ? <code>{d.file}{d.line ? `:${d.line}` : ""}</code> : null}
          {d.pointer ? <code> {d.pointer}</code> : null}: {d.message}
        </Typography>
      ))}
    </Box>
  );
}

/** An outcome or problem. A `bad` notice is an alert; the others are status messages. */
export function Notice({ tone, children }: { tone: "bad" | "good" | "warn"; children: ReactNode }) {
  return (
    <Alert
      severity={tone === "bad" ? "error" : tone === "warn" ? "warning" : "success"}
      role={tone === "bad" ? "alert" : "status"}
      sx={{ "& .MuiAlert-message": { width: "100%", overflow: "hidden" } }}
    >
      {children}
    </Alert>
  );
}

/** System, light or dark. MUI saves the choice in this browser and follows the system setting
 * until one is picked. */
export function ColorSchemeToggle({ onBar }: { onBar?: boolean }) {
  const { mode, setMode } = useColorScheme();
  if (!mode) return null;
  return (
    <ToggleButtonGroup
      size="small"
      exclusive
      value={mode}
      aria-label="Color scheme"
      sx={
        onBar
          ? {
              "& .MuiToggleButton-root": { color: "rgba(255,255,255,0.8)", borderColor: "rgba(255,255,255,0.4)" },
              "& .MuiToggleButton-root.Mui-selected": { color: "#fff", bgcolor: "rgba(255,255,255,0.2)" },
              "& .MuiToggleButton-root.Mui-selected:hover": { bgcolor: "rgba(255,255,255,0.28)" },
            }
          : undefined
      }
      onChange={(_, next: "system" | "light" | "dark" | null) => {
        if (next) setMode(next);
      }}
    >
      <ToggleButton value="system" aria-label="Match the system" title="Match the system">
        <BrightnessAuto fontSize="small" />
      </ToggleButton>
      <ToggleButton value="light" aria-label="Light" title="Light">
        <LightModeOutlined fontSize="small" />
      </ToggleButton>
      <ToggleButton value="dark" aria-label="Dark" title="Dark">
        <DarkModeOutlined fontSize="small" />
      </ToggleButton>
    </ToggleButtonGroup>
  );
}
