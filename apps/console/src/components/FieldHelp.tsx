"use client";

import { useId, useRef, useState, type ReactNode } from "react";
import Box from "@mui/material/Box";
import ClickAwayListener from "@mui/material/ClickAwayListener";
import IconButton from "@mui/material/IconButton";
import Paper from "@mui/material/Paper";
import Popper from "@mui/material/Popper";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import HelpOutline from "@mui/icons-material/HelpOutlineOutlined";
import { HELP, type HelpTopic } from "@/docs/help";
import { docHref } from "./Docs";
import { A } from "./ui";

type Help = { label: string; description?: string; topic?: HelpTopic; configPath?: string };

/** A help popup with a normal tab stop for its documentation link. */
export function FieldHelp({ label, description, topic, configPath }: Help) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  if (!description && !topic && !configPath) return null;
  const guide = topic ? HELP[topic] : undefined;
  const [slug, section] = guide?.target.split("#") ?? [];
  return (
    <ClickAwayListener onClickAway={() => setOpen(false)}>
      <Box
        component="span"
        sx={{ display: "inline-flex", verticalAlign: "middle" }}
        onPointerEnter={(e) => { if (e.pointerType === "mouse") setOpen(true); }}
        onPointerLeave={(e) => {
          if (e.pointerType === "mouse" && !e.currentTarget.contains(document.activeElement)) setOpen(false);
        }}
        onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false); }}
        onKeyDown={(e) => {
          if (e.key !== "Escape" || !open) return;
          e.stopPropagation();
          button.current?.focus();
          setOpen(false);
        }}
      >
        <IconButton
          ref={button}
          type="button"
          size="small"
          aria-label={`Help for ${label}`}
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          aria-describedby={open && description ? `${id}-description` : undefined}
          onFocus={() => setOpen(true)}
          onClick={() => setOpen(true)}
          sx={{ color: "text.secondary" }}
        >
          <HelpOutline fontSize="small" />
        </IconButton>
        <Popper open={open} anchorEl={button.current} placement="bottom-end" disablePortal sx={{ zIndex: "tooltip" }}>
          <Paper id={id} role="group" aria-label={`${label} help`} elevation={6}
            sx={{ p: 1.5, width: "min(20rem, calc(100vw - 24px))", overflowWrap: "anywhere" }}>
            {description ? <Typography id={`${id}-description`} variant="body2">{description}</Typography> : null}
            {configPath ? (
              <Typography variant="body2" color="text.secondary" sx={{ mt: description ? 1 : 0 }}>
                YAML field <code>{configPath}</code>
              </Typography>
            ) : null}
            {guide ? (
              <Typography variant="body2" sx={{ mt: description || configPath ? 1 : 0 }}>
                <A href={docHref(null, slug, section)} target="_blank" rel="noopener noreferrer">{guide.label}</A>
              </Typography>
            ) : null}
          </Paper>
        </Popper>
      </Box>
    </ClickAwayListener>
  );
}

export function FieldHelpRow({ children, ...help }: Help & { children: ReactNode }) {
  if (!help.description && !help.topic && !help.configPath) return children;
  return (
    <Stack direction="row" spacing={0.5} sx={{ alignItems: "flex-start" }}>
      <Box sx={{ flex: 1, minWidth: 0 }}>{children}</Box>
      <Box sx={{ pt: 1.25 }}><FieldHelp {...help} /></Box>
    </Stack>
  );
}
