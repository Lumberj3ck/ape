// The editor's Markdown language. It gives every token the space-separated class names that
// plugins look for, and adds front matter, wiki links, tags, math, comments and highlights
// to CodeMirror 5's Markdown mode. Classes starting with `line-` apply to the whole line.
import CodeMirror from "codemirror5/lib/codemirror.js";
import "codemirror5/mode/markdown/markdown.js";

const SPECIAL = /\\.|(`+)(?!`).*?[^`]\1(?!`)|(!?)\[\[([^[\]]+?)\]\]|%%|\$\$|\$(?=[^\s$])(?:\\.|[^$\\])*?[^\s\\$]\$(?!\d)|\$(?=[^\s$])[^$\\]\$(?!\d)|==|\[\^[^\]\s]+\]|(?<=^|\s)#[^\s#!-,.:-@[-^`{-~]*[^\s\d#!-,.:-@[-^`{-~][^\s#!-,.:-@[-^`{-~]*|(?<=\s)\^[\w-]+\s*$/gu;

/** Places in a line that ordinary Markdown does not know, as [from, to, classes]. */
function specials(text, state) {
  const parts = [], hidden = [];
  let highlight = null, start = 0;
  const add = (from, to, style) => { if (to > from) parts.push([from, to, style]); };
  for (const [flag, mark, open, inside, close] of [["comment", "%%", "", "comment", ""], ["math", "$$", "formatting formatting-math formatting-math-end keyword math math-", "math", ""]]) {
    if (!state[flag]) continue;
    const end = text.indexOf(mark), to = end < 0 ? text.length : end;
    add(0, to, inside);
    if (end >= 0) { add(end, end + 2, open || "comment formatting"); state[flag] = false; }
    start = end < 0 ? text.length : end + 2;
    hidden.push([0, start]);
  }
  SPECIAL.lastIndex = start;
  for (let m; (m = SPECIAL.exec(text)); ) {
    const [all] = m, at = m.index, end = at + all.length;
    if (all[0] === "\\" || all[0] === "`") continue;
    if (m[3] !== undefined) {
      const embed = m[2] ? "hmd-embed " : "", open = at + m[2].length + 2, pipe = m[3].indexOf("|"), link = `${embed}hmd-internal-link`;
      add(at, open, `${embed}formatting-link formatting-link-start`);
      add(open, pipe < 0 ? end - 2 : open + pipe, link + (pipe < 0 ? "" : " link-has-alias"));
      if (pipe >= 0) { add(open + pipe, open + pipe + 1, `${link} link-alias-pipe`); add(open + pipe + 1, end - 2, `${link} link-alias`); }
      add(end - 2, end, `${embed}formatting-link formatting-link-end`);
    } else if (all === "%%") {
      const close = text.indexOf("%%", end);
      add(at, end, "comment formatting");
      add(end, close < 0 ? text.length : close, "comment");
      if (close >= 0) add(close, close + 2, "comment formatting"); else state.comment = true;
      const to = close < 0 ? text.length : close + 2;
      hidden.push([at, to]);
      SPECIAL.lastIndex = to;
      continue;
    } else if (all === "$$") {
      const close = text.indexOf("$$", end), block = close < 0 || !text.slice(0, at).trim();
      add(at, end, `formatting formatting-math formatting-math-begin keyword math${block ? " math-block" : ""}`);
      add(end, close < 0 ? text.length : close, "math");
      if (close >= 0) add(close, close + 2, "formatting formatting-math formatting-math-end keyword math math-"); else state.math = true;
      const to = close < 0 ? text.length : close + 2;
      hidden.push([at, to]);
      SPECIAL.lastIndex = to;
      continue;
    } else if (all[0] === "$") {
      add(at, at + 1, "formatting formatting-math formatting-math-begin keyword math");
      add(at + 1, end - 1, "math");
      add(end - 1, end, "formatting formatting-math formatting-math-end keyword math math-");
    } else if (all === "==") {
      if (highlight === null) highlight = at;
      else { add(highlight, highlight + 2, "formatting formatting-highlight highlight"); add(highlight + 2, at, "highlight"); add(at, end, "formatting formatting-highlight highlight"); hidden.push([highlight, highlight + 2]); highlight = null; }
      if (highlight !== null) continue;
    } else if (all.startsWith("[^")) add(at, end, "footref hmd-barelink link");
    else if (all[0] === "^") add(at, end, "blockid");
    else { const tag = ` hashtag meta tag-${all.slice(1).replace(/[^\p{L}\p{N}_-]/gu, "")}`; add(at, at + 1, `formatting formatting-hashtag hashtag-begin${tag}`); add(at + 1, end, `hashtag-end${tag}`); }
    hidden.push([at, end]);
  }
  return { parts, hidden };
}

