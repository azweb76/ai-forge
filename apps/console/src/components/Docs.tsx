"use client";

import { Fragment, createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { marked, type Token, type Tokens } from "marked";
import Alert from "@mui/material/Alert";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Divider from "@mui/material/Divider";
import Drawer from "@mui/material/Drawer";
import IconButton from "@mui/material/IconButton";
import Link from "@mui/material/Link";
import List from "@mui/material/List";
import ListItemButton from "@mui/material/ListItemButton";
import ListItemText from "@mui/material/ListItemText";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import TextField from "@mui/material/TextField";
import InputAdornment from "@mui/material/InputAdornment";
import ListSubheader from "@mui/material/ListSubheader";
import { useColorScheme } from "@mui/material/styles";
import Close from "@mui/icons-material/Close";
import SearchIcon from "@mui/icons-material/Search";
import ArrowForward from "@mui/icons-material/ArrowForward";
import ContentCopy from "@mui/icons-material/ContentCopy";
import HelpOutline from "@mui/icons-material/HelpOutlineOutlined";
import { GUIDES, type Guide } from "@/docs/guides.generated";
import { HELP, type HelpTopic } from "@/docs/help";
import { DataTable, Hint, Panel, Pre, at, PageTitle } from "./ui";
import ArrowBack from "@mui/icons-material/ArrowBack";
import MenuBookOutlined from "@mui/icons-material/MenuBookOutlined";

/** The console link to a guide, or to one section of it. Docs are a forge-wide page, `#/docs`;
 * `factory` is kept so links can say where they were opened from, and is not part of the link. */
export function docHref(_factory: string | null, slug: string, section?: string): string {
  const path = slug ? `/docs/${slug}${section ? `/${section}` : ""}` : "/docs";
  return `#${path}`;
}

/** The factory in view, which App provides, so that help panels link to the guides under it. */
export const DocsFactory = createContext<string | null>(null);

/** The anchor GitHub gives a heading. Matches scripts/gen-docs.mjs. */
function slugify(text: string): string {
  return text
    .replace(/`/g, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/g, "-");
}

/** Each heading token's anchor, with GitHub's suffixes for repeats. */
function headingAnchors(tokens: Token[]): Map<Token, string> {
  const seen = new Map<string, number>();
  const out = new Map<Token, string>();
  for (const t of tokens) {
    if (t.type !== "heading") continue;
    const base = slugify((t as Tokens.Heading).text);
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    out.set(t, n ? `${base}-${n}` : base);
  }
  return out;
}

const lexed = new Map<string, Token[]>();
function tokensOf(guide: Guide): Token[] {
  let t = lexed.get(guide.slug);
  if (!t) {
    t = marked.lexer(guide.body);
    lexed.set(guide.slug, t);
  }
  return t;
}

/** The tokens from the heading `anchor` up to the next heading of the same or a higher level. */
function sectionTokens(tokens: Token[], anchor: string): Token[] {
  const anchors = headingAnchors(tokens);
  const start = tokens.findIndex((t) => anchors.get(t) === anchor);
  if (start < 0) return tokens;
  const depth = (tokens[start] as Tokens.Heading).depth;
  let end = start + 1;
  while (end < tokens.length && !(tokens[end].type === "heading" && (tokens[end] as Tokens.Heading).depth <= depth)) end++;
  return tokens.slice(start, end);
}

type Ctx = { factory: string | null; slug: string; anchors: Map<Token, string>; idPrefix: string; onNavigate?: () => void };

/** A link in a guide: another guide (`repositories.md#private-repositories`) or a section of this
 * one opens in the console; anything else opens in a new tab. */
function DocLink({ href, children, ctx }: { href: string; children: ReactNode; ctx: Ctx }) {
  if (/^[a-z]+:/i.test(href)) {
    return (
      <Link href={href} target="_blank" rel="noreferrer">
        {children}
      </Link>
    );
  }
  const [path, anchor] = href.split("#");
  const slug = path ? path.replace(/^\.\//, "").replace(/\.md$/, "") : ctx.slug;
  return (
    <Link href={docHref(ctx.factory, slug, anchor)} onClick={ctx.onNavigate}>
      {children}
    </Link>
  );
}

function Inline({ tokens, ctx }: { tokens?: Token[]; ctx: Ctx }) {
  if (!tokens) return null;
  return (
    <>
      {tokens.map((t, i) => {
        switch (t.type) {
          case "strong":
            return (
              <strong key={i}>
                <Inline tokens={(t as Tokens.Strong).tokens} ctx={ctx} />
              </strong>
            );
          case "em":
            return (
              <em key={i}>
                <Inline tokens={(t as Tokens.Em).tokens} ctx={ctx} />
              </em>
            );
          case "del":
            return (
              <del key={i}>
                <Inline tokens={(t as Tokens.Del).tokens} ctx={ctx} />
              </del>
            );
          case "codespan":
            return <code key={i}>{(t as Tokens.Codespan).text}</code>;
          case "br":
            return <br key={i} />;
          case "link": {
            const l = t as Tokens.Link;
            return (
              <DocLink key={i} href={l.href} ctx={ctx}>
                <Inline tokens={l.tokens} ctx={ctx} />
              </DocLink>
            );
          }
          case "text": {
            const x = t as Tokens.Text;
            return x.tokens ? <Inline key={i} tokens={x.tokens} ctx={ctx} /> : <Fragment key={i}>{decode(x.text)}</Fragment>;
          }
          case "escape":
            return <Fragment key={i}>{(t as Tokens.Escape).text}</Fragment>;
          case "image":
            return <Fragment key={i}>{(t as Tokens.Image).text}</Fragment>;
          default:
            return <Fragment key={i}>{"raw" in t ? decode(t.raw) : null}</Fragment>;
        }
      })}
    </>
  );
}

/** marked escapes `&`, `<`, `>` and quotes in text; React escapes them again, so undo marked's. */
function decode(s: string): string {
  return s.replace(/&(amp|lt|gt|quot|#39);/g, (_, e: string) => ({ amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" })[e] ?? _);
}

function CodeBlock({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <Box sx={{ position: "relative", mb: 1.5 }}>
      <Pre style={{ margin: 0, paddingRight: "2.5rem" }}>
        <code>{text}</code>
      </Pre>
      <IconButton
        size="small"
        aria-label={copied ? "Copied" : "Copy"}
        title={copied ? "Copied" : "Copy"}
        sx={{ position: "absolute", top: 4, right: 4 }}
        onClick={() => {
          void navigator.clipboard?.writeText(text).then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          });
        }}
      >
        <ContentCopy fontSize="inherit" />
      </IconButton>
    </Box>
  );
}

/** Mermaid loads only when a page shows a diagram, and renders one diagram at a time, because
 * `initialize` sets the theme for every diagram that follows it. */
let mermaidModule: Promise<typeof import("mermaid").default> | null = null;
let renderQueue: Promise<unknown> = Promise.resolve();
let diagramSeq = 0;

function renderDiagram(source: string, dark: boolean): Promise<string> {
  mermaidModule ??= import("mermaid").then((m) => m.default);
  const next = renderQueue.then(async () => {
    const mermaid = await mermaidModule!;
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme: dark ? "dark" : "default",
      fontFamily: 'Roboto, ui-sans-serif, system-ui, -apple-system, "Segoe UI", "Helvetica Neue", Arial, sans-serif',
      flowchart: { curve: "basis" },
    });
    const { svg } = await mermaid.render(`forge-diagram-${++diagramSeq}`, source);
    return svg;
  });
  renderQueue = next.catch(() => undefined);
  return next;
}

/** A ```mermaid block in a guide: the drawing, in the console's light or dark scheme, with its
 * source a click away. GitHub draws the same block. */
function Diagram({ source }: { source: string }) {
  const { mode, systemMode } = useColorScheme();
  const dark = (mode === "system" ? systemMode : mode) === "dark";
  const [svg, setSvg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showSource, setShowSource] = useState(false);
  useEffect(() => {
    let live = true;
    renderDiagram(source, dark).then(
      (out) => {
        if (live) {
          setSvg(out);
          setError(null);
        }
      },
      (e: unknown) => {
        if (live) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      live = false;
    };
  }, [source, dark]);
  if (error) {
    return (
      <Box sx={{ mb: 1.5 }}>
        <Alert severity="warning" sx={{ mb: 1 }}>
          This diagram could not be drawn: {error}
        </Alert>
        <CodeBlock text={source} />
      </Box>
    );
  }
  return (
    <Box component="figure" role="group" aria-label="Diagram" sx={{ m: 0, mb: 1.5 }}>
      <Box
        data-diagram={svg ? "ready" : "loading"}
        sx={{
          border: 1,
          borderColor: "divider",
          borderRadius: 1,
          p: 2,
          overflowX: "auto",
          textAlign: "center",
          minHeight: 64,
          // Tall drawings, such as a blueprint top to bottom, stay within one screen.
          "& svg": { maxWidth: "100%", height: "auto", maxHeight: 600 },
        }}
        // Mermaid's own output, sanitized by it (securityLevel strict), from a guide in this repository.
        dangerouslySetInnerHTML={svg ? { __html: svg } : undefined}
      >
        {svg ? undefined : (
          <Typography variant="body2" color="text.secondary">
            Drawing the diagram...
          </Typography>
        )}
      </Box>
      <Box component="figcaption" sx={{ textAlign: "right" }}>
        <Button size="small" onClick={() => setShowSource((v) => !v)} aria-expanded={showSource}>
          {showSource ? "Hide the diagram's source" : "Show the diagram's source"}
        </Button>
      </Box>
      {showSource ? <CodeBlock text={source} /> : null}
    </Box>
  );
}

/** A quote that starts "Planned" marks work a later phase adds; "Not designed" marks work no phase
 * covers yet. Both stand out from the text around them. */
function Callout({ token, ctx }: { token: Tokens.Blockquote; ctx: Ctx }) {
  const lead = token.text.replace(/^\W+/, "");
  const severity = lead.startsWith("Not designed") ? "warning" : "info";
  return (
    <Alert severity={severity} sx={{ mb: 1.5, "& .MuiAlert-message > :last-child": { mb: 0 } }}>
      <Blocks tokens={token.tokens} ctx={ctx} />
    </Alert>
  );
}

function Blocks({ tokens, ctx }: { tokens: Token[]; ctx: Ctx }) {
  return (
    <>
      {tokens.map((t, i) => {
        switch (t.type) {
          case "heading": {
            const h = t as Tokens.Heading;
            const variant = h.depth === 1 ? "h1" : h.depth === 2 ? "h2" : "h3";
            return (
              <Typography
                key={i}
                id={`${ctx.idPrefix}${ctx.anchors.get(t) ?? ""}`}
                variant={variant}
                component={`h${Math.min(h.depth, 6)}` as "h1"}
                sx={{ mt: h.depth === 1 ? 0 : 3, mb: 1, scrollMarginTop: "8rem" }}
              >
                <Inline tokens={h.tokens} ctx={ctx} />
              </Typography>
            );
          }
          case "paragraph":
            return (
              <Typography key={i} variant="body1" sx={{ mb: 1.5 }}>
                <Inline tokens={(t as Tokens.Paragraph).tokens} ctx={ctx} />
              </Typography>
            );
          case "text": {
            const x = t as Tokens.Text;
            return <Inline key={i} tokens={x.tokens ?? [{ type: "text", raw: x.raw, text: x.text }]} ctx={ctx} />;
          }
          case "code": {
            const c = t as Tokens.Code;
            return c.lang === "mermaid" ? <Diagram key={i} source={c.text} /> : <CodeBlock key={i} text={c.text} />;
          }
          case "blockquote":
            return <Callout key={i} token={t as Tokens.Blockquote} ctx={ctx} />;
          case "list": {
            const l = t as Tokens.List;
            return (
              <Box key={i} component={l.ordered ? "ol" : "ul"} start={l.ordered && l.start !== "" ? l.start : undefined} sx={{ pl: 3, mt: 0, mb: 1.5 }}>
                {l.items.map((item, j) => (
                  <Typography key={j} component="li" variant="body1" sx={{ mb: 0.5, "& > p:last-child": { mb: 0 } }}>
                    <Blocks tokens={item.tokens} ctx={ctx} />
                  </Typography>
                ))}
              </Box>
            );
          }
          case "table": {
            const tb = t as Tokens.Table;
            return (
              <Box key={i} sx={{ mb: 1.5 }}>
                <DataTable label="Table">
                  <TableHead>
                    <TableRow>
                      {tb.header.map((c, j) => (
                        <TableCell key={j}>
                          <Inline tokens={c.tokens} ctx={ctx} />
                        </TableCell>
                      ))}
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {tb.rows.map((row, j) => (
                      <TableRow key={j}>
                        {row.map((c, k) => (
                          <TableCell key={k}>
                            <Inline tokens={c.tokens} ctx={ctx} />
                          </TableCell>
                        ))}
                      </TableRow>
                    ))}
                  </TableBody>
                </DataTable>
              </Box>
            );
          }
          case "hr":
            return <Divider key={i} sx={{ my: 2 }} />;
          case "space":
            return null;
          default:
            return "raw" in t && t.raw.trim() ? (
              <Typography key={i} variant="body1" sx={{ mb: 1.5 }}>
                {t.raw}
              </Typography>
            ) : null;
        }
      })}
    </>
  );
}

function Markdown({
  guide,
  tokens,
  factory,
  idPrefix = "",
  onNavigate,
}: {
  guide: Guide;
  tokens?: Token[];
  factory: string | null;
  idPrefix?: string;
  onNavigate?: () => void;
}) {
  const all = tokensOf(guide);
  const ctx: Ctx = { factory, slug: guide.slug, anchors: headingAnchors(all), idPrefix, onNavigate };
  return <Blocks tokens={tokens ?? all} ctx={ctx} />;
}

/** The guides' groups, in the order their first guide comes. */
function groups(): [string, Guide[]][] {
  const out = new Map<string, Guide[]>();
  for (const g of GUIDES) out.set(g.group, [...(out.get(g.group) ?? []), g]);
  return [...out];
}

/** One heading of a guide and the plain text under it, up to the next heading. */
type Section = { guide: Guide; anchor: string; heading: string; depth: number; text: string };

let allSections: Section[] | null = null;
function sections(): Section[] {
  if (allSections) return allSections;
  const out: Section[] = [];
  for (const guide of GUIDES) {
    const tokens = tokensOf(guide);
    const anchors = headingAnchors(tokens);
    let cur: Section | null = null;
    for (const t of tokens) {
      if (t.type === "heading") {
        const h = t as Tokens.Heading;
        cur = { guide, anchor: anchors.get(t) ?? "", heading: h.text.replace(/`/g, ""), depth: h.depth, text: "" };
        out.push(cur);
      } else if (cur && t.type !== "code") {
        cur.text += " " + t.raw.replace(/\]\([^)]*\)|[`*_>|#\[\]]/g, " ");
      }
    }
  }
  allSections = out.map((x) => ({ ...x, text: x.text.replace(/\s+/g, " ").trim() }));
  return allSections;
}

/** Sections whose heading or text holds every word of the query, headings first. */
function search(query: string): { section: Section; snippet: string }[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const hits: { section: Section; snippet: string; rank: number }[] = [];
  for (const section of sections()) {
    const head = section.heading.toLowerCase();
    const body = section.text.toLowerCase();
    if (!words.every((w) => head.includes(w) || body.includes(w))) continue;
    const at = body.indexOf(words[0]);
    const from = Math.max(0, at - 60);
    const snippet = at < 0 ? section.text.slice(0, 160) : (from ? "..." : "") + section.text.slice(from, at + 120) + "...";
    hits.push({ section, snippet, rank: words.filter((w) => head.includes(w)).length });
  }
  return hits.sort((a, b) => b.rank - a.rank).slice(0, 25);
}

function DocsSearch({ factory }: { factory: string | null }) {
  const [q, setQ] = useState("");
  const results = useMemo(() => search(q), [q]);
  return (
    <Box sx={{ mb: 2 }}>
      <TextField
        fullWidth
        size="small"
        placeholder="Search the guides, such as fork, gate or secrets"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        slotProps={{
          htmlInput: { "aria-label": "Search the guides", spellCheck: false },
          input: {
            startAdornment: (
              <InputAdornment position="start">
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          },
        }}
      />
      {q.trim() ? (
        <Panel label="Search results" sx={{ mt: 1.5 }}>
          {results.length ? (
            <List dense disablePadding>
              {results.map(({ section, snippet }) => (
                <ListItemButton
                  key={`${section.guide.slug}#${section.anchor}`}
                  component="a"
                  href={docHref(factory, section.guide.slug, section.depth === 1 ? undefined : section.anchor)}
                  sx={{ borderRadius: 1, alignItems: "flex-start" }}
                >
                  <ListItemText
                    primary={section.depth === 1 ? section.guide.title : `${section.guide.title} › ${section.heading}`}
                    secondary={snippet}
                  />
                </ListItemButton>
              ))}
            </List>
          ) : (
            <Typography color="text.secondary" variant="body2">
              No guide mentions {q.trim()}.
            </Typography>
          )}
        </Panel>
      ) : null}
    </Box>
  );
}

/** `#/docs`: the guides, or one guide scrolled to a section. */
export default function Docs({ factory, slug, section }: { factory: string | null; slug?: string; section?: string }) {
  const guide = slug ? GUIDES.find((g) => g.slug === slug) : undefined;
  useEffect(() => {
    if (!guide) return;
    const el = section ? document.getElementById(section) : null;
    if (el) el.scrollIntoView({ block: "start" });
    else window.scrollTo({ top: 0 });
  }, [guide, section]);

  if (!guide) {
    return (
      <>
        <PageTitle>Docs</PageTitle>
        <Hint>
          How Forge works, how to build a feature in any repository from the request to the pull request, and how to set up and
          run a forge. The same guides are in <code>docs/guides</code> in the repository.
        </Hint>
        {slug ? (
          <Alert severity="error" role="alert">
            There is no guide {slug}.
          </Alert>
        ) : null}
        <DocsSearch factory={factory} />
        {groups().map(([group, guides]) => (
          <Box key={group} component="section" aria-label={group} sx={{ mb: 3 }}>
            <Typography variant="overline" component="h2" color="text.secondary" sx={{ display: "block", mb: 1 }}>
              {group}
            </Typography>
            <Box sx={{ display: "grid", gap: 2, gridTemplateColumns: { xs: "1fr", md: "1fr 1fr" } }}>
              {guides.map((g) => (
                <Panel key={g.slug} label={g.title} sx={{ mb: 0 }}>
                  <Typography variant="h2" component="h3" gutterBottom>
                    <Link href={docHref(factory, g.slug)}>{g.title}</Link>
                  </Typography>
                  <Typography color="text.secondary" variant="body2">
                    {g.summary}
                  </Typography>
                </Panel>
              ))}
            </Box>
          </Box>
        ))}
      </>
    );
  }
  const index = GUIDES.indexOf(guide);
  const prev = GUIDES[index - 1];
  const next = GUIDES[index + 1];
  const outline = sections().filter((x) => x.guide === guide && x.depth === 2);
  return (
    <Stack direction={{ xs: "column", md: "row" }} spacing={2} sx={{ alignItems: "flex-start" }}>
      <Box
        component="nav"
        aria-label="Guides"
        sx={{
          width: { md: 250 },
          flexShrink: 0,
          position: { md: "sticky" },
          top: { md: 112 },
          maxHeight: { md: "calc(100vh - 128px)" },
          overflowY: { md: "auto" },
        }}
      >
        <Button startIcon={<ArrowBack />} href={docHref(factory, "")} size="small" sx={{ mb: 1 }}>
          All guides
        </Button>
        <List dense disablePadding>
          {groups().map(([group, guides]) => (
            <Fragment key={group}>
              <ListSubheader disableSticky sx={{ lineHeight: 2.5, bgcolor: "transparent" }}>
                {group}
              </ListSubheader>
              {guides.map((g) => (
                <ListItemButton
                  key={g.slug}
                  component="a"
                  href={docHref(factory, g.slug)}
                  selected={g.slug === guide.slug}
                  aria-current={g.slug === guide.slug ? "page" : undefined}
                  sx={{ borderRadius: 1 }}
                >
                  <ListItemText primary={g.title} />
                </ListItemButton>
              ))}
            </Fragment>
          ))}
        </List>
      </Box>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Panel label={guide.title} sx={{ p: { xs: 2, sm: 3 } }}>
          {outline.length > 2 ? (
            <Box component="nav" aria-label="On this page" sx={{ mb: 2, pl: 2, borderLeft: 2, borderColor: "primary.main" }}>
              <Typography variant="overline" color="text.secondary">
                On this page
              </Typography>
              <Box component="ul" sx={{ m: 0, pl: 2, columns: { sm: 2 }, columnGap: 4 }}>
                {outline.map((x) => (
                  <Typography key={x.anchor} component="li" variant="body2" sx={{ breakInside: "avoid" }}>
                    <Link href={docHref(factory, guide.slug, x.anchor)}>{x.heading}</Link>
                  </Typography>
                ))}
              </Box>
            </Box>
          ) : null}
          <Box component="article">
            <Markdown guide={guide} factory={factory} />
          </Box>
        </Panel>
        <Stack direction="row" sx={{ justifyContent: "space-between", gap: 2 }}>
          {prev ? (
            <Button startIcon={<ArrowBack />} href={docHref(factory, prev.slug)} sx={{ textTransform: "none" }}>
              Previous: {prev.title}
            </Button>
          ) : (
            <span />
          )}
          {next ? (
            <Button endIcon={<ArrowForward />} href={docHref(factory, next.slug)} sx={{ textTransform: "none" }}>
              Next: {next.title}
            </Button>
          ) : null}
        </Stack>
      </Box>
    </Stack>
  );
}

/** A section heading with its help button beside it, outside the heading so that the heading's
 * accessible name stays its own text. */
export function HelpHeading({ variant, topic, children }: { variant: "h1" | "h2"; topic: HelpTopic; children: ReactNode }) {
  if (variant === "h1") return <PageTitle after={<HelpLink topic={topic} />}>{children}</PageTitle>;
  return (
    <Stack direction="row" sx={{ alignItems: "center", gap: 0.5, mb: 1 }}>
      <Typography variant={variant}>{children}</Typography>
      <HelpLink topic={topic} />
    </Stack>
  );
}

/** A help button beside a heading. It opens the guide section that the topic names in a side
 * panel, with a link to the whole guide. Topics and their sections are in `docs/help.ts`. */
export function HelpLink({ topic }: { topic: HelpTopic }) {
  const [open, setOpen] = useState(false);
  const { target, label } = HELP[topic];
  const [slug, section] = target.split("#");
  const guide = GUIDES.find((g) => g.slug === slug)!;
  const tokens = useMemo(() => (section ? sectionTokens(tokensOf(guide), section) : tokensOf(guide)), [guide, section]);
  const factory = useContext(DocsFactory);
  return (
    <>
      <IconButton
        size="small"
        aria-label={`Help: ${label}`}
        title={label}
        onClick={() => setOpen(true)}
        sx={{ ml: 0.5, verticalAlign: "middle", color: "text.secondary" }}
      >
        <HelpOutline fontSize="small" />
      </IconButton>
      <Drawer
        anchor="right"
        open={open}
        onClose={() => setOpen(false)}
        slotProps={{ paper: { sx: { width: { xs: "100%", sm: 560 }, p: 3 }, "aria-label": label } as object }}
      >
        <Stack direction="row" sx={{ alignItems: "center", mb: 1 }}>
          <Typography variant="overline" color="text.secondary" sx={{ flex: 1 }}>
            {guide.title}
          </Typography>
          <IconButton aria-label="Close help" onClick={() => setOpen(false)}>
            <Close />
          </IconButton>
        </Stack>
        <Box component="article">
          <Markdown guide={guide} tokens={tokens} factory={factory} idPrefix="help-" onNavigate={() => setOpen(false)} />
        </Box>
        <Divider sx={{ my: 2 }} />
        <Button startIcon={<MenuBookOutlined />} variant="outlined" href={docHref(factory, slug, section)} onClick={() => setOpen(false)}>
          Open the full guide
        </Button>
      </Drawer>
    </>
  );
}
