// How the editor shows Markdown: classes for every token, and live preview, which hides the
// markup of lines without the cursor and shows blocks as they will look.
import { RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, WidgetType } from "@codemirror/view";
import { syntaxTree } from "@codemirror/language";
import { Component } from "./base.js";
import { lineClassNodeProp, tokenClassNodeProp } from "./language.js";
import { MarkdownPreviewRenderer, MarkdownRenderer } from "./markdown.js";
import { loadMathJax, renderMath, finishRenderMath } from "./values.js";

const marks = new Map(), lines = new Map();
const cached = (map, key, make) => { if (!map.has(key)) map.set(key, make(key)); return map.get(key); };

const tokenHighlighter = ViewPlugin.fromClass(class {
  constructor(view) { this.build(view); }
  update(u) { if (u.docChanged || u.viewportChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) this.build(u.view); }
  build(view) {
    const b = new RangeSetBuilder(), { doc } = view.state;
    for (const { from, to } of view.visibleRanges) {
      syntaxTree(view.state).iterate({ from, to, enter: (n) => {
        const line = n.type.prop(lineClassNodeProp), token = n.type.prop(tokenClassNodeProp);
        // A node may start before the visible part; its line then has its class already.
        if (line && n.from >= from) b.add(doc.lineAt(n.from).from, doc.lineAt(n.from).from, cached(lines, line, (c) => Decoration.line({ class: c })));
        if (token && n.to > n.from && n.from >= from) b.add(n.from, n.to, cached(marks, token, (c) => Decoration.mark({ class: c.split(" ").map((x) => `cm-${x}`).join(" ") })));
      } });
    }
    this.decorations = b.finish();
  }
}, { decorations: (p) => p.decorations });

const touched = (state, from, to) => state.selection.ranges.some((r) => r.to >= from && r.from <= to);

class Bullet extends WidgetType {
  eq() { return true; }
  toDOM() { return createSpan({ cls: "list-bullet", text: "•" }); }
}
class Checkbox extends WidgetType {
  constructor(mark) { super(); this.mark = mark; }
  eq(o) { return o.mark === this.mark; }
  toDOM(view) {
    const el = createEl("input", { type: "checkbox", cls: "task-list-item-checkbox" });
    el.checked = this.mark !== " ";
    el.setAttribute("data-task", this.mark);
    el.addEventListener("mousedown", (e) => e.preventDefault());
    el.addEventListener("click", (e) => { e.preventDefault(); const at = view.posAtDOM(el), text = view.state.sliceDoc(at, at + 3); if (/^\[.\]$/.test(text)) view.dispatch({ changes: { from: at + 1, to: at + 2, insert: text === "[ ]" ? "x" : " " } }); });
    return el;
  }
  ignoreEvent() { return true; }
}
class Rule extends WidgetType { eq() { return true; } toDOM() { return createEl("hr"); } }
class InlineMath extends WidgetType {
  constructor(text) { super(); this.text = text; }
  eq(o) { return o.text === this.text; }
  toDOM(view) { const el = createSpan("math math-inline is-loaded"); el.setText(this.text); loadMathJax().then(() => { el.replaceChildren(renderMath(this.text, false)); return finishRenderMath(); }).then(() => view.requestMeasure(), () => {}); return el; }
}
/** Anything drawn by the reading view: embeds, tables, callouts, and the blocks of plugins. */
class Rendered extends WidgetType {
  constructor(app, path, text, kind) { super(); Object.assign(this, { app, path, text, kind }); }
  eq(o) { return o.text === this.text && o.path === this.path && o.kind === this.kind; }
  get estimatedHeight() { return this.kind === "embed" ? -1 : 24 * this.text.split("\n").length; }
  toDOM(view) {
    const el = createDiv(`cm-embed-block cm-${this.kind} markdown-rendered`), content = el.createDiv("cm-preview-code-block");
    this.component = new Component();
    this.component.load();
    MarkdownRenderer.render(this.app, this.text, content, this.path, this.component).catch(reportError);
    // Plugins fill their blocks later, which moves everything below.
    this.observer = new ResizeObserver(() => view.requestMeasure());
    this.observer.observe(el);
    const edit = () => { view.dispatch({ selection: { anchor: Math.min(view.posAtDOM(el), view.state.doc.length) } }); view.focus(); };
    if (this.kind === "code") el.createDiv({ cls: "edit-block-button", text: "</>", attr: { "aria-label": "Edit this block", title: "Edit this block" } }).addEventListener("click", edit);
    else if (this.kind !== "embed") el.addEventListener("click", (e) => { if (!e.target.closest("a, input, button, .callout-title")) edit(); });
    return el;
  }
  destroy() { this.observer?.disconnect(); this.component?.unload(); }
  ignoreEvent() { return true; }
}

