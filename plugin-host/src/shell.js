// The window around the plugin workspace: file list, command palette and start-up.
import { nativeBackend } from "./native.js";
import { debounce } from "./base.js";
import { FuzzySuggestModal, Notice, setIcon } from "./ui.js";
import { Switcher } from "./app.js";
import { Component } from "./base.js";
import { MarkdownRenderer } from "./markdown.js";

/** How long a plugin may keep the ones after it waiting. It goes on starting after that. */
const PATIENCE = 5000;

class CommandPalette extends FuzzySuggestModal {
  constructor(app) { super(app); this.setPlaceholder("Run a command…"); }
  getItems() { return this.app.commands.listCommands(); }
  getItemText(c) { return c.name; }
  onChooseItem(c) { this.app.commands.executeCommand(c); }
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

  await workspace.getLeftLeaf().setViewState({ type: "file-explorer" });
  workspace.leftSplit.expand();
  const button = (icon, title, fn) => { const el = workspace.leftRibbon.containerEl.createDiv({ cls: "clickable-icon side-dock-ribbon-action", attr: { "aria-label": title, title } }); setIcon(el, icon); el.onclick = fn; };
  button("terminal", "Commands (Ctrl+P)", () => new CommandPalette(app).open());
  button("settings", "Plugin settings (Ctrl+,)", () => app.setting.open());
  for (const [key, fn] of [["p", () => new CommandPalette(app).open()], ["o", () => new Switcher(app).open()], [",", () => app.setting.open()], ["w", () => workspace.activeLeaf?.detach()]]) {
    app.scope.register(["Mod"], key, () => { fn(); return false; });
  }

  /** What the native app asks for is done one after the other: a command may need the note just opened. */
  let last = Promise.resolve();
  const inOrder = (fn) => (...args) => { last = last.then(() => fn(...args)).catch((e) => { console.error(e); new Notice(String(e?.message ?? e)); }); };
  window.vellumOpen = inOrder(async (path) => {
    await app.vault.reconcile(path);
    const file = app.vault.getFileByPath(path);
    if (file) await workspace.getLeaf().openFile(file);
  });
  /** Prints a note on its own to the file that the user chose. */
  window.vellumPdf = inOrder(async (path) => {
    await app.vault.reconcile(path);
    const file = app.vault.getFileByPath(path);
    if (!file) throw new Error(`${path} is not in the vault`);
    // Plugins draw parts of notes, too.
    await loading;
    const owner = new Component(), page = document.body.createDiv({ cls: "print markdown-preview-view markdown-rendered" }), dark = document.body.hasClass("theme-dark");
    owner.load();
    try {
      document.body.addClass("is-printing");
      document.body.removeClass("theme-dark");
      document.body.addClass("theme-light");
      await MarkdownRenderer.render(app, await app.vault.cachedRead(file), page, path, owner);
      await Promise.race([Promise.all([...page.querySelectorAll("img")].map((i) => i.decode().catch(() => {}))), sleep(10000)]);
      await sleep(400);
      await backend.print();
    } finally {
      owner.unload();
      page.remove();
      document.body.removeClass("is-printing");
      if (dark) { document.body.removeClass("theme-light"); document.body.addClass("theme-dark"); }
    }
  });
  let loaded;
  const loading = new Promise((resolve) => { loaded = resolve; });
  window.vellumRun = inOrder(async (id) => {
    if (id === "vellum:plugin-settings") { app.setting.open(); app.setting.openTabById("community-plugins"); return; }
    await loading;
    const command = app.commands.findCommand(id);
    if (!command || !app.commands.executeCommand(command)) new Notice(`${command?.name ?? id} cannot be used here`);
  });
  /** Saves everything, lets plugins finish, then lets the window close. */
  window.vellumClose = async () => {
    try {
      const views = [], waiting = [];
      workspace.iterateAllLeaves((l) => { views.push(l.view); });
      await Promise.all(views.map((v) => v.save?.()));
      const add = (p) => { waiting.push(Promise.resolve(p).catch((e) => console.error(e))); };
      workspace.trigger("quit", { add: (fn) => add(Promise.resolve().then(fn)), addPromise: add, isEmpty: () => !waiting.length, promise: () => Promise.all(waiting) });
      await Promise.race([Promise.all(waiting), sleep(3000)]);
      await backend.tell("quit");
    } catch (e) {
      console.error(e);
      new Notice(`Not everything could be saved: ${e?.message ?? e}. Close the window again to lose those changes.`, 0);
      await backend.tell("stay");
    }
  };
  const first = app.vault.getMarkdownFiles().sort((a, b) => b.stat.mtime - a.stat.mtime)[0];
  if (first) await workspace.getLeaf().openFile(first);
  await backend.tell("ready");

  for (const p of await backend.plugins()) {
    const started = performance.now();
    try {
      if (p.error) throw new Error(p.error);
      const loading = app.plugins.load(p.manifest, p.code, p.css).then(() => true);
      const ok = await Promise.race([loading, sleep(PATIENCE).then(() => false)]);
      if (!ok) loading.catch((e) => new Notice(`${p.manifest.name} could not start: ${e?.message ?? e}`, 0));
      report.push(ok ? { id: p.id, ok, ms: Math.round(performance.now() - started) } : { id: p.id, ok, error: "still starting after 5 seconds" });
    } catch (e) {
      console.error(p.id, e);
      report.push({ id: p.id, ok: false, error: String(e?.message ?? e) });
      if (!backend.check) new Notice(`${p.manifest?.name ?? p.id} could not start: ${e?.message ?? e}`, 0);
    }
  }
  await workspace.setReady();
  loaded();
  if (backend.check) { await sleep(500); return backend.report(report); }

  const tellCommands = debounce(() => backend.tell("commands", Object.values(app.commands.commands).map(({ id, name }) => ({ id, name }))), 200);
  app.commands.onChange = tellCommands;
  tellCommands();

  let syncing = false;
  const sync = async () => { if (syncing) return; syncing = true; try { await syncWithDisk(app); } catch (e) { console.error(e); } finally { syncing = false; } };
  window.addEventListener("focus", sync);
  setInterval(() => { if (!document.hidden) sync(); }, 3000);
};
