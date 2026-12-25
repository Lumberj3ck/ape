import { parser, GFM } from "@lezer/markdown";
import MarkdownIt from "markdown-it";
import footnotes from "markdown-it-footnote";
import DOMPurify from "dompurify";
import Turndown from "turndown";
import { Component, getFrontMatterInfo, parseFrontMatterTags, parseLinktext, parseYaml, stripHeading } from "./base.js";
import { setIcon } from "./ui.js";
import { finishRenderMath, loadMathJax, loadMermaid, loadPrism, renderMath } from "./values.js";

// Metadata ----------------------------------------------------------------------
const blocks = parser.configure(GFM);
const LEAF = { Paragraph: "paragraph", FencedCode: "code", CodeBlock: "code", Table: "table", Blockquote: "blockquote", HTMLBlock: "html", HorizontalRule: "thematicBreak", BulletList: "list", OrderedList: "list" };

export function parseMetadata(text) {
  const lineStarts = [0];
  for (let i = text.indexOf("\n"); i >= 0; i = text.indexOf("\n", i + 1)) lineStarts.push(i + 1);
  const loc = (offset) => {
    let lo = 0, hi = lineStarts.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; lineStarts[mid] <= offset ? (lo = mid) : (hi = mid - 1); }
    return { line: lo, col: offset - lineStarts[lo], offset };
  };
  const pos = (from, to) => ({ start: loc(from), end: loc(to) });
  const cache = {}, add = (key, v) => (cache[key] ??= []).push(v);

  const fm = getFrontMatterInfo(text);
  if (fm.exists) {
    try {
      const data = parseYaml(fm.frontmatter);
      if (data && typeof data === "object" && !Array.isArray(data)) {
        cache.frontmatter = data;
        cache.frontmatterPosition = pos(0, fm.to + 3);
        for (const [key, v] of Object.entries(data).flatMap(([k, v]) => (Array.isArray(v) ? v.map((x, i) => [`${k}.${i}`, x]) : [[k, v]]))) {
          const m = typeof v === "string" && /^\[\[([^\]|]+)(?:\|([^\]]*))?\]\]$/.exec(v);
          if (m) add("frontmatterLinks", { key, link: m[1], original: v, displayText: m[2] ?? m[1] });
        }
      }
    } catch { /* Invalid YAML is common while typing; the note then has no properties. */ }
    add("sections", { type: "yaml", position: pos(0, fm.to + 3) });
  }

  const base = fm.contentStart, body = text.slice(base), skip = [];
  const tree = blocks.parse(body), items = [];
  tree.iterate({
    enter({ name, from, to, node }) {
      from += base; to += base;
      if (["FencedCode", "CodeBlock", "InlineCode", "Comment", "CommentBlock"].includes(name)) skip.push([from, to]);
      const heading = /^(?:ATX|Setext)Heading(\d)$/.exec(name);
      if (heading) {
        const raw = text.slice(from, to);
        add("headings", { heading: raw.replace(/^#+\s*|\s+#+\s*$|\n[=-]+\s*$/g, "").trim(), level: +heading[1], position: pos(from, to) });
        add("sections", { type: "heading", position: pos(from, to) });
      } else if (LEAF[name] && node.parent?.name === "Document") add("sections", { type: LEAF[name], position: pos(from, to) });
      if (name === "ListItem") {
        const nested = node.getChild("BulletList") ?? node.getChild("OrderedList");
        const end = nested ? text.slice(0, nested.from + base).trimEnd().length : to;
        const task = /^\s*(?:[-*+]|\d+[.)])\s+\[(.)\]\s/.exec(text.slice(from, end) + " ");
        const list = node.parent, parent = list.parent?.name === "ListItem" ? list.parent : null;
        // A top level item refers to its list by the negated first line.
        const item = { position: pos(from, end), parent: parent ? loc(parent.from + base).line : -(loc(list.from + base).line || 1) };
        if (task) item.task = task[1];
        add("listItems", item);
        items.push(item);
      }
      if ((name === "Link" || name === "Image") && node.getChild("URL")) {
        const url = node.getChild("URL"), link = body.slice(url.from, url.to).replace(/^<|>$/g, "");
        if (!/^[a-z][a-z\d+.-]*:|^\/\//i.test(link)) {
          const original = text.slice(from, to), decoded = (() => { try { return decodeURIComponent(link); } catch { return link; } })();
          add(name === "Image" ? "embeds" : "links", { link: decoded, original, displayText: /\[(.*?)\]/s.exec(original)?.[1] ?? "", position: pos(from, to) });
        }
      }
    },
  });
  const skipped = (i) => skip.some(([a, b]) => i >= a && i < b);
  const scan = (re, fn) => { for (const m of body.matchAll(re)) if (!skipped(base + m.index)) fn(m, base + m.index); };
  scan(/(!?)\[\[([^\[\]|\n]*?)(?:\\?\|([^\[\]\n]*))?\]\]/g, (m, at) =>
    m[2] && add(m[1] ? "embeds" : "links", { link: m[2].trim(), original: m[0], displayText: m[3] ?? m[2].replace(/#/g, " > "), position: pos(at, at + m[0].length) }));
  scan(/(?<=^|\s)#([\p{L}\p{N}\p{Extended_Pictographic}_\-/]+)/gu, (m, at) =>
    /[^\d]/.test(m[1]) && add("tags", { tag: m[0], position: pos(at, at + m[0].length) }));
  scan(/(?<=^|\s)\^([A-Za-z\d-]+)[ \t]*$/gm, (m, at) => {
    const holder = items.find((i) => i.position.start.offset <= at && i.position.end.offset >= at) ??
      cache.sections?.find((s) => s.position.start.offset <= at && s.position.end.offset >= at);
    if (!holder) return;
    holder.id = m[1];
    (cache.blocks ??= {})[m[1].toLowerCase()] = { id: m[1], position: holder.position };
  });
  cache.links?.sort((a, b) => a.position.start.offset - b.position.start.offset);
  cache.sections?.sort((a, b) => a.position.start.offset - b.position.start.offset);
  return cache;
}

export const getAllTags = (cache) => [...(parseFrontMatterTags(cache?.frontmatter) ?? []), ...(cache?.tags ?? []).map((t) => t.tag)];
export function iterateCacheRefs(cache, fn) { return iterateRefs([...(cache.links ?? []), ...(cache.embeds ?? [])], fn); }
export function iterateRefs(refs, fn) { for (const r of refs) if (fn(r)) return true; return false; }
export function resolveSubpath(cache, subpath) {
  const parts = subpath.split("#").filter(Boolean);
  if (!parts.length) return null;
  if (parts[0].startsWith("^")) {
    const block = cache.blocks?.[parts[0].slice(1).toLowerCase()];
    return block ? { type: "block", block, start: block.position.start, end: block.position.end } : null;
  }
  const clean = (s) => stripHeading(s).toLowerCase(), all = cache.headings ?? [];
  let i = -1;
  for (const part of parts) {
    i = all.findIndex((h, n) => n > i && clean(h.heading) === clean(part));
    if (i < 0) return null;
  }
  const next = all.slice(i + 1).find((h) => h.level <= all[i].level) ?? null;
  return { type: "heading", current: all[i], next, start: all[i].position.start, end: next ? next.position.start : null };
}

// Rendering ---------------------------------------------------------------------
const md = new MarkdownIt({ html: true, linkify: true }).use(footnotes);
md.block.ruler.before("fence", "math_block", (state, line, last, silent) => {
  if (state.sCount[line] - state.blkIndent >= 4) return false;
  const text = (n) => state.src.slice(state.bMarks[n] + state.tShift[n], state.eMarks[n]);
  if (!text(line).startsWith("$$")) return false;
  // On one line, nothing may follow the end, or this is a paragraph with a formula in it.
  let first = text(line).slice(2), end = line;
  const lines = [];
  if (first.includes("$$")) { if (!first.trimEnd().endsWith("$$") || first.indexOf("$$") !== first.trimEnd().length - 2) return false; lines.push(first.trimEnd().slice(0, -2)); }
  else {
    lines.push(first);
    for (end++; ; end++) {
      if (end >= last || (state.sCount[end] < state.blkIndent && !state.isEmpty(end))) return false;
      const t = text(end).trimEnd();
      if (t.endsWith("$$")) { lines.push(t.slice(0, -2)); break; }
      lines.push(t);
    }
  }
  if (silent) return true;
  const token = state.push("math_block", "", 0);
  token.content = lines.join("\n").trim();
  token.map = [line, end + 1];
  state.line = end + 1;
  return true;
}, { alt: ["paragraph", "blockquote", "list"] });
md.inline.ruler.before("escape", "math", (state, silent) => {
  const m = /^(?:\$\$((?:\\[^]|[^\\$])+?)\$\$|\$((?!\s)(?:\\[^]|[^\\$\n])*?(?:\\[^]|[^\s\\$]))\$(?!\d))/.exec(state.src.slice(state.pos, state.pos + 5000));
  if (!m) return false;
  if (!silent) state.push(m[1] === undefined ? "math_inline" : "math_block", "", 0).content = (m[1] ?? m[2]).trim();
  state.pos += m[0].length;
  return true;
});
md.inline.ruler.before("link", "wikilink", (state, silent) => {
  const m = /^(!?)\[\[([^\[\]|\n]+)(?:\|([^\[\]\n]*))?\]\]/.exec(state.src.slice(state.pos, state.pos + 2000));
  if (!m) return false;
  if (!silent) Object.assign(state.push("wikilink", "", 0), { meta: { embed: !!m[1], link: m[2].trim(), text: m[3] } });
  state.pos += m[0].length;
  return true;
});
// "!" starts an ordinary image, so embeds need their own earlier look.
md.inline.ruler.before("image", "embed", (state, silent) => state.src.startsWith("![[", state.pos) && md.inline.ruler.__rules__.find((r) => r.name === "wikilink").fn(state, silent));
md.inline.ruler.before("emphasis", "highlight", (state, silent) => {
  const m = /^==(?=\S)([^\n]*?\S)==/.exec(state.src.slice(state.pos, state.pos + 2000));
  if (!m) return false;
  if (!silent) { state.push("mark_open", "mark", 1); state.push("text", "", 0).content = m[1]; state.push("mark_close", "mark", -1); }
  state.pos += m[0].length;
  return true;
});
const esc = md.utils.escapeHtml;
md.renderer.rules.math_inline = (tokens, i) => `<span class="math math-inline">${esc(tokens[i].content)}</span>`;
md.renderer.rules.math_block = (tokens, i) => `<span class="math math-block">${esc(tokens[i].content)}</span>`;
md.renderer.rules.wikilink = (tokens, i) => {
  const { embed, link, text } = tokens[i].meta;
  return embed ? `<span class="internal-embed" src="${esc(link)}" alt="${esc(text ?? link)}"></span>`
    : `<a class="internal-link" data-href="${esc(link)}" href="${esc(link)}" target="_blank" rel="noopener">${esc(text ?? link.replace(/#/g, " > "))}</a>`;
};
md.renderer.rules.text = (tokens, i) => esc(tokens[i].content).replace(/(^|\s)(#[\p{L}\p{N}_\-/]*[\p{L}_\-/][\p{L}\p{N}_\-/]*)/gu, '$1<a href="$2" class="tag" target="_blank" rel="noopener">$2</a>');

export const sanitizeHTMLToDom = (html) => document.importNode(DOMPurify.sanitize(html, { RETURN_DOM_FRAGMENT: true, ADD_ATTR: ["target"] }), true);
const turndown = new Turndown({ headingStyle: "atx", codeBlockStyle: "fenced", bulletListMarker: "-", hr: "---" });
export const htmlToMarkdown = (v) => turndown.turndown(typeof v === "string" ? v : v instanceof Document ? v.body : v instanceof DocumentFragment ? createDiv({}, (d) => d.append(v.cloneNode(true))) : v);

const postProcessors = [];
export class MarkdownPreviewRenderer {
  static codeBlockPostProcessors = {};
  static registerPostProcessor(fn, sortOrder = 0) { fn.sortOrder = sortOrder; postProcessors.push(fn); postProcessors.sort((a, b) => a.sortOrder - b.sortOrder); }
  static unregisterPostProcessor(fn) { postProcessors.remove(fn); }
  static createCodeBlockPostProcessor(language, handler) {
    MarkdownPreviewRenderer.codeBlockPostProcessors[language] = handler;
    return async (el, ctx) => {
      for (const code of el.findAll(`pre > code.language-${CSS.escape(language)}`)) {
        const box = createDiv(`block-language-${language}`);
        code.parentElement.replaceWith(box);
        try { await handler(code.textContent.replace(/\n$/, ""), box, ctx); }
        catch (e) { reportError(e); box.createEl("pre", { cls: "code-block-error", text: String(e) }); }
      }
    };
  }
}

export class MarkdownRenderChild extends Component {
  constructor(containerEl) { super(); this.containerEl = containerEl; }
}
export class MarkdownRenderer extends MarkdownRenderChild {
  hoverPopover = null;
  static renderMarkdown(text, el, path, component) { return MarkdownRenderer.render(window.app, text, el, path, component); }
  static async render(app, text, el, sourcePath, component) {
    const info = getFrontMatterInfo(text), body = withoutComments(text.slice(info.contentStart));
    md.set({ breaks: !app.vault.getConfig("strictLineBreaks") });
    const root = createDiv();
    root.appendChild(sanitizeHTMLToDom(md.render(body)));
    decorate(app, root, sourcePath);
    const promises = [];
    const ctx = {
      docId: crypto.randomUUID().slice(0, 8), sourcePath, frontmatter: app.metadataCache.getCache(sourcePath)?.frontmatter, promises,
      addChild: (c) => { component?.addChild ? component.addChild(c) : c.load(); },
      getSectionInfo: (target) => {
        const block = [...root.children, ...el.children].find((c) => c === target || c.contains(target));
        return block ? { text, lineStart: 0, lineEnd: text.split("\n").length - 1 } : null;
      },
      el, containerEl: el,
    };
    const blocks = createFragment();
    blocks.append(...root.childNodes);
    // One plugin passes an object that only has this method, to catch the finished blocks.
    el.appendChild(blocks);
    // Started first, since processors may wait for the colours.
    highlightCode(el);
    const drawn = Promise.all([drawMath(el), drawDiagrams(el)]);
    await MarkdownRenderer.postProcess(app, ctx);
    await drawn;
    await renderEmbeds(app, el, sourcePath, component);
  }
  static async postProcess(app, ctx) {
    ctx.promises ??= [];
    for (const fn of [...postProcessors]) {
      try { await fn(ctx.el ?? ctx.containerEl, ctx); } catch (e) { reportError(e); }
    }
    await Promise.all(ctx.promises);
  }
}
/** Notes inside notes. A note that contains itself is shown only so many times. */
async function renderEmbeds(app, root, sourcePath, component) {
  for (const embed of root.findAll(".internal-embed:not(.is-loaded)")) {
    const [path, ...sub] = embed.getAttribute("src").split("#"), file = app.metadataCache.getFirstLinkpathDest(path, sourcePath), create = file && app.embedRegistry.getEmbedCreator(file);
    let depth = 0;
    for (let e = embed; (e = e.parentElement?.closest(".internal-embed")); ) depth++;
    if (!create || depth >= 4) continue;
    embed.empty();
    embed.addClass("markdown-embed", "is-loaded");
    const child = create({ app, containerEl: embed.createDiv("markdown-embed-content"), sourcePath, linktext: embed.getAttribute("src"), showInline: true, depth }, file, sub.length ? "#" + sub.join("#") : "");
    component?.addChild ? component.addChild(child) : child.load();
    try { await child.loadFile(); } catch (e) { reportError(e); }
  }
}
/** `%%` hides text, but not inside code. */
const withoutComments = (text) => text.replace(/(^|\n)([ \t>]*(`{3,}|~{3,})[^\n]*\n[^]*?(?:\n[ \t>]*\3[`~]*[ \t]*(?=\n|$)|$))|(`+)[^`\n]+\4(?!`)|%%[^]*?(?:%%|$)/g, (m, _start, fence, _mark, code) => (fence || code ? m : ""));
async function drawMath(root) {
  const all = root.findAll?.(".math:not(.is-loaded):not(mjx-container)") ?? [];
  if (!all.length) return;
  try {
    await loadMathJax();
    for (const el of all) { el.replaceChildren(renderMath(el.textContent, el.hasClass("math-block"))); el.addClass("is-loaded"); }
    await finishRenderMath();
  } catch (e) { reportError(e); }
}
let diagrams = 0;
async function drawDiagrams(root) {
  if ("mermaid" in MarkdownPreviewRenderer.codeBlockPostProcessors) return;
  const all = root.findAll?.("pre > code.language-mermaid") ?? [];
  if (!all.length) return;
  const boxes = all.map((code) => { const box = createDiv("mermaid"); code.parentElement.replaceWith(box); return [box, code.textContent]; });
  let mermaid;
  try { mermaid = await loadMermaid(); } catch (e) { return reportError(e); }
  for (const [box, source] of boxes) {
    const id = `mermaid-${++diagrams}`;
    try {
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", suppressErrorRendering: true, theme: document.body.hasClass("theme-dark") ? "dark" : "default" });
      const { svg, bindFunctions } = await mermaid.render(id, source);
      // Mermaid has cleaned this itself, in its strict mode.
      box.innerHTML = svg;
      bindFunctions?.(box);
    } catch (e) {
      // What it leaves behind after an error in the diagram.
      document.getElementById("d" + id)?.remove();
      box.empty();
      box.createEl("pre", { cls: "code-block-error", text: String(e.message ?? e) });
    }
  }
}
/** Colours code once Prism is there. `is-loaded` tells plugins that a block is done. */
function highlightCode(root) {
  // Blocks that a plugin draws are not code to colour.
  const drawn = (c) => [...c.classList].some((x) => x.startsWith("language-") && (x === "language-mermaid" || x.slice(9) in MarkdownPreviewRenderer.codeBlockPostProcessors));
  const blocks = (root.findAll?.("pre > code[class*=language-]:not(.is-loaded)") ?? []).filter((c) => !drawn(c));
  if (blocks.length) loadPrism().then((prism) => { for (const code of blocks) { prism.highlightElement(code); code.addClass("is-loaded"); } }, reportError);
}
function decorate(app, root, sourcePath) {
  for (const h of root.findAll("h1,h2,h3,h4,h5,h6")) h.setAttribute("data-heading", h.textContent);
  for (const li of root.findAll("li")) {
    const holder = li.firstElementChild?.tagName === "P" ? li.firstElementChild : li, first = holder.firstChild;
    const m = first?.nodeType === 3 && /^\s*\[(.)\]\s/.exec(first.data);
    if (!m) continue;
    first.data = first.data.slice(m[0].length);
    li.addClass("task-list-item");
    li.toggleClass("is-checked", m[1] !== " ");
    li.setAttribute("data-task", m[1] === " " ? "" : m[1]);
    li.parentElement.addClass("contains-task-list");
    holder.prepend(createEl("input", { cls: "task-list-item-checkbox", type: "checkbox" }, (c) => { c.checked = m[1] !== " "; }));
  }
  for (const quote of root.findAll("blockquote")) {
    const p = quote.firstElementChild, m = p?.tagName === "P" && /^\[!([^\]|]+)(?:\|[^\]]*)?\]([+-]?)[ \t]*(.*)/.exec(p.textContent);
    if (!m) continue;
    const type = m[1].toLowerCase(), box = createDiv({ cls: "callout", attr: { "data-callout": type, "data-callout-fold": m[2] } });
    const title = box.createDiv("callout-title");
    setIcon(title.createDiv("callout-icon"), { warning: "triangle-alert", tip: "flame", info: "info", quote: "quote", bug: "bug", question: "circle-help", example: "list", success: "check", danger: "zap" }[type] ?? "pencil");
    title.createDiv({ cls: "callout-title-inner", text: m[3] || type[0].toUpperCase() + type.slice(1) });
    const br = [...p.childNodes].findIndex((n) => n.nodeType === 3 && n.data.includes("\n"));
    if (br < 0) p.remove();
    else {
      for (const n of [...p.childNodes].slice(0, br)) n.remove();
      p.firstChild.data = p.firstChild.data.slice(p.firstChild.data.indexOf("\n") + 1);
    }
    if (quote.children.length) box.createDiv("callout-content").append(...quote.childNodes);
    quote.replaceWith(box);
  }
  for (const embed of root.findAll(".internal-embed")) {
    const file = app.metadataCache.getFirstLinkpathDest(embed.getAttribute("src").split("#")[0], sourcePath);
    if (file && /^(png|jpe?g|gif|svg|webp|avif|bmp)$/i.test(file.extension)) {
      embed.addClass("image-embed", "is-loaded");
      const img = embed.createEl("img", { attr: { src: app.vault.getResourcePath(file) } });
      const size = /^(\d+)(?:x(\d+))?$/.exec(embed.getAttribute("alt"));
      if (size) img.setAttrs({ width: size[1], height: size[2] ?? null });
    }
  }
}
