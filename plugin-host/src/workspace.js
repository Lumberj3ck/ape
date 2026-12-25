import { EditorState, StateField, StateEffect, Compartment, EditorSelection } from "@codemirror/state";
import { EditorView, keymap, drawSelection } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, undo, redo, indentMore, indentLess } from "@codemirror/commands";
import * as commands from "@codemirror/commands";
import { StreamLanguage } from "@codemirror/language";
import { openSearchPanel, search } from "@codemirror/search";
import { Component, Events, Scope, debounce, prepareFuzzySearch, renderResults } from "./base.js";
import { hypermd } from "./hypermd.js";
import { continueList, highlighting, livePreview, refreshBlocks } from "./live.js";
import { EditorSuggest, setIcon, setTooltip, Menu, Notice } from "./ui.js";
import { MarkdownRenderer, resolveSubpath } from "./markdown.js";
import { TFile } from "./vault.js";

// Editor --------------------------------------------------------------------------
const field = (initial) => StateField.define({ create: () => initial, update: (v) => v });
export const editorInfoField = field(null);
export const editorEditorField = field(null);
export const editorViewField = editorInfoField;
export const editorLivePreviewField = field(true);
export const livePreviewState = field({ mousedown: false });

const language = StreamLanguage.define(hypermd());
const MARKS = { bold: "**", italic: "*", strikethrough: "~~", highlight: "==", code: "`", comment: "%%", math: "$" };