const HIDDEN = /\bcm-|formatting-(?:header|strong|em|strikethrough|highlight|code(?!-block)|link|link-string|quote|escape)\b/;

function inlinePreview(info) {
  return ViewPlugin.fromClass(class {
    constructor(view) { this.focused = view.hasFocus; this.build(view); }
    update(u) { if (u.docChanged || u.viewportChanged || u.selectionSet || u.focusChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) this.build(u.view); }
    build(view) {
      const { state } = view, { doc } = state, found = [], blocks = state.field(previewBlocks);
      const replace = (from, to, spec = {}) => { if (to > from) found.push(Decoration.replace(spec).range(from, to)); };
      let math = null;
      for (const { from, to } of view.visibleRanges) {
        let line = null, active = false, skipTo = -1;
        syntaxTree(state).iterate({ from, to, enter: (n) => {
          const cls = n.type.prop(tokenClassNodeProp);
          if (!cls || n.from < from || n.from < skipTo) return;
          if (!line || n.from > line.to) { line = doc.lineAt(n.from); active = view.hasFocus && touched(state, line.from, line.to); math = null; }
          if (active || blocks.covers(n.from)) return;
          const has = (c) => cls.split(" ").includes(c), text = () => doc.sliceString(n.from, n.to);
          if (has("hr")) replace(line.from, line.to, { widget: new Rule() });
          else if (has("formatting-math-begin")) math = n.to;
          else if (has("formatting-math-end") && math !== null) { replace(math - (n.to - n.from), n.to, { widget: new InlineMath(doc.sliceString(math, n.from)) }); math = null; }
          else if (has("formatting-link-start") && has("hmd-embed")) {
            const end = doc.sliceString(n.from, line.to).indexOf("]]");
            if (end > 0) { skipTo = n.from + end + 2; replace(n.from, skipTo, { widget: new Rendered(info().app, info().file?.path ?? "", doc.sliceString(n.from, skipTo), "embed") }); }
          } else if (has("link-has-alias") || has("link-alias-pipe")) replace(n.from, n.to);
          else if (has("formatting-link-start") || has("formatting-link-end")) replace(n.from, n.to);
          else if (has("formatting-task")) replace(n.from, n.from + 3, { widget: new Checkbox(text()[1]) });
          else if (has("formatting-list-ul")) {
            const mark = n.from + /\S/.exec(text()).index;
            // The box of a task takes the place of its bullet.
            /^\S\s+\[.\]\s/.test(doc.sliceString(mark, line.to)) ? replace(mark, n.to) : replace(mark, mark + 1, { widget: new Bullet() });
          } else if (has("url") && !has("formatting-link-string") && doc.sliceString(n.from - 1, n.from) !== "(" && !has("formatting")) return;
          else if (has("url") || HIDDEN.test(cls)) replace(n.from, has("formatting-header") ? n.from + text().length + (doc.sliceString(n.to, n.to + 1) === " " ? 1 : 0) : n.to);
        } });
      }
      this.decorations = Decoration.set(found, true);
    }
  }, { decorations: (p) => p.decorations, provide: (p) => EditorView.atomicRanges.of((view) => view.plugin(p)?.decorations ?? Decoration.none) });
}