function frontMatter(text) {
  const key = /^(\s*(?:- )?)([^\s:#][^:]*)(:)(?=\s|$)/.exec(text), out = [];
  let at = 0;
  if (key) { if (key[1]) out.push([key[1].length, "hmd-frontmatter meta"]); out.push([(at = key[1].length + key[2].length), "atom hmd-frontmatter"], [++at, "hmd-frontmatter meta"]); }
  const value = text.slice(at).trim();
  if (at < text.length) out.push([text.length, `hmd-frontmatter ${/^-?\d+(\.\d+)?$/.test(value) ? "number" : /^(true|false|null)$/.test(value) ? "keyword" : "string"}`]);
  return out;
}

CodeMirror.defineMode("hypermd", (config) => {
  const inner = CodeMirror.getMode(config, { name: "markdown", highlightFormatting: true, strikethrough: true, taskLists: true, fencedCodeBlockHighlighting: false, tokenTypeOverrides: { code: "inline-code", list1: "list-1", list2: "list-2", list3: "list-3", linkHref: "string url", hr: "hr" } });

  /** Works out a whole line at once: [end, classes] for each piece. */
  function line(text, state) {
    if (state.first) { state.first = false; state.front = text.trimEnd() === "---"; if (state.front) return [[text.length, "def hmd-frontmatter"]]; }
    if (state.front) { if (/^(---|\.\.\.)\s*$/.test(text)) { state.front = false; return [[text.length, "def hmd-frontmatter"]]; } return frontMatter(text); }
    const inCode = !!state.inner.fencedEndRE, { parts, hidden } = inCode || /^\s{0,3}(```|~~~)/.test(text) ? { parts: [], hidden: [] } : specials(text, state);
    // The inner mode sees letters in place of what it would misread.
    let masked = text;
    for (const [a, b] of hidden) masked = masked.slice(0, a) + "x".repeat(b - a) + masked.slice(b);
    const stream = new CodeMirror.StringStream(masked, 4), base = [], classes = new Set();
    while (!stream.eol()) {
      stream.start = stream.pos;
      let style = inner.token(stream, state.inner) ?? "";
      if (inCode || state.inner.fencedEndRE || state.inner.indentedCode) style = style.replace("inline-code", "hmd-codeblock");
      if (stream.pos > stream.start) base.push([stream.pos, style]);
    }
    const all = ` ${base.map((b) => b[1]).join(" ")} `;
    if (inCode || state.inner.fencedEndRE) {
      classes.add("HyperMD-codeblock").add("HyperMD-codeblock-bg");
      if (!inCode) classes.add("HyperMD-codeblock-begin").add("HyperMD-codeblock-begin-bg");
      if (inCode && !state.inner.fencedEndRE) classes.add("HyperMD-codeblock-end").add("HyperMD-codeblock-end-bg");
    }
    for (const [found, name] of [[/ header-(\d)/, "header"], [/ quote-(\d)/, "quote"], [/ list-(\d)/, "list-line"]]) { const m = found.exec(all); if (m) classes.add(`HyperMD-${name}`).add(`HyperMD-${name}-${m[1]}`); }
    if (/ hr /.test(all)) classes.add("HyperMD-hr");

    const out = [];
    parts.sort((a, b) => a[0] - b[0]);
    let at = 0, p = 0;
    for (const [end, style] of base) {
      while (at < end) {
        while (p < parts.length && parts[p][1] <= at) p++;
        const part = parts[p], over = part && part[0] <= at, to = Math.min(end, over ? part[1] : part?.[0] ?? end);
        const plain = over ? style.split(" ").filter((c) => !c.startsWith("formatting")).join(" ") : style;
        out.push([to, over ? `${part[2]} ${plain}`.trim() : style]);
        at = to;
      }
    }
    if (classes.size && out.length) out[0][1] = `${out[0][1]} ${[...classes].map((c) => `line-${c}`).join(" ")}`.trim();
    return out;
  }
  return {
    startState: () => ({ inner: inner.startState(), first: true, front: false, comment: false, math: false, text: null, tokens: [], next: 0 }),
    copyState: (s) => ({ ...s, inner: inner.copyState(s.inner) }),
    blankLine(s) { s.first = false; s.text = null; if (!s.front && !s.comment && !s.math) inner.blankLine(s.inner); },
    token(stream, s) {
      if (stream.pos === 0) { s.tokens = line(stream.string, s); s.next = 0; }
      while (s.next < s.tokens.length && s.tokens[s.next][0] <= stream.pos) s.next++;
      const token = s.tokens[s.next];
      if (!token) { stream.skipToEnd(); return null; }
      stream.pos = token[0];
      return token[1].split(" ").filter(Boolean).unique().join(" ") || null;
    },
    languageData: { commentTokens: { block: { open: "%%", close: "%%" } }, closeBrackets: { brackets: ["(", "[", "{", "'", '"', "`"] } },
  };
});
CodeMirror.defineMIME("text/x-hypermd", "hypermd");

export const hypermd = () => CodeMirror.getMode({ indentUnit: 4, tabSize: 4 }, "hypermd");
