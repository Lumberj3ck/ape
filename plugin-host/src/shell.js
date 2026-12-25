// The window around the plugin workspace: file list, command palette and start-up.
import { nativeBackend } from "./native.js";
import { FuzzySuggestModal, Menu, Notice, setIcon } from "./ui.js";
import { TFolder } from "./vault.js";

class CommandPalette extends FuzzySuggestModal {
  constructor(app) { super(app); this.setPlaceholder("Run a command…"); }
  getItems() { return this.app.commands.listCommands(); }
  getItemText(c) { return c.name; }
  onChooseItem(c) { this.app.commands.executeCommand(c); }
}
class Switcher extends FuzzySuggestModal {
  constructor(app) { super(app); this.setPlaceholder("Open a note…"); }
  getItems() { return this.app.vault.getMarkdownFiles(); }
  getItemText(f) { return f.path.slice(0, -3); }
  onChooseItem(f) { this.app.workspace.getLeaf().openFile(f); }
}

function fileList(app) {
  const root = createDiv("nav-files-container"), open = new Set();
  const draw = () => {
    root.empty();
    const active = app.workspace.getActiveFile();
    const add = (folder, parent) => {
      const items = folder.children.toSorted((a, b) => (b instanceof TFolder) - (a instanceof TFolder) || a.name.localeCompare(b.name, undefined, { numeric: true }));
      for (const f of items) {
        const isFolder = f instanceof TFolder;
        const item = parent.createDiv(isFolder ? "nav-folder" : "nav-file");
        const title = item.createDiv({ cls: isFolder ? "nav-folder-title" : "nav-file-title", attr: { "data-path": f.path } });
        title.createDiv({ cls: isFolder ? "nav-folder-title-content" : "nav-file-title-content", text: isFolder ? f.name : f.extension === "md" ? f.basename : f.name });
        title.toggleClass("is-active", f === active);
        title.addEventListener("click", () => { if (!isFolder) return app.workspace.getLeaf().openFile(f); open.has(f.path) ? open.delete(f.path) : open.add(f.path); draw(); });
        title.addEventListener("contextmenu", (e) => { e.preventDefault(); const m = new Menu(); app.workspace.trigger("file-menu", m, f, "file-explorer-context-menu"); if (m.items.length) m.showAtMouseEvent(e); });
        if (isFolder && open.has(f.path)) add(f, item.createDiv("nav-folder-children"));
      }
    };
    add(app.vault.getRoot(), root);
  };
  let queued = false;
  const redraw = () => { if (!queued) { queued = true; requestAnimationFrame(() => { queued = false; draw(); }); } };
  for (const e of ["create", "delete", "rename"]) app.vault.on(e, redraw);
  app.workspace.on("file-open", redraw);
  draw();
  return root;
}

/** Picks up edits made by other programs, including the native app. */
async function syncWithDisk(app) {
  const now = new Map((await app.backend.entries()).map((e) => [e.path, e]));
  for (const f of app.vault.getAllLoadedFiles()) if (!f.isRoot?.() && !now.has(f.path)) await app.vault.reconcile(f.path);
  for (const [path, e] of now) {
    const known = app.vault.fileMap[path];
    if (!known || (!e.folder && (known.stat.mtime !== e.stat.mtime || known.stat.size !== e.stat.size))) await app.vault.reconcile(path);
  }
}

window.vellumShell = async (token) => {
  const backend = await nativeBackend(token), app = await vellumStart(backend), { workspace } = app;
  const report = [];

  const side = workspace.leftSplit.containerEl;
  side.empty();
  side.createDiv({ cls: "nav-header", text: app.vault.getName() });
  side.appendChild(fileList(app));
  const button = (icon, title, fn) => { const el = workspace.leftRibbon.containerEl.createDiv({ cls: "clickable-icon side-dock-ribbon-action", attr: { "aria-label": title, title } }); setIcon(el, icon); el.onclick = fn; };
  button("terminal", "Commands (Ctrl+P)", () => new CommandPalette(app).open());
  button("settings", "Plugin settings (Ctrl+,)", () => app.setting.open());
  for (const [key, fn] of [["p", () => new CommandPalette(app).open()], ["o", () => new Switcher(app).open()], [",", () => app.setting.open()], ["w", () => workspace.activeLeaf?.detach()]]) {
    app.scope.register(["Mod"], key, () => { fn(); return false; });
  }

  window.vellumOpen = async (path) => {
    await app.vault.reconcile(path);
    const file = app.vault.getFileByPath(path);
    if (file) await workspace.getLeaf().openFile(file);
  };
  const first = app.vault.getMarkdownFiles().sort((a, b) => b.stat.mtime - a.stat.mtime)[0];
  if (first) await workspace.getLeaf().openFile(first);

  for (const p of await backend.plugins()) {
    const started = performance.now();
    try {
      if (p.error) throw new Error(p.error);
      await app.plugins.load(p.manifest, p.code, p.css);
      report.push({ id: p.id, ok: true, ms: Math.round(performance.now() - started) });
    } catch (e) {
      console.error(p.id, e);
      report.push({ id: p.id, ok: false, error: String(e?.message ?? e) });
      if (!backend.check) new Notice(`${p.manifest?.name ?? p.id} could not start: ${e?.message ?? e}`, 0);
    }
  }
  await workspace.setReady();
  if (backend.check) { await sleep(500); return backend.report(report); }

  let syncing = false;
  const sync = async () => { if (syncing) return; syncing = true; try { await syncWithDisk(app); } catch (e) { console.error(e); } finally { syncing = false; } };
  window.addEventListener("focus", sync);
  setInterval(() => { if (!document.hidden) sync(); }, 3000);
};
