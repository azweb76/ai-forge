"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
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
import LightModeOutlined from "@mui/icons-material/LightModeOutlined";
import type { Schemas } from "@/api/client";
import { monospace } from "@/app/theme";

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
};

/** A run, session, visit or delivery status as a chip. */
export function Status({ value }: { value: string }) {
  return <Chip component="span" label={value} color={STATUS_COLOR[value] ?? "default"} sx={{ verticalAlign: "middle" }} />;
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
export function ColorSchemeToggle() {
  const { mode, setMode } = useColorScheme();
  if (!mode) return null;
  return (
    <ToggleButtonGroup
      size="small"
      exclusive
      value={mode}
      aria-label="Color scheme"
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
