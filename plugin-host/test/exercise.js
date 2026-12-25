// Runs inside the page: loads one plugin and uses the parts of it that can be reached.
import { memoryBackend } from "../src/memory.js";

const FILES = {
  "Welcome.md": "---\ntags: [start]\naliases: [Home]\n---\n# Welcome\n\nSee [[Engine]] and #tag/nested.\n\n- [ ] Open task 📅 2026-01-02\n- [x] Finished task\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n> [!note] Callout\n> Body\n\n```js\nlet x = 1;\n```\n",
  "Projects/Engine.md": "# Engine\n\nBack to [[Welcome]]. ^block\n",
  "Daily/2026-01-01.md": "New year\n",
};

const within = (ms, promise, what) => Promise.race([promise, new Promise((_, no) => setTimeout(() => no(new Error(`timed out: ${what}`)), ms))]);

window.exercise = async (manifest, code, css) => {
  const errors = [];
  let stage = "start";
  const note = (e) => errors.push({ stage, message: String(e?.message ?? e).slice(0, 300), stack: String(e?.stack ?? "").split("\n").slice(1, 4).map((s) => s.trim().slice(0, 120)) });
  window.addEventListener("error", (e) => { if (!/ResizeObserver loop/.test(e.message)) note(e.error ?? e.message); e.preventDefault(); });
  window.addEventListener("unhandledrejection", (e) => { note(e.reason); e.preventDefault(); });
  Object.assign(window, { alert() {}, confirm: () => false, prompt: () => null, open: () => null, print() {} });
  const result = { id: manifest.id, loaded: false, errors, commands: 0, views: 0, settings: null };
  const step = async (name, fn, ms = 4000) => { console.debug("stage", stage = name); try { await within(ms, fn(), name); await sleep(30); } catch (e) { note(e); } };

  const app = await vellumStart(memoryBackend(FILES));
  await app.workspace.getLeaf().openFile(app.vault.getFileByPath("Welcome.md"));
  await app.workspace.getLeftLeaf().setViewState({ type: "file-explorer" });
  await app.workspace.setReady();
  const before = new Set(Object.keys(app.viewRegistry.viewByType));

  stage = "load";
  const t = performance.now();
  try { await within(8000, app.plugins.load(manifest, code, css), "load"); result.loaded = true; } catch (e) { note(e); return result; }
  result.ms = Math.round(performance.now() - t);
  await sleep(100);

  for (const tab of [...app.setting.pluginTabs]) {
    await step("settings", async () => { app.setting.open(); app.setting.openTab(tab); await sleep(60); result.settings = (result.settings ?? 0) + tab.containerEl.querySelectorAll("*").length; app.setting.close(); });
  }
  for (const type of Object.keys(app.viewRegistry.viewByType).filter((v) => !before.has(v))) {
    await step(`view ${type}`, async () => { const leaf = app.workspace.getLeaf("tab"); await leaf.setViewState({ type, active: true }); await sleep(40); result.views++; leaf.detach(); });
  }
  const open = async () => app.workspace.getLeaf().openFile(app.vault.getFileByPath("Welcome.md") ?? (await app.vault.create("Welcome.md", FILES["Welcome.md"])));
  await step("open note", open);
  await step("edit", async () => { const { editor } = app.workspace.activeEditor; editor.setCursor(6, 0); editor.replaceSelection("typed "); await sleep(20); editor.undo(); });
  await step("read", async () => { const v = app.workspace.activeEditor; await v.setMode(v.previewMode); await v.setMode(v.editMode); });
  for (const c of Object.values(app.commands.commands).slice(0, 60)) {
    await step(`command ${c.id}`, async () => {
      if (!app.workspace.activeEditor) await open();
      app.commands.executeCommand(c);
      result.commands++;
      await sleep(5);
      for (const el of document.querySelectorAll(".modal-container")) { el.querySelector(".modal-bg")?.click(); el.remove(); }
    }, 1500);
  }
  await step("unload", async () => app.plugins.unload(manifest.id));
  return result;
};
