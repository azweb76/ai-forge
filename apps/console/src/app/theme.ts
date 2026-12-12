"use client";

import { createTheme } from "@mui/material/styles";

const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace';

/** The console's MUI theme. Light and dark are both CSS-variable schemes: the `light`/`dark`
 * class on <html> picks one, and `InitColorSchemeScript` sets it before the first paint from the
 * saved choice or the system setting. No web font: the page's policy allows fonts only from its
 * own origin, so the console uses the system stack. */
const theme = createTheme({
  cssVariables: { colorSchemeSelector: "class" },
  colorSchemes: {
    light: {
      palette: {
        primary: { main: "#2f5bd3" },
        background: { default: "#f6f7f9", paper: "#ffffff" },
        divider: "#dcdce2",
      },
    },
    dark: {
      palette: {
        primary: { main: "#7c9cff" },
        background: { default: "#121214", paper: "#1b1b1f" },
        divider: "#33333a",
      },
    },
  },
  shape: { borderRadius: 8 },
  typography: {
    fontFamily: 'ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif',
    fontSize: 14,
    h1: { fontSize: "1.5rem", fontWeight: 600, lineHeight: 1.3 },
    h2: { fontSize: "1.125rem", fontWeight: 600, lineHeight: 1.4 },
    h3: { fontSize: "1rem", fontWeight: 600, lineHeight: 1.4 },
    button: { textTransform: "none", fontWeight: 500 },
  },
  components: {
    MuiCssBaseline: {
      styleOverrides: {
        code: { fontFamily: MONO, fontSize: "0.85em" },
        pre: { fontFamily: MONO },
      },
    },
    MuiPaper: { defaultProps: { variant: "outlined" } },
    MuiAppBar: { defaultProps: { elevation: 0, color: "inherit" } },
    MuiButton: { defaultProps: { disableElevation: true, size: "small" } },
    MuiTextField: { defaultProps: { size: "small", fullWidth: true, margin: "dense" } },
    MuiTable: { defaultProps: { size: "small" } },
    MuiTableCell: {
      styleOverrides: {
        root: { verticalAlign: "top" },
        head: ({ theme }) => ({ color: theme.vars.palette.text.secondary, fontWeight: 600 }),
      },
    },
    MuiChip: { defaultProps: { size: "small", variant: "outlined" } },
    MuiAlert: { defaultProps: { variant: "outlined" }, styleOverrides: { root: { margin: "8px 0" } } },
    MuiLink: { defaultProps: { underline: "hover" } },
  },
});

export const monospace = MONO;
export default theme;