export class Editor {
  getDoc() { return this; }
  setLine(n, text) { this.replaceRange(text, { line: n, ch: 0 }, { line: n, ch: this.getLine(n).length }); }
  setCursor(pos, ch) { if (typeof pos === "number") pos = { line: pos, ch: ch ?? 0 }; this.setSelection(pos, pos); }
  somethingSelected() { return this.getSelection() !== ""; }
  /** Wraps the selection or word in a mark, or removes the mark if it is there. */
  toggleMarkdownFormatting(kind) {
    const mark = MARKS[kind];
    if (!mark) return;
    const word = this.somethingSelected() ? null : this.wordAt(this.getCursor());
    const from = this.posToOffset(word?.from ?? this.getCursor("from")), to = this.posToOffset(word?.to ?? this.getCursor("to")), n = mark.length;
    const text = this.getValue(), pos = (o) => this.offsetToPos(o);
    if (text.slice(from - n, from) === mark && text.slice(to, to + n) === mark) {
      this.transaction({ changes: [{ from: pos(from - n), to: pos(from), text: "" }, { from: pos(to), to: pos(to + n), text: "" }] });
    } else {
      this.transaction({ changes: [{ from: pos(from), text: mark }, { from: pos(to), text: mark }] });
      this.setSelection(pos(from + n), pos(to + n));
    }
  }
  #togglePrefix(has, strip, prefix) {
    const { line: a } = this.getCursor("from"), { line: b } = this.getCursor("to"), lines = [];
    for (let n = a; n <= b; n++) if (a === b || this.getLine(n).trim()) lines.push([n, this.getLine(n)]);
    const remove = lines.every(([, l]) => has.test(l));
    this.transaction({ changes: lines.map(([n, l], i) => {
      const indent = /^\s*/.exec(l)[0], body = l.slice(indent.length).replace(strip, "");
      return { from: { line: n, ch: 0 }, to: { line: n, ch: l.length }, text: indent + (remove ? "" : prefix(i)) + body };
    }) });
  }
  toggleBulletList() { this.#togglePrefix(/^\s*[-*+] (?!\[.\] )/, /^(?:[-*+]|\d+[.)]) (?:\[.\] )?/, () => "- "); }
  toggleNumberList() { this.#togglePrefix(/^\s*\d+[.)] /, /^(?:[-*+]|\d+[.)]) (?:\[.\] )?/, (i) => `${i + 1}. `); }
  toggleCheckList() { this.#togglePrefix(/^\s*[-*+] \[.\] /, /^(?:[-*+]|\d+[.)]) (?:\[.\] )?/, () => "- [ ] "); }
  toggleBlockquote() { this.#togglePrefix(/^\s*> ?/, /^> ?/, () => "> "); }
  setHeading(level) { this.#togglePrefix(/^$ /, /^#{1,6} /, () => (level ? "#".repeat(level) + " " : "")); }
  insertBlock(text) { const { line } = this.getCursor(); this.replaceRange(`${this.getLine(line) ? "\n" : ""}${text}\n`, { line, ch: this.getLine(line).length }); }
  insertCodeblock() { this.insertBlock("```\n\n```"); }
  insertCallout() { this.insertBlock("> [!note]\n> "); }
  insertMathBlock() { this.insertBlock("$$\n\n$$"); }
  insertHorizontalRule() { this.insertBlock("\n---"); }
  insertLink() { this.replaceSelection(`[[${this.getSelection()}]]`); }
  processLines(read, write, ignoreEmpty) {
    const { from, to } = { from: this.getCursor("from"), to: this.getCursor("to") }, lines = [];
    for (let n = from.line; n <= to.line; n++) {
      const text = this.getLine(n);
      if (!(ignoreEmpty && from.line !== to.line && !text.trim())) lines.push([n, text, read(n, text)]);
    }
    const changes = lines.map((l) => write(...l)).filter(Boolean);
    if (changes.length) this.transaction({ changes });
  }
}
class CodeMirrorEditor extends Editor {
  constructor(cm) { super(); this.cm = cm; }
  get #doc() { return this.cm.state.doc; }
  posToOffset({ line, ch }) {
    if (line < 0) return 0;
    if (line >= this.#doc.lines) return this.#doc.length;
    const l = this.#doc.line(line + 1);
    return Math.min(l.from + Math.max(0, ch), l.to);
  }
  offsetToPos(o) { const l = this.#doc.lineAt(Math.clamp(o, 0, this.#doc.length)); return { line: l.number - 1, ch: Math.clamp(o, 0, this.#doc.length) - l.from }; }
  getValue() { return this.#doc.toString(); }
  setValue(v) { this.cm.dispatch({ changes: { from: 0, to: this.#doc.length, insert: v } }); }
  getLine(n) { return n >= 0 && n < this.#doc.lines ? this.#doc.line(n + 1).text : ""; }
  lineCount() { return this.#doc.lines; }
  lastLine() { return this.#doc.lines - 1; }
  getSelection() { const { from, to } = this.cm.state.selection.main; return this.#doc.sliceString(from, to); }
  getRange(a, b) { return this.#doc.sliceString(this.posToOffset(a), this.posToOffset(b)); }
  replaceSelection(v) { this.cm.dispatch(this.cm.state.replaceSelection(v)); }
  replaceRange(v, a, b = a) { this.cm.dispatch({ changes: { from: this.posToOffset(a), to: this.posToOffset(b), insert: v } }); }
  getCursor(side = "head") { return this.offsetToPos(this.cm.state.selection.main[side]); }
  listSelections() { return this.cm.state.selection.ranges.map((r) => ({ anchor: this.offsetToPos(r.anchor), head: this.offsetToPos(r.head) })); }
  setSelection(a, h = a) { this.cm.dispatch({ selection: { anchor: this.posToOffset(a), head: this.posToOffset(h) } }); }
  setSelections(ranges, main = 0) { this.cm.dispatch({ selection: EditorSelection.create(ranges.map((r) => EditorSelection.range(this.posToOffset(r.anchor), this.posToOffset(r.head ?? r.anchor))), main) }); }
  focus() { this.cm.focus(); }
  blur() { this.cm.contentDOM.blur(); }
  hasFocus() { return this.cm.hasFocus; }
  refresh() { this.cm.requestMeasure(); }
  getScrollInfo() { const s = this.cm.scrollDOM; return { top: s.scrollTop, left: s.scrollLeft, height: s.scrollHeight, clientHeight: s.clientHeight }; }
  scrollTo(x, y) { if (x != null) this.cm.scrollDOM.scrollLeft = x; if (y != null) this.cm.scrollDOM.scrollTop = y; }
  scrollIntoView({ from, to }, center) { this.cm.dispatch({ effects: EditorView.scrollIntoView(EditorSelection.range(this.posToOffset(from), this.posToOffset(to)), { y: center ? "center" : "nearest" }) }); }
  undo() { undo(this.cm); }
  redo() { redo(this.cm); }
  undoDepth() { return commands.undoDepth(this.cm.state); }
  exec(name) {
    const map = {
      goUp: "cursorLineUp", goDown: "cursorLineDown", goLeft: "cursorCharLeft", goRight: "cursorCharRight", goStart: "cursorDocStart", goEnd: "cursorDocEnd",
      goWordLeft: "cursorGroupLeft", goWordRight: "cursorGroupRight", indentMore: "indentMore", indentLess: "indentLess", newlineAndIndent: "insertNewlineAndIndent",
      swapLineUp: "moveLineUp", swapLineDown: "moveLineDown", deleteLine: "deleteLine",
    };
    if (commands[map[name]]) commands[map[name]](this.cm);
  }
  indentList() { indentMore(this.cm); }
  unindentList() { indentLess(this.cm); }
  transaction({ replaceSelection, changes, selection, selections }) {
    if (replaceSelection != null) this.replaceSelection(replaceSelection);
    const spec = {};
    if (changes) spec.changes = changes.map((c) => ({ from: this.posToOffset(c.from), to: this.posToOffset(c.to ?? c.from), insert: c.text }));
    if (changes) this.cm.dispatch(spec);
    // Selections are given in terms of the text after the change.
    const ranges = selections ?? (selection ? [selection] : null);
    if (ranges) this.setSelections(ranges.map((r) => ({ anchor: r.from ?? r.anchor, head: r.to ?? r.head ?? r.from ?? r.anchor })));
  }
  wordAt(pos) { const r = this.cm.state.wordAt(this.posToOffset(pos)); return r && { from: this.offsetToPos(r.from), to: this.offsetToPos(r.to) }; }
  posAtMouse(e) { return this.offsetToPos(this.cm.posAtCoords({ x: e.clientX, y: e.clientY }, false)); }
  coordsAtPos(pos) { return this.cm.coordsAtPos(this.posToOffset(pos)); }
  getClickableTokenAt() { return null; }
}

// Views ----------------------------------------------------------------------------
export class View extends Component {
  icon = "lucide-file"; navigation = false; scope = null; closeable = true;
  constructor(leaf) {
    super();
    this.leaf = leaf; this.app = leaf.app;
    this.containerEl = createDiv("workspace-leaf-content");
  }
  onOpen() { return Promise.resolve(); }
  onClose() { return Promise.resolve(); }
  async open(parent) {
    this.containerEl.setAttribute("data-type", this.getViewType());
    parent.appendChild(this.containerEl);
    this.load();
    await this.onOpen();
  }
  async close() { await this.onClose(); this.unload(); this.containerEl.remove(); }
  getViewType() { return ""; }
  getDisplayText() { return ""; }
  getIcon() { return this.icon; }
  getState() { return {}; }
  async setState() {}
  getEphemeralState() { return {}; }
  setEphemeralState() {}
  onResize() {}
  onPaneMenu() {}
  onHeaderMenu() {}
  onTabMenu() {}
  handleCopy() {}
}
export class ItemView extends View {
  constructor(leaf) {
    super(leaf);
    this.headerEl = this.containerEl.createDiv("view-header");
    this.titleContainerEl = this.headerEl.createDiv("view-header-title-container");
    this.titleEl = this.titleContainerEl.createDiv("view-header-title");
    this.actionsEl = this.headerEl.createDiv("view-actions");
    this.contentEl = this.containerEl.createDiv("view-content");
  }
  async open(parent) { await super.open(parent); this.titleEl.setText(this.getDisplayText()); }
  addAction(icon, title, fn) {
    const el = createEl("a", "clickable-icon view-action");
    this.actionsEl.prepend(el);
    setIcon(el, icon); setTooltip(el, title);
    el.addEventListener("click", fn);
    return el;
  }
}
export class FileView extends ItemView {
  allowNoFile = false; file = null; navigation = true;
  getDisplayText() { return this.file?.basename ?? "No file"; }
  getState() { return this.file ? { file: this.file.path } : {}; }
  async setState(state, result) {
    if (state && "file" in state) await this.loadFile(this.app.vault.getFileByPath(state.file ?? ""));
    await super.setState(state, result);
  }
  async loadFile(file) {
    if (file === this.file) return;
    if (this.file) await this.onUnloadFile(this.file);
    this.file = file;
    if (file) { await this.onLoadFile(file); this.titleEl.setText(this.getDisplayText()); }
  }
  async close() { if (this.file) await this.onUnloadFile(this.file); await super.close(); this.file = null; }
  async onLoadFile() {}
  async onUnloadFile() {}
  async onRename() { this.titleEl.setText(this.getDisplayText()); }
  canAcceptExtension() { return false; }
}
export class EditableFileView extends FileView {}
/** Two sets of changes to the same text, or `null` when they touch the same place. */
export function merge(base, mine, theirs) {
  const change = (text) => {
    const most = Math.min(base.length, text.length);
    let start = 0, end = 0;
    while (start < most && base[start] === text[start]) start++;
    while (end < most - start && base[base.length - 1 - end] === text[text.length - 1 - end]) end++;
    return { start, end: base.length - end, text: text.slice(start, text.length - end) };
  };
  const [first, second] = [change(mine), change(theirs)].sort((a, b) => a.start - b.start || a.end - b.end);
  if (first.end >= second.start) return null;
  return base.slice(0, first.start) + first.text + base.slice(first.end, second.start) + second.text + base.slice(second.end);
}

export class TextFileView extends EditableFileView {
  data = "";
  lastSavedData = null;
  requestSave = debounce(() => this.save(), 2000);
  onload() {
    super.onload();
    this.registerEvent(this.app.vault.on("modify", (f) => (f === this.file && !this.saving ? this.#takeIn() : undefined)));
  }
  /** Shows what the file now holds, without losing what was typed since the last save. */
  async #takeIn() {
    const { file } = this, text = await this.app.vault.cachedRead(file);
    if (file !== this.file || text === this.lastSavedData) return;
    const mine = this.getViewData(), base = this.lastSavedData;
    const result = mine === base || mine === text ? text : file.extension === "md" ? merge(base, mine, text) : null;
    this.data = this.lastSavedData = text;
    if (mine !== (result ?? text)) this.setViewData(result ?? text, false);
    if (result === null) {
      const stem = file.path.slice(0, -file.extension.length - 1), path = this.app.vault.getAvailablePath(`${stem} (my version)`, file.extension);
      await this.app.vault.create(path, mine);
      new Notice(`${file.name} was also changed elsewhere. Your version was kept as ${path}.`, 0);
    } else if (result !== text) this.requestSave();
  }
  async onLoadFile(f) { this.data = this.lastSavedData = await this.app.vault.read(f); this.setViewData(this.data, true); }
  async onUnloadFile() { this.requestSave.cancel(); await this.save(true); }
  async save(clear) {
    const file = this.file;
    if (file && !file.deleted) {
      if (this.getViewData() !== this.lastSavedData) {
        const disk = await this.app.vault.adapter.stat(file.path);
        if (disk && (disk.mtime !== file.stat.mtime || disk.size !== file.stat.size)) { await this.app.vault.reconcile(file.path); await this.#takeIn(); }
      }
      const text = this.getViewData();
      if (text !== this.lastSavedData) {
        this.saving = true;
        try { await this.app.vault.modify(file, text); this.data = this.lastSavedData = text; } finally { this.saving = false; }
      }
    }
    if (clear) this.clear();
  }
  getViewData() { return this.data; }
  setViewData(data) { this.data = data; }
  clear() {}
}

export class MarkdownPreviewView extends MarkdownRenderer {
  type = "preview";
  constructor(owner) {
    super(owner.contentEl.createDiv("markdown-reading-view").createDiv("markdown-preview-view markdown-rendered"));
    this.owner = owner; this.app = owner.app;
    this.renderer = { set: (d) => this.set(d), previewEl: this.containerEl };
  }
  get file() { return this.owner.file; }
  get() { return this.text ?? ""; }
  set(text) { this.text = text; if (this.containerEl.parentElement.isShown()) this.rerender(); }
  clear() { this.containerEl.empty(); }
  rerender() {
    this.clear();
    for (const c of [...this._children]) this.removeChild(c);
    return MarkdownRenderer.render(this.app, this.get(), this.containerEl, this.file?.path ?? "", this);
  }
  getScroll() { return this.containerEl.scrollTop; }
  applyScroll(v) { this.containerEl.scrollTop = v; }
}
/** Reacts to pasted and dropped content. Plugins patch the prototype. */
class ClipboardManager {
  constructor(app, info) { this.app = app; this.info = info; }
  handlePaste(e) { this.app.workspace.trigger("editor-paste", e, this.info.editor, this.info); return e.defaultPrevented; }
  handleDrop(e) { this.app.workspace.trigger("editor-drop", e, this.info.editor, this.info); return e.defaultPrevented; }
  handleDropIntoEditor(e) { return this.handleDrop(e); }
  handleDragOver() {}
}

/** A Markdown editor in any container. Plugins subclass this for their own inputs. */
class EmbeddableMarkdownEditor extends Component {
  type = "source"; sourceMode = false; cleanupLivePreview = null;
  /** `buildLocalExtensions` first runs in `set`, once a subclass has finished its constructor. */
  constructor(app, containerEl, owner) {
    super();
    this.app = app; this.containerEl = containerEl; this.owner = owner;
    this.scope = new Scope(app.scope);
    this.editorEl = containerEl.createDiv("markdown-source-view cm-s-obsidian mod-cm6 is-live-preview is-readable-line-width");
    this.clipboardManager = new ClipboardManager(app, owner);
    this.dynamic = new Compartment();
    this.cm = new EditorView({ parent: this.editorEl });
    this.editor = new CodeMirrorEditor(this.cm);
    this.cm.contentDOM.cmView ??= { view: this.cm };
  }
  get file() { return this.owner?.file ?? null; }
  get activeCM() { return this.cm; }
  #built = false;
  #state(doc) { return EditorState.create({ doc, extensions: [this.dynamic.of(this.getDynamicExtensions()), this.buildLocalExtensions(), this.getLocalExtensions()] }); }
  getDynamicExtensions() { return [...this.app.workspace.editorExtensions]; }
  getLocalExtensions() { return []; }
  buildLocalExtensions() {
    const { workspace } = this.app;
    return [
      editorInfoField.init(() => this.owner), editorEditorField.init(() => this.cm), editorLivePreviewField.init(() => !this.sourceMode), livePreviewState,
      history(), drawSelection(), EditorState.allowMultipleSelections.of(true), EditorView.lineWrapping, search(),
      language, highlighting, this.sourceMode ? [] : livePreview(() => ({ app: this.app, file: this.file })),
      keymap.of([{ key: "Enter", run: continueList }, ...defaultKeymap, ...historyKeymap]),
      EditorView.contentAttributes.of({ spellcheck: "true" }),
      EditorView.domEventHandlers({
        contextmenu: (e) => { const m = new Menu(); workspace.trigger("editor-menu", m, this.editor, this.owner); if (m.items.length) { e.preventDefault(); m.showAtMouseEvent(e); } },
        paste: (e) => this.clipboardManager.handlePaste(e),
        drop: (e) => this.clipboardManager.handleDrop(e),
        dragover: (e) => { this.clipboardManager.handleDragOver(e); },
      }),
      EditorView.updateListener.of((u) => { if (this.editor) this.onUpdate(u, u.docChanged && !this.loading); }),
    ];
  }
  onUpdate(update, changed) {
    if (changed) { this.owner?.requestSave?.(); this.app.workspace.trigger("editor-change", this.editor, this.owner); }
    if (!this.loading && (update.docChanged || update.selectionSet)) this.app.workspace.editorSuggest.trigger(this.editor, this.file);
  }
  updateOptions() { if (this.#built) this.cm.dispatch({ effects: [this.dynamic.reconfigure(this.getDynamicExtensions()), refreshBlocks.of(null)] }); }
  get() { return this.editor.getValue(); }
  set(text, clear) {
    this.loading = true;
    // A new document also gets a new undo history.
    try {
      if (clear || !this.#built) { this.#built = true; this.cm.setState(this.#state(text)); } else this.editor.setValue(text);
    } finally { this.loading = false; }
  }
  clear() { this.set("", true); }
  focus() { this.editor.focus(); }
  show() { this.editorEl.show(); }
  hide() { this.editorEl.hide(); }
  getSelection() { return this.editor.getSelection(); }
  getScroll() { return this.editor.getScrollInfo().top; }
  applyScroll(v) { this.editor.scrollTo(0, v); }
  getFoldInfo() { return null; }
  applyFoldInfo() {}
  onResize() { this.cm.requestMeasure(); }
  resetSyntaxHighlighting() { this.updateOptions(); }
  updateBottomPadding() {}
  onMenu() {}
  /** The name the editor had in early versions of the API. */
  get cmEditor() { return this.editor; }
  toggleSource() { this.setSource(!this.sourceMode); }
  setSource(v) { if (v === this.sourceMode) return; this.sourceMode = v; this.editorEl.toggleClass("is-live-preview", !v); if (this.#built) this.set(this.get(), true); }
  triggerClickableToken(token, newLeaf) { return this.app.workspace.openLinkText(token.text, this.file?.path ?? "", newLeaf); }
  editTableCell() { return null; }
  destroyTableCell() {}
  onunload() { this.destroy(); }
  destroy() { this.cm.destroy(); this.editorEl.remove(); }
}
class MarkdownEditModeBase extends EmbeddableMarkdownEditor {}
export class MarkdownEditView extends MarkdownEditModeBase {}
class EmbeddedEditMode extends MarkdownEditModeBase {}

/** What `embedRegistry` creates for a note shown inside another. */
export class MarkdownEmbed extends Component {
  editable = false; editMode = null; text = "";
  constructor(info, file, subpath) { super(); this.app = info.app; this.containerEl = info.containerEl; this.file = file; this.subpath = subpath; }
  get editor() { return this.editMode?.editor ?? null; }
  async loadFile() {
    if (!this.file) return;
    const text = await this.app.vault.cachedRead(this.file), part = this.subpath && resolveSubpath(this.app.metadataCache.getFileCache(this.file), this.subpath);
    this.text = part ? text.slice(part.start.offset, part.end?.offset) : text;
    await MarkdownRenderer.render(this.app, this.text, this.containerEl, this.file.path, this);
  }
  showEditor() { if (this.editable && !this.editMode) { this.editMode = this.addChild(new EmbeddedEditMode(this.app, this.containerEl, this)); this.editMode.set(this.text, true); } }
  showPreview() { if (this.editMode) { this.removeChild(this.editMode); this.editMode = null; } }
  requestSave() {}
  set(text) { this.text = text; this.editMode?.set(text, true); }
  // The editor exists as soon as `showEditor` returns, even if this was never loaded.
  unload() { if (this.editMode && !this._loaded) this.editMode.destroy(); super.unload(); }
}

export class MarkdownView extends TextFileView {
  hoverPopover = null; icon = "lucide-file";
  constructor(leaf) {
    super(leaf);
    this.metadataEditor = { rendered: [], properties: [], containerEl: createDiv("metadata-container"), contentEl: createDiv("metadata-content"), propertyListEl: createDiv("metadata-properties"), addPropertyButtonEl: createDiv("metadata-add-button"), owner: this, app: this.app, synchronize() {}, save() {}, focusProperty() {} };
    this.metadataEditor.containerEl.append(this.metadataEditor.contentEl);
    this.inlineTitleEl = createDiv("inline-title");
    this.editMode = this.sourceMode = this.currentMode = this.addChild(new MarkdownEditView(this.app, this.contentEl, this));
    this.editMode.set("", true);
    this.sourceEl = this.editMode.editorEl;
    this.editor = this.editMode.editor;
    this.previewMode = this.addChild(new MarkdownPreviewView(this));
    this.modes = { source: this.editMode, preview: this.previewMode };
    this.previewMode.containerEl.parentElement.hide();
  }
  updateOptions() { this.editMode.updateOptions(); }
  getViewType() { return "markdown"; }
  getMode() { return this.currentMode.type; }
  getViewData() { return this.editMode.get(); }
  setViewData(text, clear) { this.editMode.set(text, clear); this.previewMode.set(text); }
  clear() { this.setViewData("", true); }
  canAcceptExtension(e) { return e === "md"; }
  getState() { return { ...super.getState(), mode: this.getMode(), source: this.editMode.sourceMode }; }
  async setState(state, result) {
    await super.setState(state, result);
    if (typeof state?.source === "boolean") this.editMode.setSource(state.source);
    if (state?.mode && state.mode !== this.getMode()) await this.setMode(this.modes[state.mode]);
  }
  async setMode(mode) {
    this.currentMode = mode;
    const preview = mode === this.previewMode;
    this.sourceEl.toggle(!preview);
    this.previewMode.containerEl.parentElement.toggle(preview);
    if (preview) { this.previewMode.text = this.getViewData(); await this.previewMode.rerender(); }
    this.app.workspace.trigger("layout-change");
  }
  toggleMode() { return this.setMode(this.getMode() === "preview" ? this.editMode : this.previewMode); }
  setEphemeralState(s) {
    if (s?.line != null) { const at = { line: s.line, ch: 0 }; this.editor.setCursor(at); this.editor.scrollIntoView({ from: at, to: at }, true); }
    if (s?.focus) this.editor.focus();
  }
  getSelection() { return this.editor.getSelection(); }
  showSearch() { openSearchPanel(this.editor.cm); }
  onResize() { this.editor.refresh(); }
}
class EmptyView extends ItemView { getViewType() { return "empty"; } getDisplayText() { return "New tab"; } }

// Layout ------------------------------------------------------------------------------
export class WorkspaceItem extends Events {
  constructor(workspace) { super(); this.app = workspace.app ?? workspace; this.workspace = this.app.workspace ?? workspace; this.parent = null; this.id = crypto.randomUUID().replaceAll("-", "").slice(0, 16); }
  get parentSplit() { return this.parent; }
  set parentSplit(v) { this.parent = v; }
  getRoot() { let i = this; while (i.parent) i = i.parent; return i; }
  getContainer() { return this.app.workspace.rootSplit; }
}
export class WorkspaceParent extends WorkspaceItem {
  children = [];
  constructor(workspace, cls = "") { super(workspace); this.containerEl = createDiv(cls); }
  /** A negative place means the end. */
  insertChild(i, c) { if (i < 0) i = this.children.length; this.children.splice(i, 0, c); c.parent = this; this.containerEl.insertBefore(c.containerEl, this.children[i + 1]?.containerEl ?? null); }
  replaceChild(i, c) { const old = this.children[i]; if (old) this.removeChild(old); this.insertChild(i, c); }
  removeChild(c) { this.children.remove(c); c.containerEl.detach(); }
}
export class WorkspaceSplit extends WorkspaceParent {
  constructor(workspace, direction = "vertical", cls = "") { super(workspace, `workspace-split mod-${direction} ${cls}`.trim()); this.direction = direction; }
  setDirection(d) { this.containerEl.removeClass(`mod-${this.direction}`); this.containerEl.addClass(`mod-${d}`); this.direction = d; }
}
export class WorkspaceContainer extends WorkspaceSplit { win = window; doc = document; component = Object.assign(new Component(), { _loaded: true }); }
export class WorkspaceRoot extends WorkspaceContainer {}
export class WorkspaceFloating extends WorkspaceParent {}
export class WorkspaceWindow extends WorkspaceContainer {}
export class WorkspaceMobileDrawer extends WorkspaceParent {}
export class WorkspaceSidedock extends WorkspaceSplit {
  collapsed = true;
  toggle() { this.collapsed ? this.expand() : this.collapse(); }
  collapse() { this.collapsed = true; this.containerEl.addClass("is-sidedock-collapsed"); this.app.workspace.trigger("layout-change"); }
  expand() { this.collapsed = false; this.containerEl.removeClass("is-sidedock-collapsed"); this.app.workspace.trigger("layout-change"); }
}
export class WorkspaceTabs extends WorkspaceParent {
  currentTab = 0;
  tabHeaderContainerEl = createDiv("workspace-tab-header-container");
  constructor(workspace) { super(workspace, "workspace-tabs"); this.containerEl.prepend(this.tabHeaderContainerEl); }
  insertChild(i, c) { if (i < 0) i = this.children.length; this.children.splice(i, 0, c); c.parent = this; this.containerEl.appendChild(c.containerEl); this.tabHeaderContainerEl.insertBefore(c.tabHeaderEl, this.tabHeaderContainerEl.children[i] ?? null); }
  selectTabIndex(i) { const leaf = this.children[Math.min(i, this.children.length - 1)]; if (leaf) this.selectTab(leaf); }
  selectTab(leaf) {
    this.currentTab = Math.max(0, this.children.indexOf(leaf));
    this.children.forEach((c, i) => { c.containerEl.toggle(i === this.currentTab); c.tabHeaderEl.toggleClass("is-active", i === this.currentTab); });
  }
}
export class WorkspaceRibbon {
  items = [];
  constructor(ws, side) { this.containerEl = ws.containerEl.createDiv(`workspace-ribbon side-dock-ribbon mod-${side}`); this.ribbonItemsEl = this.containerEl.createDiv("side-dock-actions"); }
  addRibbonItemButton(id, icon, title, fn) {
    const el = this.ribbonItemsEl.createDiv({ cls: "clickable-icon side-dock-ribbon-action", attr: { "aria-label": title } });
    setIcon(el, icon);
    el.addEventListener("click", fn);
    this.items.push({ id, icon, title, callback: fn, buttonEl: el, hidden: false });
    return el;
  }
  addRibbonItem(id, icon, title, fn) { return this.addRibbonItemButton(id, icon, title, fn); }
  onChange() { for (const i of this.items) i.buttonEl.toggle(!i.hidden); }
  removeRibbonAction(title) { for (const i of this.items.filter((i) => i.title === title)) { i.buttonEl.remove(); this.items.remove(i); } }
}
/** Offers notes while a `[[link` is typed. Plugins look for this one in the first place. */
class LinkSuggest extends EditorSuggest {
  limit = 20;
  onTrigger(cursor, editor) {
    const typed = /\[\[([^\[\]|#^]*)$/.exec(editor.getLine(cursor.line).slice(0, cursor.ch));
    return typed && { start: { line: cursor.line, ch: cursor.ch - typed[1].length }, end: cursor, query: typed[1] };
  }
  getSuggestions({ query }) {
    const files = this.app.vault.getFiles(), text = (f) => (f.extension === "md" ? f.path.slice(0, -3) : f.path);
    if (!query.trim()) return files.sort((a, b) => b.stat.mtime - a.stat.mtime).slice(0, this.limit).map((file) => ({ type: "file", file, path: text(file), match: null }));
    const search = prepareFuzzySearch(query.trim()), found = [];
    for (const file of files) { const match = search(text(file)); if (match) found.push({ type: "file", file, path: text(file), match }); }
    return found.sort((a, b) => b.match.score - a.match.score).slice(0, this.limit);
  }
  renderSuggestion(s, el) { renderResults(el, s.path, s.match); }
  selectSuggestion(s) {
    const { editor, start, end, file } = this.context, text = `${this.app.metadataCache.fileToLinktext(s.file, file?.path ?? "")}]]`;
    const closed = editor.getLine(end.line).startsWith("]]", end.ch);
    editor.replaceRange(text, start, { line: end.line, ch: end.ch + (closed ? 2 : 0) });
    editor.setCursor({ line: start.line, ch: start.ch + text.length });
    this.close();
  }
}
export class WorkspaceLeaf extends WorkspaceItem {
  hoverPopover = null; pinned = false; group = null;
  canNavigate() { return !this.pinned && (this.view?.navigation ?? true); }
  constructor(app, parent) {
    super(app);
    app = this.app;
    this.containerEl = createDiv("workspace-leaf");
    this.tabHeaderEl = createDiv("workspace-tab-header tappable");
    this.tabHeaderInnerIconEl = this.tabHeaderEl.createDiv("workspace-tab-header-inner-icon");
    this.tabHeaderInnerTitleEl = this.tabHeaderEl.createDiv("workspace-tab-header-inner-title");
    this.tabHeaderCloseEl = this.tabHeaderInnerCloseButtonEl = this.tabHeaderEl.createDiv({ cls: "workspace-tab-header-close", attr: { title: "Close (Ctrl+W)" } });
    setIcon(this.tabHeaderCloseEl, "x");
    this.tabHeaderCloseEl.addEventListener("click", (e) => { e.stopPropagation(); this.detach(); });
    this.tabHeaderEl.addEventListener("click", () => app.workspace.setActiveLeaf(this, { focus: true }));
    this.view = new EmptyView(this);
    this.containerEl.appendChild(this.view.containerEl);
    if (parent) { parent.insertChild(parent.children.length, this); parent.selectTab?.(this); }
  }
  get isDeferred() { return false; }
  async loadIfDeferred() {}
  async open(view) {
    await this.view.close();
    this.view = view;
    await view.open(this.containerEl);
    this.updateHeader();
    return view;
  }
  updateHeader() { setIcon(this.tabHeaderInnerIconEl, this.getIcon()); this.tabHeaderInnerTitleEl.setText(this.getDisplayText()); this.tabHeaderEl.setAttrs({ "data-type": this.view.getViewType(), "aria-label": this.getDisplayText() }); }
  async openFile(file, state) {
    const ws = this.app.workspace, type = ws.app.viewRegistry.getTypeByExtension(file.extension) ?? "markdown";
    await this.setViewState({ type, state: { ...state?.state, file: file.path }, active: state?.active ?? true }, state?.eState);
    ws.noteOpened(this, file);
  }
  getViewState() { return { type: this.view.getViewType(), state: this.view.getState(), icon: this.getIcon(), title: this.getDisplayText(), pinned: this.pinned || undefined }; }
  async setViewState(state, eState) {
    const ws = this.app.workspace;
    if (state.type !== this.view.getViewType()) {
      const make = this.app.viewRegistry.getViewCreatorByType(state.type);
      await this.open(make ? make(this) : new EmptyView(this));
    }
    await this.view.setState(state.state ?? {}, { history: false });
    if (eState) this.view.setEphemeralState(eState);
    if (state.pinned != null) this.setPinned(state.pinned);
    this.updateHeader();
    if (state.active) ws.setActiveLeaf(this);
    ws.trigger("layout-change");
  }
  getEphemeralState() { return this.view.getEphemeralState(); }
  setEphemeralState(s) { this.view.setEphemeralState(s); }
  togglePinned() { this.setPinned(!this.pinned); }
  setPinned(v) { if (v !== this.pinned) { this.pinned = v; this.trigger("pinned-change", v); } }
  setGroupMember(o) { this.setGroup((o.group ??= o.id)); }
  setGroup(g) { this.group = g; this.trigger("group-change", g); }
  getIcon() { return this.view.getIcon(); }
  getDisplayText() { return this.view.getDisplayText(); }
  onResize() { this.view.onResize(); }
  rebuildView() { return this.setViewState({ ...this.getViewState(), type: "empty" }).then(() => {}); }
  detach() {
    const parent = this.parent, ws = this.app.workspace;
    this.view.close().catch(reportError);
    parent?.removeChild(this);
    this.tabHeaderEl.detach();
    if (parent?.children.length) parent.selectTab?.(parent.children[Math.min(parent.currentTab, parent.children.length - 1)]);
    this.parent = null;
    if (ws.activeLeaf === this) ws.setActiveLeaf(ws.getMostRecentLeaf());
    ws.trigger("layout-change");
  }
}

export class Workspace extends Events {
  layoutReady = false; activeLeaf = null; editorExtensions = [];
  #ready = []; #recent = []; #files = [];
  requestSaveLayout = debounce(() => {}, 2000);
  constructor(app) {
    super();
    this.app = app; this.scope = app.scope;
    this.containerEl = createDiv("workspace");
    this.leftRibbon = new WorkspaceRibbon(this, "left");
    const dock = (C, direction, cls) => { const s = new C(this, direction, cls); this.containerEl.appendChild(s.containerEl); s.tabs = new WorkspaceTabs(this); s.insertChild(0, s.tabs); return s; };
    this.leftSplit = dock(WorkspaceSidedock, "horizontal", "mod-left-split");
    this.rootSplit = dock(WorkspaceRoot, "vertical", "mod-root");
    this.rightSplit = dock(WorkspaceSidedock, "horizontal", "mod-right-split");
    this.rightRibbon = new WorkspaceRibbon(this, "right");
    window.addEventListener("resize", () => { this.iterateAllLeaves((l) => l.onResize()); this.trigger("resize"); });
    this.floatingSplit = new WorkspaceFloating(this, "workspace-floating");
    const suggests = [new LinkSuggest(app)];
    this.editorSuggest = {
      suggests,
      addSuggest: (s) => suggests.push(s), removeSuggest: (s) => { suggests.remove(s); s.close(); },
      trigger: (editor, file) => { let taken = false; for (const s of suggests) { if (taken) s.close(); else taken = s.trigger(editor, file); } },
      close: () => suggests.forEach((s) => s.close()),
    };
  }
  /** Plugins set this while one of their own editors has the focus. */
  #ownEditor = null;
  get activeEditor() { const v = this.activeLeaf?.view; return this.#ownEditor ?? (v instanceof MarkdownView ? v : null); }
  set activeEditor(v) { this.#ownEditor = v; }
  onLayoutReady(fn) { this.layoutReady ? queueMicrotask(() => this.#run(fn)) : this.#ready.push(fn); }
  async #run(fn) { try { await fn(); } catch (e) { reportError(e); } }
  async setReady() { this.layoutReady = true; for (const fn of this.#ready.splice(0)) this.#run(fn); this.trigger("layout-ready"); this.trigger("layout-change"); }
  getLayout() { return { main: { id: this.rootSplit.id, type: "split", children: [] }, active: this.activeLeaf?.id, lastOpenFiles: this.getLastOpenFiles() }; }
  async changeLayout() {}
  async clearLayout() { const all = []; this.iterateRootLeaves((l) => { all.push(l); }); for (const l of all) l.detach(); }
  onLayoutChange() { this.trigger("layout-change"); }
  createLeafInParent(parent, index) { const l = new WorkspaceLeaf(this.app); (parent.tabs ?? parent).insertChild(index, l); return l; }
  createLeafInTabGroup(group) { return new WorkspaceLeaf(this.app, group ?? this.rootSplit.tabs); }
  createLeafBySplit(leaf, direction, before) {
    const tabs = new WorkspaceTabs(this), split = leaf.parent?.parent ?? this.rootSplit;
    split.insertChild(split.children.indexOf(leaf.parent) + (before ? 0 : 1), tabs);
    return new WorkspaceLeaf(this.app, tabs);
  }
  splitActiveLeaf(d) { return this.activeLeaf ? this.createLeafBySplit(this.activeLeaf, d) : this.getLeaf(true); }
  splitLeafOrActive(leaf, d) { return leaf ? this.createLeafBySplit(leaf, d) : this.splitActiveLeaf(d); }
  async duplicateLeaf(leaf, type) { const l = this.getLeaf(type === false ? "split" : type ?? "split"); await l.setViewState(leaf.getViewState()); return l; }
  getUnpinnedLeaf() { return this.getLeaf(false); }
  getLeaf(kind, direction) {
    if (kind === "split") return this.splitActiveLeaf(direction);
    const recent = this.getMostRecentLeaf();
    return kind || !recent || recent.pinned ? new WorkspaceLeaf(this.app, this.rootSplit.tabs) : recent;
  }
  // There is one window, so pop-outs open as tabs.
  openPopoutLeaf() { return this.getLeaf("tab"); }
  moveLeafToPopout() { return this.rootSplit; }
  getLeftLeaf(split) { return this.#sideLeaf(this.leftSplit, split); }
  getRightLeaf(split) { return this.#sideLeaf(this.rightSplit, split); }
  #sideLeaf(dock) { return new WorkspaceLeaf(this.app, dock.tabs); }
  async ensureSideLeaf(type, side, { active, reveal, state } = {}) {
    let leaf = this.getLeavesOfType(type)[0];
    if (!leaf) { leaf = side === "left" ? this.getLeftLeaf() : this.getRightLeaf(); await leaf.setViewState({ type, state }); }
    if (reveal ?? true) await this.revealLeaf(leaf);
    if (active) this.setActiveLeaf(leaf, { focus: true });
    return leaf;
  }
  setActiveLeaf(leaf, params, focus) {
    if (typeof params === "object") focus = params?.focus;
    if (leaf) { this.#recent.remove(leaf); this.#recent.unshift(leaf); leaf.parent?.selectTab?.(leaf); leaf.updateHeader(); }
    const changed = leaf !== this.activeLeaf;
    this.#ownEditor = null;
    this.activeLeaf?.containerEl.removeClass("mod-active");
    this.activeLeaf = leaf ?? null;
    leaf?.containerEl.addClass("mod-active");
    if (focus) leaf?.view.setEphemeralState({ focus: true });
    if (changed) { this.trigger("active-leaf-change", this.activeLeaf); if (leaf?.view instanceof FileView || !leaf) this.trigger("file-open", this.getActiveFile()); }
  }
  noteOpened(leaf, file) { this.#files.remove(file.path); this.#files.unshift(file.path); this.#files.length = Math.min(50, this.#files.length); if (leaf === this.activeLeaf) this.trigger("file-open", file); }
  async openLinkText(text, source, newLeaf, state) {
    const [path, ...sub] = text.split("#"), subpath = sub.join("#");
    let file = this.app.metadataCache.getFirstLinkpathDest(path, source);
    file ??= await this.app.vault.create(/\.\w+$/.test(path) ? path : path + ".md", "");
    const leaf = this.getLeaf(newLeaf ?? false);
    await leaf.openFile(file, state);
    const heading = subpath && this.app.metadataCache.getFileCache(file)?.headings?.find((h) => h.heading === subpath);
    if (heading) leaf.view.setEphemeralState({ line: heading.position.start.line });
  }
  #walk(item, fn) { if (item instanceof WorkspaceLeaf) return fn(item); for (const c of [...(item.children ?? [])]) if (this.#walk(c, fn)) return true; }
  iterateRootLeaves(fn) { this.#walk(this.rootSplit, (l) => { fn(l); }); }
  iterateCodeMirrors() {}
  leftSidebarToggleButtonEl = createDiv({ cls: "sidebar-toggle-button mod-left" }); rightSidebarToggleButtonEl = createDiv({ cls: "sidebar-toggle-button mod-right" });
  iterateAllLeaves(fn) { for (const s of [this.rootSplit, this.leftSplit, this.rightSplit]) this.#walk(s, (l) => { fn(l); }); }
  iterateLeaves(a, b) { const [fn, item] = typeof a === "function" ? [a, b] : [b, a]; return !!this.#walk(item, fn); }
  /** For CodeMirror 5 editors, of which there are none. */
  getLeavesOfType(type) { const r = []; this.iterateAllLeaves((l) => { if (l.view.getViewType() === type) r.push(l); }); return r; }
  detachLeavesOfType(type) { for (const l of this.getLeavesOfType(type)) l.detach(); }
  getLeafById(id) { let r = null; this.iterateAllLeaves((l) => { if (l.id === id) r = l; }); return r; }
  getGroupLeaves(g) { const r = []; this.iterateAllLeaves((l) => { if (l.group === g) r.push(l); }); return r; }
  getMostRecentLeaf(root = this.rootSplit) { return this.#recent.find((l) => l.parent && l.getRoot() === root) ?? root.tabs?.children[0] ?? null; }
  getActiveViewOfType(C) { const v = this.activeLeaf?.view; return v instanceof C ? v : null; }
  getActiveFileView() { return this.getActiveViewOfType(FileView); }
  getActiveFile() { return this.activeLeaf?.view.file ?? this.getMostRecentLeaf()?.view.file ?? null; }
  async revealLeaf(leaf) { const root = leaf.getRoot(); if (root.collapsed) root.expand(); leaf.parent?.selectTab?.(leaf); }
  getLastOpenFiles() { return [...this.#files]; }
  getRecentFiles({ showMarkdown = true, showCanvas = true, showNonImageAttachments = true, showImages = true, maxCount = 10 } = {}) {
    const image = /\.(png|jpe?g|gif|svg|webp|avif|bmp)$/i;
    return this.#files.filter((p) => (p.endsWith(".md") ? showMarkdown : p.endsWith(".canvas") ? showCanvas : image.test(p) ? showImages : showNonImageAttachments)).slice(0, maxCount);
  }
  get recentFileTracker() { return { getLastOpenFiles: () => this.getLastOpenFiles(), getRecentFiles: () => this.getLastOpenFiles(), lastOpenFiles: this.#files }; }
  updateOptions() { this.iterateAllLeaves((l) => l.view instanceof MarkdownView && l.view.updateOptions()); }
  handleLinkContextMenu(menu, text, source) { const f = this.app.metadataCache.getFirstLinkpathDest(text.split("#")[0], source); if (f) this.trigger("file-menu", menu, f, "link-context-menu"); return !!f; }
  hoverLinkSources = {};
  registerHoverLinkSource(id, info) { this.hoverLinkSources[id] = info; }
  unregisterHoverLinkSource(id) { delete this.hoverLinkSources[id]; }
  protocolHandlers = new Map();
  registerObsidianProtocolHandler(action, fn) { this.protocolHandlers.set(action, fn); }
  unregisterObsidianProtocolHandler(action) { this.protocolHandlers.delete(action); }
}
export { StateEffect, TFile };