/** The parts of a note shown as blocks: [from, to, kind]. */
export function findBlocks(doc) {
  const out = [];
  const total = doc.lines;
  for (let n = doc.lineAt(0).text === "---" ? skipFrontMatter(doc) : 1; n <= total; n++) {
    const first = doc.line(n), { text } = first;
    if (!text) continue;
    const fence = /^(`{3,}|~{3,})\s*([^\s`{]*)/.exec(text);
    if (fence) {
      let end = n + 1;
      while (end <= total && !(doc.line(end).text.startsWith(fence[1]) && !doc.line(end).text.slice(fence[1].length).replaceAll(fence[1][0], "").trim())) end++;
      if (end > total) return out;
      if (fence[2] in MarkdownPreviewRenderer.codeBlockPostProcessors || fence[2] === "mermaid") out.push([first.from, doc.line(end).to, "code"]);
      n = end;
      continue;
    }
    let end = n;
    if (/^> ?\[!/.test(text)) { while (end < total && doc.line(end + 1).text.startsWith(">")) end++; out.push([first.from, doc.line(end).to, "callout"]); }
    else if (text.startsWith("$$")) { while (!(end === n ? text.slice(2) : doc.line(end).text).includes("$$") && end < total) end++; out.push([first.from, doc.line(end).to, "math"]); }
    else if (text.includes("|") && n < total && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(doc.line(n + 1).text) && doc.line(n + 1).text.includes("|")) { while (end < total && doc.line(end + 1).text.includes("|")) end++; out.push([first.from, doc.line(end).to, "table"]); }
    n = end;
  }
  return out;
}
function skipFrontMatter(doc) { for (let n = 2; n <= doc.lines; n++) if (/^(---|\.\.\.)\s*$/.test(doc.line(n).text)) return n + 1; return 1; }

const focusChanged = StateEffect.define();
/** Tells the editor to look for blocks again, after a plugin has registered or removed a language. */
export const refreshBlocks = StateEffect.define();
class Blocks {
  constructor(info, focused, found, state) {
    Object.assign(this, { info, focused, found });
    const shown = found.filter(([from, to]) => !(focused && touched(state, from, to)));
    this.shown = shown;
    this.decorations = Decoration.set(shown.map(([from, to, kind]) => Decoration.replace({ block: true, widget: new Rendered(info().app, info().file?.path ?? "", state.sliceDoc(from, to), kind) }).range(from, to)));
  }
  covers(pos) { return this.shown.some(([from, to]) => pos >= from && pos <= to); }
}
const previewBlocks = StateField.define({
  create: (state) => new Blocks(() => null, false, [], state),
  update(value, tr) {
    let { focused } = value, again = tr.docChanged;
    for (const e of tr.effects) { if (e.is(focusChanged)) focused = e.value; if (e.is(refreshBlocks)) again = true; }
    if (!again && !tr.selection && focused === value.focused) return value;
    const found = again ? findBlocks(tr.state.doc) : value.found;
    if (!found.length && !value.found.length && focused === value.focused) return value;
    return new Blocks(value.info, focused, found, tr.state);
  },
  provide: (f) => EditorView.decorations.from(f, (v) => v.decorations),
});

/** `info` gives the editor's owner, with its `app` and `file`. */
export function livePreview(info) {
  return [previewBlocks.init((state) => new Blocks(info, false, findBlocks(state.doc), state)), inlinePreview(info), EditorView.focusChangeEffect.of((_, focused) => focusChanged.of(focused))];
}
export const highlighting = tokenHighlighter;

/** Enter in a list or quote starts the next item, or ends the list if the item is empty. */
export function continueList(view) {
  const { state } = view, { main } = state.selection;
  if (state.selection.ranges.length > 1 || !main.empty) return false;
  const line = state.doc.lineAt(main.head), m = /^(\s*(?:> ?)*)((?:[-*+]|(\d+)([.)]))\s+(?:\[.\]\s+)?)?/.exec(line.text), prefix = m[1] + (m[2] ?? "");
  if (!prefix.trim() || main.head < line.from + prefix.length) return false;
  if (line.text.trim() === prefix.trim()) { view.dispatch({ changes: { from: line.from, to: line.to, insert: "" }, userEvent: "input" }); return true; }
  const next = m[1] + (m[2] ?? "").replace(/\d+/, (d) => (m[3] ? Number(d) + 1 : d)).replace(/\[.\]/, "[ ]");
  view.dispatch({ changes: { from: main.head, insert: "\n" + next }, selection: { anchor: main.head + 1 + next.length }, scrollIntoView: true, userEvent: "input" });
  return true;
}
