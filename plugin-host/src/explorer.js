// The file list. Plugins add icons and colours to its items, so each item keeps its
// elements for as long as its file exists.
import { Menu, setIcon } from "./ui.js";
import { TFolder } from "./vault.js";
import { ItemView } from "./workspace.js";

const compare = (a, b) => (b.file instanceof TFolder) - (a.file instanceof TFolder) || a.file.name.localeCompare(b.file.name, undefined, { numeric: true });

class Item {
  collapsed = true;
  constructor(view, file) {
    this.view = view; this.file = file; this.info = { hidden: false };
    const folder = file instanceof TFolder, kind = folder ? "nav-folder" : "nav-file";
    this.el = createDiv(`tree-item ${kind}`);
    this.selfEl = this.titleEl = this.el.createDiv(`tree-item-self ${kind}-title is-clickable${folder ? " mod-collapsible" : ""}`);
    if (folder) {
      this.collapseEl = this.selfEl.createDiv("tree-item-icon collapse-icon");
      setIcon(this.collapseEl, "chevron-right");
      this.childrenEl = createDiv("tree-item-children nav-folder-children");
      this.vChildren = { children: [], _children: [] };
      this.el.addClass("is-collapsed");
    }
    this.innerEl = this.titleInnerEl = this.selfEl.createDiv(`tree-item-inner ${kind}-title-content`);
    if (!folder && !["md", "canvas"].includes(file.extension)) this.tagEl = this.selfEl.createDiv({ cls: "nav-file-tag", text: file.extension });
    this.updateTitle();
    this.selfEl.addEventListener("click", (e) => { if (folder) this.toggleCollapsed(); else view.app.workspace.getLeaf(e.ctrlKey ? "tab" : false).openFile(file); });
    this.selfEl.addEventListener("contextmenu", (e) => view.openFileContextMenu(e, this.selfEl));
  }
  updateTitle() { this.selfEl.setAttribute("data-path", this.file.path); this.innerEl.setText(this.file instanceof TFolder ? this.file.name || this.view.app.vault.getName() : this.file.basename); }
  getTitle() { return this.innerEl.textContent; }
  sort() {
    const items = this.file.children.map((f) => this.view.fileItems[f.path]).filter(Boolean).sort(compare);
    this.vChildren.children = this.vChildren._children = items;
    if (!this.collapsed) this.childrenEl.replaceChildren(...items.map((i) => i.el));
  }
  toggleCollapsed() { this.setCollapsed(!this.collapsed); }
  setCollapsed(v) {
    if (v === this.collapsed) return;
    this.collapsed = v;
    this.el.toggleClass("is-collapsed", v);
    // Items of closed folders stay out of the page, which keeps large vaults quick.
    if (v) { this.childrenEl.detach(); this.childrenEl.empty(); } else { this.sort(); this.el.appendChild(this.childrenEl); }
  }
}

export class FileExplorerView extends ItemView {
  icon = "lucide-folder-closed"; fileItems = {}; sortOrder = "alphabetical"; activeDom = null; ready = true;
  constructor(leaf) {
    super(leaf);
    this.headerDom = { navHeaderEl: this.contentEl.createDiv({ cls: "nav-header", text: this.app.vault.getName() }), navButtonsEl: createDiv("nav-buttons-container"), addNavButton: (icon, title, fn) => { const el = this.headerDom.navButtonsEl.createDiv({ cls: "clickable-icon nav-action-button", attr: { "aria-label": title } }); setIcon(el, icon); el.onclick = fn; return el; } };
    this.headerDom.navHeaderEl.appendChild(this.headerDom.navButtonsEl);
    this.navFileContainerEl = this.contentEl.createDiv("nav-files-container node-insert-event");
    this.tree = { containerEl: this.navFileContainerEl, infinityScroll: { rootEl: null, scrollEl: this.navFileContainerEl, invalidateAll() {}, compute() {} }, selectedDoms: new Set(), focusedItem: null, isAllCollapsed: () => Object.values(this.fileItems).every((i) => i.collapsed), setCollapseAll: (v) => { for (const i of Object.values(this.fileItems)) if (i.childrenEl && !i.file.isRoot()) i.setCollapsed(v); } };
  }
  getViewType() { return "file-explorer"; }
  getDisplayText() { return "Files"; }
  async onOpen() {
    const { vault, workspace } = this.app, root = vault.getRoot();
    const top = this.fileItems[root.path] = new Item(this, root);
    this.tree.infinityScroll.rootEl = top;
    for (const f of vault.getAllLoadedFiles()) if (f !== root) this.fileItems[f.path] = new Item(this, f);
    top.collapsed = false;
    top.childrenEl.addClass("mod-root");
    this.navFileContainerEl.appendChild(top.childrenEl);
    top.sort();
    this.registerEvent(vault.on("create", (f) => { this.fileItems[f.path] ??= new Item(this, f); this.#resort(f.parent); }));
    this.registerEvent(vault.on("delete", (f) => { const item = this.fileItems[f.path]; delete this.fileItems[f.path]; item?.el.remove(); this.requestSort(); }));
    this.registerEvent(vault.on("rename", (f, old) => { const item = this.fileItems[old]; delete this.fileItems[old]; if (item) { this.fileItems[f.path] = item; item.updateTitle(); } this.requestSort(); }));
    this.registerEvent(workspace.on("file-open", (f) => this.onFileOpen(f)));
    this.onFileOpen(workspace.getActiveFile());
  }
  #resort(folder) { const item = this.fileItems[folder?.path ?? "/"]; if (item) item.sort(); }
  sort() { for (const i of Object.values(this.fileItems)) if (i.childrenEl && !i.collapsed) i.sort(); }
  requestSort() { this.queued ??= requestAnimationFrame(() => { this.queued = null; this.sort(); }); }
  getSortedFolderItems(folder) { return folder.children.map((f) => this.fileItems[f.path]).filter(Boolean).sort(compare); }
  onFileOpen(f) { this.activeDom?.selfEl.removeClass("is-active"); this.activeDom = this.fileItems[f?.path] ?? null; this.activeDom?.selfEl.addClass("is-active"); }
  revealInFolder(f) { for (let p = f.parent; p && !p.isRoot(); p = p.parent) this.fileItems[p.path]?.setCollapsed(false); this.fileItems[f.path]?.el.scrollIntoView({ block: "nearest" }); }
  openFileContextMenu(e, el) {
    const file = this.app.vault.getAbstractFileByPath(el.getAttribute("data-path") ?? "");
    e.preventDefault();
    if (!file) return;
    const menu = new Menu();
    this.app.workspace.trigger("file-menu", menu, file, "file-explorer-context-menu", this.leaf);
    if (menu.items.length) menu.showAtMouseEvent(e);
  }
}
