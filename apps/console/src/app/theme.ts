"use client";

import { createTheme } from "@mui/material/styles";

const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace';

/** Material blue: the primary of the light scheme, and its lighter tint on dark surfaces. */
export const BLUE = { main: "#1976d2", light: "#42a5f5", dark: "#1565c0", tint: "#90caf9" };

/** The console's MUI theme: the standard Material look, with a Material blue primary, white
 * surfaces on a light grey page, and a blue app bar. Light and dark are both CSS-variable
 * schemes: the `light`/`dark` class on <html> picks one, and `InitColorSchemeScript` sets it
 * before the first paint from the saved choice or the system setting. No web font: the page's
 * policy allows fonts only from its own origin, so the console uses the system stack, with
 * Roboto first where it is installed. */
const theme = createTheme({
  cssVariables: { colorSchemeSelector: "class" },
  colorSchemes: {
    light: {
      palette: {
        primary: { main: BLUE.main, light: BLUE.light, dark: BLUE.dark },
        secondary: { main: "#9c27b0" },
        background: { default: "#f4f6f8", paper: "#ffffff" },
        divider: "rgba(0, 0, 0, 0.12)",
      },
    },
    dark: {
      palette: {
        primary: { main: BLUE.tint, light: "#e3f2fd", dark: BLUE.light },
        secondary: { main: "#ce93d8" },
        background: { default: "#121212", paper: "#1e1e1e" },
      },
    },
  },
  shape: { borderRadius: 8 },
  typography: {
    fontFamily: 'Roboto, ui-sans-serif, system-ui, -apple-system, "Segoe UI", "Helvetica Neue", Arial, sans-serif',
    fontSize: 14,
    h1: { fontSize: "1.5rem", fontWeight: 500, lineHeight: 1.3 },
    h2: { fontSize: "1.125rem", fontWeight: 500, lineHeight: 1.4 },
    h3: { fontSize: "1rem", fontWeight: 500, lineHeight: 1.4 },
    button: { fontWeight: 500, letterSpacing: "0.02em" },
  },
  components: {
    MuiCssBaseline: {
      styleOverrides: {
        // Keep the selected light palette when the browser offers automatic page darkening.
        ":root.light": { colorScheme: "light only" },
        code: { fontFamily: MONO, fontSize: "0.85em" },
        pre: { fontFamily: MONO },
      },
    },
    MuiPaper: {
      defaultProps: { elevation: 1 },
      styleOverrides: { rounded: { borderRadius: 10 } },
    },
    MuiAppBar: {
      defaultProps: { elevation: 2, color: "primary" },
      styleOverrides: {
        // The dark scheme keeps a blue bar too, a shade deeper than the light one.
        colorPrimary: ({ theme }) => ({
          ...theme.applyStyles("dark", { backgroundColor: "#0d47a1", color: "#ffffff" }),
        }),
      },
    },
    MuiDrawer: {
      styleOverrides: { paper: { borderRight: "1px solid var(--mui-palette-divider)" } },
    },
    MuiButton: {
      defaultProps: { size: "small" },
      styleOverrides: { root: { borderRadius: 6, textTransform: "none" } },
    },
    MuiTextField: { defaultProps: { size: "small", fullWidth: true, margin: "dense" } },
    MuiInputLabel: {
      styleOverrides: { outlined: { transition: "none" } },
    },
    MuiOutlinedInput: {
      // Keep the floating label and its gap in sync on focus and blur.
      styleOverrides: { notchedOutline: { "& > legend": { transition: "none" } } },
    },
    MuiTable: { defaultProps: { size: "small" } },
    MuiTableCell: {
      styleOverrides: {
        root: { verticalAlign: "top" },
        head: ({ theme }) => ({
          color: theme.vars.palette.text.secondary,
          fontWeight: 600,
          // Column headings, not the row headings of a key-value table.
          ".MuiTableHead-root &": {
            fontSize: "0.75rem",
            textTransform: "uppercase",
            letterSpacing: "0.04em",
            backgroundColor: theme.vars.palette.action.hover,
          },
        }),
      },
    },
    MuiTableRow: {
      styleOverrides: {
        root: ({ theme }) => ({ "&:last-child td": { borderBottom: 0 }, "tbody &:hover": { backgroundColor: theme.vars.palette.action.hover } }),
      },
    },
    MuiChip: {
      defaultProps: { size: "small" },
      styleOverrides: { root: { fontWeight: 500 }, icon: { marginLeft: 6 } },
    },
    MuiAlert: { styleOverrides: { root: { margin: "8px 0" } } },
    MuiLink: { defaultProps: { underline: "hover" } },
    MuiListItemButton: {
      styleOverrides: {
        root: ({ theme }) => ({
          "&.Mui-selected": {
            color: theme.vars.palette.primary.main,
            backgroundColor: `rgba(${theme.vars.palette.primary.mainChannel} / 0.12)`,
            "& .MuiListItemIcon-root": { color: theme.vars.palette.primary.main },
            "& .MuiListItemText-primary": { fontWeight: 600 },
          },
          "&.Mui-selected:hover": { backgroundColor: `rgba(${theme.vars.palette.primary.mainChannel} / 0.18)` },
        }),
      },
    },
    MuiTab: { styleOverrides: { root: { textTransform: "none", fontWeight: 500, minHeight: 44 } } },
    MuiTabs: { styleOverrides: { root: { minHeight: 44 } } },
    MuiTooltip: { defaultProps: { arrow: true } },
  },
});

export const monospace = MONO;
export default theme;
