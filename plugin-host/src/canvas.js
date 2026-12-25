// The canvas view, reading and writing the open JSON Canvas format (jsoncanvas.org).
import { Component } from "./base.js";
import { Menu, setIcon } from "./ui.js";
import { MarkdownRenderer } from "./markdown.js";
import { TextFileView, MarkdownEmbed } from "./workspace.js";

const COLORS = ["#e05252", "#e0883e", "#d8b93c", "#4fae62", "#45a8b0", "#8d6fd1"];
const colorOf = (c) => (!c ? "" : /^[1-6]$/.test(c) ? COLORS[c - 1] : c);
const newId = () => crypto.randomUUID().replaceAll("-", "").slice(0, 16);
const SIDES = { top: [0, -1], right: [1, 0], bottom: [0, 1], left: [-1, 0] };
const svg = (name, attributes = {}) => { const el = document.createElementNS("http://www.w3.org/2000/svg", name); for (const [k, v] of Object.entries(attributes)) el.setAttribute(k, v); return el; };

class CanvasNode extends Component {
  isEditing = false; child = null;
  constructor(canvas, data) {
    super();
    this.canvas = canvas; this.app = canvas.app;
    this.nodeEl = createDiv("canvas-node");
    this.containerEl = this.nodeEl.createDiv("canvas-node-container");
    this.contentEl = this.containerEl.createDiv("canvas-node-content");
    // Until a node is selected, its content must not take the pointer.
    this.contentBlockerEl = this.nodeEl.createDiv("canvas-node-content-blocker");
    this.resizeEl = this.nodeEl.createDiv("canvas-node-resizer");
    this.setData(data);
  }
  get id() { return this.data.id; }
  get x() { return this.data.x; }
  get y() { return this.data.y; }
  get width() { return this.data.width; }
  get height() { return this.data.height; }
  get color() { return this.data.color ?? ""; }
  setData(data) { this.data = { ...data }; this.#place(); }
  /** Unknown fields are kept, so files from other programs survive. */
  getData() { return { ...this.data }; }
  getBBox() { return { minX: this.x, minY: this.y, maxX: this.x + this.width, maxY: this.y + this.height }; }
  #place() {
    const { x, y, width, height } = this.data;
    Object.assign(this.nodeEl.style, { transform: `translate(${x}px, ${y}px)`, width: `${width}px`, height: `${height}px` });
    this.nodeEl.toggleClass("is-themed", !!this.data.color);
    this.nodeEl.style.setProperty("--canvas-color", colorOf(this.data.color) || null);
  }
  moveTo({ x, y }) { this.moveAndResize({ x, y, width: this.width, height: this.height }); }
  resize({ width, height }) { this.moveAndResize({ x: this.x, y: this.y, width, height }); }
  moveAndResize(box) { Object.assign(this.data, Object.fromEntries(Object.entries(box).map(([k, v]) => [k, Math.round(v)]))); this.#place(); this.canvas.redrawEdges(this); }
  setColor(color) { if (color) this.data.color = color; else delete this.data.color; this.#place(); this.canvas.requestSave(); }
  focus() { this.canvas.selectOnly(this); }
  render() { if (!this._loaded) this.load(); return this.draw(); }
  async draw() {}
  startEditing() {}
  destroy() { this.unload(); this.nodeEl.remove(); }
}
class TextNode extends CanvasNode {
  get text() { return this.data.text ?? ""; }
  setText(text) { this.data.text = text; this.canvas.requestSave(); return this.draw(); }
  async draw() {
    this.contentEl.empty();
    const el = this.contentEl.createDiv("markdown-preview-view markdown-rendered");
    await MarkdownRenderer.render(this.app, this.text, el, this.canvas.view.file?.path ?? "", this);
  }
  startEditing() {
    if (this.isEditing || this.canvas.readonly) return;
    this.isEditing = true;
    this.contentEl.empty();
    this.child = new MarkdownEmbed({ app: this.app, containerEl: this.contentEl }, this.canvas.view.file, "");
    Object.assign(this.child, { editable: true, text: this.text, requestSave: () => { this.data.text = this.child.editMode.get(); this.canvas.requestSave(); } });
    this.child.showEditor();
    this.child.editMode.focus();
    this.child.editMode.cm.contentDOM.addEventListener("blur", () => this.stopEditing(), { once: true });
  }
  stopEditing() {
    if (!this.isEditing) return;
    this.isEditing = false;
    this.data.text = this.child.editMode.get();
    this.child.unload();
    this.child = null;
    this.draw().catch(reportError);
  }
}
class FileNode extends CanvasNode {
  get file() { return this.app.vault.getFileByPath(this.data.file ?? ""); }
  get filePath() { return this.data.file; }
  setFilePath(path, subpath) { this.data.file = path; if (subpath) this.data.subpath = subpath; else delete this.data.subpath; }
  async draw() {
    const { file } = this;
    this.contentEl.empty();
    this.labelEl ??= this.nodeEl.createDiv("canvas-node-label");
    this.labelEl.setText(file?.basename ?? this.data.file);
    if (!file) return void this.contentEl.createDiv({ cls: "canvas-node-missing", text: "This file is not in the vault" });
    if (/^(png|jpe?g|gif|svg|webp|avif|bmp)$/i.test(file.extension)) return void this.contentEl.createEl("img", { attr: { src: this.app.vault.getResourcePath(file) } });
    const create = this.app.embedRegistry.getEmbedCreator(file);
    if (!create) return void this.contentEl.createDiv({ cls: "canvas-node-missing", text: file.name });
    const el = this.contentEl.createDiv("markdown-embed markdown-preview-view markdown-rendered");
    this.child = this.addChild(create({ app: this.app, containerEl: el, sourcePath: this.canvas.view.file?.path ?? "", depth: 1, showInline: true }, file, this.data.subpath ?? ""));
    await this.child.loadFile();
  }
}
class LinkNode extends CanvasNode {
  async draw() { this.contentEl.empty(); this.contentEl.createEl("a", { cls: "external-link", text: this.data.url, href: this.data.url }); }
}
class GroupNode extends CanvasNode {
  constructor(canvas, data) { super(canvas, data); this.nodeEl.addClass("canvas-node-group"); }
  get label() { return this.data.label ?? ""; }
  setLabel(label) { this.data.label = label; this.canvas.requestSave(); return this.draw(); }
  async draw() { this.labelEl ??= this.nodeEl.createDiv("canvas-group-label"); this.labelEl.setText(this.label); }
}
const NODES = { text: TextNode, file: FileNode, link: LinkNode, group: GroupNode };

class CanvasEdge {
  constructor(canvas, data) {
    this.canvas = canvas; this.data = { ...data };
    this.lineGroupEl = svg("g", { class: "canvas-edge" });
    this.path = { display: this.lineGroupEl.appendChild(svg("path", { class: "canvas-display-path" })), interaction: this.lineGroupEl.appendChild(svg("path", { class: "canvas-interaction-path" })) };
  }
  get id() { return this.data.id; }
  get from() { return { node: this.canvas.nodes.get(this.data.fromNode), side: this.data.fromSide ?? "right", end: this.data.fromEnd ?? "none" }; }
  get to() { return { node: this.canvas.nodes.get(this.data.toNode), side: this.data.toSide ?? "left", end: this.data.toEnd ?? "arrow" }; }
  getData() { return { ...this.data }; }
  render() {
    const { from, to } = this;
    if (!from.node || !to.node) return;
    const point = ({ node, side }) => { const [dx, dy] = SIDES[side]; return [node.x + (node.width * (1 + dx)) / 2, node.y + (node.height * (1 + dy)) / 2, dx, dy]; };
    const [x1, y1, ax, ay] = point(from), [x2, y2, bx, by] = point(to), bend = Math.min(200, Math.max(40, Math.hypot(x2 - x1, y2 - y1) / 2));
    const d = `M${x1},${y1} C${x1 + ax * bend},${y1 + ay * bend} ${x2 + bx * bend},${y2 + by * bend} ${x2},${y2}`;
    for (const p of Object.values(this.path)) p.setAttribute("d", d);
    this.path.display.setAttribute("stroke", colorOf(this.data.color) || "currentColor");
    for (const [name, end] of [["marker-start", from.end], ["marker-end", to.end]]) this.path.display.setAttribute(name, end === "arrow" ? "url(#canvas-arrow)" : "none");
    this.labelEl ??= this.data.label ? this.canvas.canvasEl.createDiv("canvas-path-label") : null;
    this.labelEl?.setText(this.data.label ?? "");
    if (this.labelEl) this.labelEl.style.transform = `translate(${(x1 + x2) / 2}px, ${(y1 + y2) / 2}px) translate(-50%, -50%)`;
  }
  setColor(color) { if (color) this.data.color = color; else delete this.data.color; this.render(); this.canvas.requestSave(); }
  setLabel(label) { this.data.label = label; this.render(); this.canvas.requestSave(); }
  destroy() { this.lineGroupEl.remove(); this.labelEl?.remove(); }
}

export class Canvas extends Component {
  nodes = new Map(); edges = new Map(); selection = new Set(); readonly = false; x = 0; y = 0; zoom = 1; extra = {};
  constructor(view) {
    super();
    this.view = view; this.app = view.app;
    this.wrapperEl = view.contentEl.createDiv("canvas-wrapper");
    this.wrapperEl.tabIndex = -1;
    this.canvasEl = this.wrapperEl.createDiv("canvas");
    this.edgeContainerEl = this.canvasEl.appendChild(svg("svg", { class: "canvas-edges" }));
    const marker = svg("marker", { id: "canvas-arrow", viewBox: "0 0 10 10", refX: 9, refY: 5, markerWidth: 6, markerHeight: 6, orient: "auto-start-reverse" });
    marker.appendChild(svg("path", { d: "M0,0 L10,5 L0,10 z", fill: "context-stroke" }));
    this.edgeContainerEl.appendChild(svg("defs")).appendChild(marker);
    this.canvasControlsEl = this.wrapperEl.createDiv("canvas-controls");
    for (const [icon, title, fn] of [["plus", "Zoom in", () => this.zoomBy(1.25)], ["maximize", "Show everything", () => this.zoomToFit()], ["minus", "Zoom out", () => this.zoomBy(0.8)]]) {
      const el = this.canvasControlsEl.createDiv({ cls: "clickable-icon", attr: { "aria-label": title, title } });
      setIcon(el, icon); el.onclick = fn;
    }
    this.#listen();
  }
  requestSave() { this.view.requestSave(); }
  getData() { return { ...this.extra, nodes: [...this.nodes.values()].map((n) => n.getData()), edges: [...this.edges.values()].map((e) => e.getData()) }; }
  importData({ nodes = [], edges = [], ...extra }) {
    Object.assign(this.extra, extra);
    // Groups lie underneath, as the first ones drawn.
    for (const n of [...nodes].sort((a, b) => (b.type === "group") - (a.type === "group"))) this.#add(n);
    for (const e of edges) this.addEdge(e);
  }
  setData(data) { this.clear(); this.extra = {}; this.importData(data); }
  clear() { for (const n of this.nodes.values()) n.destroy(); for (const e of this.edges.values()) e.destroy(); this.nodes.clear(); this.edges.clear(); this.selection.clear(); }
  #add(data) {
    const node = new (NODES[data.type] ?? TextNode)(this, { id: newId(), ...data });
    this.nodes.set(node.id, node);
    this.canvasEl.appendChild(node.nodeEl);
    node.render().catch(reportError);
    return node;
  }
  #create(type, { pos = { x: 0, y: 0 }, size = { width: 400, height: type === "text" ? 160 : 400 }, position, save = true, focus = true }, data) {
    const node = this.#add({ id: newId(), type, x: Math.round(pos.x - (position === "center" ? size.width / 2 : 0)), y: Math.round(pos.y - (position === "center" ? size.height / 2 : 0)), ...size, ...data });
    if (focus) this.selectOnly(node);
    if (save) this.requestSave();
    return node;
  }
  createTextNode(o) { const n = this.#create("text", o, { text: o.text ?? "" }); if (o.focus ?? true) n.startEditing(); return n; }
  createFileNode(o) { return this.#create("file", o, { file: o.file?.path ?? "", ...(o.subpath ? { subpath: o.subpath } : {}) }); }
  createLinkNode(o) { return this.#create("link", o, { url: o.url }); }
  createGroupNode(o) { return this.#create("group", o, { label: o.label ?? "" }); }
  addNode(node) { this.nodes.set(node.id, node); this.canvasEl.appendChild(node.nodeEl); }
  addEdge(data) { const e = data instanceof CanvasEdge ? data : new CanvasEdge(this, { id: newId(), ...data }); this.edges.set(e.id, e); this.edgeContainerEl.appendChild(e.lineGroupEl); e.render(); return e; }
  getEdgesForNode(node) { return [...this.edges.values()].filter((e) => e.data.fromNode === node.id || e.data.toNode === node.id); }
  redrawEdges(node) { for (const e of this.getEdgesForNode(node)) e.render(); }
  removeNode(node) { for (const e of this.getEdgesForNode(node)) this.removeEdge(e); this.selection.delete(node); this.nodes.delete(node.id); node.destroy(); this.requestSave(); }
  removeEdge(edge) { this.selection.delete(edge); this.edges.delete(edge.id); edge.destroy(); this.requestSave(); }
  #mark(item, on) { (item.nodeEl ?? item.lineGroupEl).classList.toggle("is-focused", on); }
  select(item) { this.selection.add(item); this.#mark(item, true); }
  deselect(item) { this.selection.delete(item); this.#mark(item, false); }
  deselectAll() { for (const i of [...this.selection]) this.deselect(i); }
  selectOnly(item) { this.deselectAll(); this.select(item); }
  deleteSelection() { for (const i of [...this.selection]) i instanceof CanvasEdge ? this.edges.has(i.id) && this.removeEdge(i) : this.removeNode(i); }
  setReadonly(v) { this.readonly = v; }
  /** Shows the point (x, y) of the canvas in the middle. */
  setViewport(x, y, zoom) { Object.assign(this, { x, y, zoom: Math.min(4, Math.max(0.05, zoom)) }); const r = this.wrapperEl.getBoundingClientRect(); this.canvasEl.style.transform = `translate(${r.width / 2 - this.x * this.zoom}px, ${r.height / 2 - this.y * this.zoom}px) scale(${this.zoom})`; }
  zoomBy(factor) { this.setViewport(this.x, this.y, this.zoom * factor); }
  zoomToBbox({ minX, minY, maxX, maxY }) { const r = this.wrapperEl.getBoundingClientRect(); this.setViewport((minX + maxX) / 2, (minY + maxY) / 2, Math.min(1, r.width / (maxX - minX + 100), r.height / (maxY - minY + 100)) || 1); }
  zoomToFit() {
    const boxes = [...this.nodes.values()].map((n) => n.getBBox());
    if (boxes.length) this.zoomToBbox({ minX: Math.min(...boxes.map((b) => b.minX)), minY: Math.min(...boxes.map((b) => b.minY)), maxX: Math.max(...boxes.map((b) => b.maxX)), maxY: Math.max(...boxes.map((b) => b.maxY)) });
    else this.setViewport(0, 0, 1);
  }
  zoomToSelection() { const n = [...this.selection].find((i) => i.getBBox); if (n) this.zoomToBbox(n.getBBox()); }
  posFromClient({ x, y }) { const r = this.wrapperEl.getBoundingClientRect(); return { x: (x - r.left - r.width / 2) / this.zoom + this.x, y: (y - r.top - r.height / 2) / this.zoom + this.y }; }
  posFromEvt(e) { return this.posFromClient({ x: e.clientX, y: e.clientY }); }
  posCenter() { return { x: this.x, y: this.y }; }
  #itemAt(target) {
    const node = target.closest?.(".canvas-node"), edge = target.closest?.(".canvas-edge");
    return (node && [...this.nodes.values()].find((n) => n.nodeEl === node)) || (edge && [...this.edges.values()].find((e) => e.lineGroupEl === edge)) || null;
  }
  #listen() {
    const w = this.wrapperEl;
    w.addEventListener("wheel", (e) => {
      if (e.target.closest(".is-focused .canvas-node-content") && !e.ctrlKey) return;
      e.preventDefault();
      if (!e.ctrlKey) return this.setViewport(this.x + (e.shiftKey ? e.deltaY : e.deltaX) / this.zoom, this.y + (e.shiftKey ? 0 : e.deltaY) / this.zoom, this.zoom);
      // The point under the pointer stays where it is.
      const p = this.posFromEvt(e), old = this.zoom, zoom = Math.min(4, Math.max(0.05, old * Math.exp(-e.deltaY / 400)));
      this.setViewport(p.x - ((p.x - this.x) * old) / zoom, p.y - ((p.y - this.y) * old) / zoom, zoom);
    }, { passive: false });
    w.addEventListener("pointerdown", (e) => {
      if (e.button > 1 || e.target.closest(".canvas-controls")) return;
      const item = e.button ? null : this.#itemAt(e.target);
      if (item?.isEditing) return;
      if (item && !this.selection.has(item)) e.shiftKey ? this.select(item) : this.selectOnly(item);
      if (!item) { this.deselectAll(); w.focus(); }
      const resizing = e.target.closest(".canvas-node-resizer") && item, from = this.posFromEvt(e), start = { x: this.x, y: this.y, cx: e.clientX, cy: e.clientY };
      const moving = new Set([...this.selection].filter((i) => i instanceof CanvasNode));
      // What lies inside a group moves with it.
      for (const g of [...moving]) if (g instanceof GroupNode) for (const n of this.nodes.values()) if (n.x >= g.x && n.y >= g.y && n.x + n.width <= g.x + g.width && n.y + n.height <= g.y + g.height) moving.add(n);
      const boxes = new Map([...moving].map((n) => [n, { x: n.x, y: n.y, width: n.width, height: n.height }]));
      let moved = false;
      const move = (m) => {
        if (!moved && Math.hypot(m.clientX - start.cx, m.clientY - start.cy) < 4) return;
        moved = true;
        if (!item || e.button === 1) return this.setViewport(start.x - (m.clientX - start.cx) / this.zoom, start.y - (m.clientY - start.cy) / this.zoom, this.zoom);
        if (this.readonly) return;
        const p = this.posFromEvt(m), dx = p.x - from.x, dy = p.y - from.y;
        if (resizing) { const b = boxes.get(item); item.resize({ width: Math.max(80, b.width + dx), height: Math.max(40, b.height + dy) }); } else for (const [n, b] of boxes) n.moveTo({ x: b.x + dx, y: b.y + dy });
      };
      const up = () => { window.removeEventListener("pointermove", move); if (moved && item && !this.readonly) this.requestSave(); };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up, { once: true });
    });
    w.addEventListener("dblclick", (e) => {
      if (this.readonly || e.target.closest(".canvas-controls")) return;
      const item = this.#itemAt(e.target);
      if (!item) this.createTextNode({ pos: this.posFromEvt(e), position: "center" });
      else if (item instanceof FileNode && item.file) this.app.workspace.getLeaf("tab").openFile(item.file);
      else item.startEditing?.();
    });
    w.addEventListener("keydown", (e) => { if ((e.key === "Delete" || e.key === "Backspace") && !e.target.closest(".cm-editor,input,textarea") && !this.readonly) { this.deleteSelection(); e.preventDefault(); } });
    w.addEventListener("contextmenu", (e) => {
      const item = this.#itemAt(e.target), menu = new Menu();
      if (item?.isEditing) return;
      e.preventDefault();
      if (item) {
        if (!this.selection.has(item)) this.selectOnly(item);
        for (const [i, name] of ["Red", "Orange", "Yellow", "Green", "Cyan", "Purple"].entries()) menu.addItem((m) => m.setTitle(name).setIcon("palette").onClick(() => item.setColor(String(i + 1))));
        menu.addItem((m) => m.setTitle("No color").onClick(() => item.setColor("")));
        menu.addSeparator();
        menu.addItem((m) => m.setTitle("Delete").setIcon("trash-2").onClick(() => this.deleteSelection()));
        this.app.workspace.trigger(item instanceof CanvasEdge ? "canvas:edge-menu" : "canvas:node-menu", menu, item);
      } else {
        const pos = this.posFromEvt(e);
        menu.addItem((m) => m.setTitle("Add card").setIcon("sticky-note").onClick(() => this.createTextNode({ pos })));
        menu.addItem((m) => m.setTitle("Add group").setIcon("group").onClick(() => this.createGroupNode({ pos, label: "Group" })));
      }
      menu.showAtMouseEvent(e);
    });
  }
  onunload() { this.clear(); this.wrapperEl.remove(); }
}

export class CanvasView extends TextFileView {
  icon = "lucide-layout-dashboard";
  constructor(leaf) { super(leaf); this.canvas = this.addChild(new Canvas(this)); }
  getViewType() { return "canvas"; }
  canAcceptExtension(e) { return e === "canvas"; }
  getViewData() { return this.broken ?? JSON.stringify(this.canvas.getData(), null, "\t"); }
  setViewData(text, clear) {
    this.data = text; this.broken = null;
    try { this.canvas.setData(text.trim() ? JSON.parse(text) : {}); } catch (e) {
      // Kept as it is, so that a damaged file is never overwritten.
      this.broken = text; this.canvas.clear(); this.canvas.setReadonly(true);
      this.contentEl.createDiv({ cls: "canvas-node-missing", text: `This canvas could not be read: ${e.message}` });
    }
    // An untouched canvas is not worth rewriting only to change its layout.
    this.lastSavedData = this.getViewData();
    if (clear) requestAnimationFrame(() => this.canvas.zoomToFit());
  }
  clear() { this.canvas.clear(); }
  onResize() { this.canvas.setViewport(this.canvas.x, this.canvas.y, this.canvas.zoom); }
}
