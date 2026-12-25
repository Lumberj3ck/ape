// The page that finds, installs, updates and removes community plugins.
import { apiVersion, requireApiVersion } from "./base.js";
import { Modal, Notice, Setting, SettingTab } from "./ui.js";

const LIST = "https://raw.githubusercontent.com/obsidianmd/obsidian-releases/HEAD/community-plugins.json";
/** Folder names on disk come from this, so nothing but a plain name is accepted. */
const plainId = (id) => typeof id === "string" && /^[\w-][\w.-]*$/.test(id);
const plainRepo = (repo) => typeof repo === "string" && /^[\w.-]+\/[\w.-]+$/.test(repo);

async function get(app, url, optional) {
  const r = await app.backend.request({ url });
  if (optional && r.status === 404) return null;
  if (r.status >= 400) throw new Error(`${url} answered with ${r.status}`);
  return new TextDecoder().decode(r.body);
}

/** The newest version that works here, as its author publishes it on GitHub. */
async function newest(app, { id, repo }) {
  if (!plainId(id) || !plainRepo(repo)) throw new Error("This plugin's name or address is not valid");
  const raw = `https://raw.githubusercontent.com/${repo}/HEAD`;
  const manifest = JSON.parse(await get(app, `${raw}/manifest.json`));
  if (manifest.id !== id) throw new Error(`The plugin calls itself “${manifest.id}”, not “${id}”`);
  if (requireApiVersion(manifest.minAppVersion ?? "0")) return manifest.version;
  const versions = JSON.parse((await get(app, `${raw}/versions.json`, true)) ?? "{}");
  const fit = Object.keys(versions).filter((v) => requireApiVersion(versions[v])).sort((a, b) => a.localeCompare(b, "en", { numeric: true })).pop();
  if (!fit) throw new Error(`It needs version ${manifest.minAppVersion} of the plugin API, and this is ${apiVersion}`);
  return fit;
}

export async function install(app, entry) {
  const version = await newest(app, entry), from = `https://github.com/${entry.repo}/releases/download/${encodeURIComponent(version)}`;
  const [manifest, code, css] = await Promise.all([get(app, `${from}/manifest.json`), get(app, `${from}/main.js`), get(app, `${from}/styles.css`, true)]);
  if (JSON.parse(manifest).id !== entry.id) throw new Error("The download is for another plugin");
  const { adapter } = app.vault, dir = `${app.plugins.getPluginFolder()}/${entry.id}`;
  await adapter.mkdir(dir);
  await adapter.write(`${dir}/main.js`, code);
  if (css !== null) await adapter.write(`${dir}/styles.css`, css);
  else if (await adapter.exists(`${dir}/styles.css`)) await adapter.remove(`${dir}/styles.css`);
  // Last, because a plugin counts as installed once it has a manifest.
  await adapter.write(`${dir}/manifest.json`, manifest);
  return JSON.parse(manifest);
}

export async function installed(app) {
  const { adapter } = app.vault, dir = app.plugins.getPluginFolder();
  if (!(await adapter.exists(dir))) return [];
  const found = [];
  for (const folder of (await adapter.list(dir)).folders) {
    try { found.push(JSON.parse(await adapter.read(`${folder}/manifest.json`))); } catch {}
  }
  return found.filter((m) => plainId(m.id)).sort((a, b) => (a.name ?? a.id).localeCompare(b.name ?? b.id));
}

class Confirm extends Modal {
  constructor(app, title, text, button, fn) {
    super(app);
    this.titleEl.setText(title);
    this.contentEl.createEl("p", { text });
    new Setting(this.contentEl).addButton((b) => b.setButtonText(button).setWarning().onClick(() => { this.close(); fn(); })).addButton((b) => b.setButtonText("Cancel").onClick(() => this.close()));
  }
}

export class CommunityTab extends SettingTab {
  id = "community-plugins"; name = "Community plugins";
  #list = null; #busy = new Set(); #query = "";
  constructor(app) { super(); this.app = app; }

  async display() {
    const { app } = this, el = this.containerEl;
    const have = await installed(app);
    el.empty();
    new Setting(el).setName("Installed").setHeading()
      .addButton((b) => b.setButtonText("Check for updates").onClick(() => this.#work(b, "updates", () => this.#update(have))));
    if (!have.length) el.createEl("p", { cls: "setting-item-description", text: "None yet. Find some below." });
    for (const m of have) {
      const s = new Setting(el).setName(m.name ?? m.id).setDesc(`${m.version} · ${m.author ?? ""}${m.description ? ` · ${m.description}` : ""}`);
      s.addExtraButton((b) => b.setIcon("trash-2").setTooltip("Remove").onClick(() => new Confirm(app, `Remove ${m.name ?? m.id}?`, "Its files and settings are moved to the trash.", "Remove", async () => {
        await this.#try(async () => { await app.plugins.disablePluginAndSave(m.id); await app.backend.trash(`${app.plugins.getPluginFolder()}/${m.id}`); });
        this.display();
      }).open()));
      s.addToggle((t) => t.setValue(!!app.plugins.plugins[m.id]).onChange(async (on) => {
        await this.#try(() => (on ? app.plugins.enablePluginAndSave(m.id) : app.plugins.disablePluginAndSave(m.id)));
        this.display();
      }));
    }

    new Setting(el).setName("Find plugins").setHeading();
    el.createEl("p", { cls: "setting-item-description", text: `Plugins are programs written by other people. They can read and change every note in this vault and use the internet${app.backend.fullAccess ? ". In this window they can also run programs and use all of your files" : ""}. Only install those you trust.` });
    const results = createDiv();
    new Setting(el).addSearch((s) => s.setPlaceholder("Search by name or description").setValue(this.#query).onChange((q) => { this.#query = q; this.#results(results, have); }));
    el.appendChild(results);
    this.#results(results, have);
  }

  async #results(el, have) {
    const words = this.#query.toLowerCase().split(/\s+/).filter(Boolean);
    el.empty();
    if (!words.length) return;
    try { this.#list ??= JSON.parse(await get(this.app, LIST)); } catch (e) { return void el.setText(`The list of plugins could not be loaded: ${e.message}`); }
    if (words.join(" ") !== this.#query.toLowerCase().split(/\s+/).filter(Boolean).join(" ")) return;
    const score = (p) => { const name = p.name.toLowerCase(), all = `${name} ${p.description?.toLowerCase()} ${p.author?.toLowerCase()} ${p.id}`; return words.every((w) => all.includes(w)) ? (name === words.join(" ") ? 3 : name.startsWith(words[0]) ? 2 : words.every((w) => name.includes(w)) ? 1 : 0) : -1; };
    const found = this.#list.map((p) => [score(p), p]).filter(([s]) => s >= 0).sort((a, b) => b[0] - a[0]).slice(0, 50);
    el.empty();
    if (!found.length) el.setText("No plugins match.");
    for (const [, p] of found) {
      const s = new Setting(el).setName(p.name).setDesc(`${p.author} · ${p.description}`);
      s.addExtraButton((b) => b.setIcon("external-link").setTooltip("Open its page").onClick(() => this.app.backend.openExternal(`https://github.com/${p.repo}`)));
      s.addButton((b) => {
        if (have.some((m) => m.id === p.id)) return b.setButtonText("Installed").setDisabled(true);
        b.setButtonText("Install and turn on").onClick(() => this.#work(b, p.id, async () => { await install(this.app, p); await this.app.plugins.enablePluginAndSave(p.id); new Notice(`${p.name} is on`); this.display(); }));
      });
    }
  }

  async #update(have) {
    this.#list ??= JSON.parse(await get(this.app, LIST));
    const updated = [], failed = [];
    for (const m of have) {
      const entry = this.#list.find((p) => p.id === m.id);
      if (!entry) continue;
      try {
        const version = await newest(this.app, entry);
        if (version.localeCompare(m.version, "en", { numeric: true }) <= 0) continue;
        const on = !!this.app.plugins.plugins[m.id];
        await install(this.app, entry);
        if (on) { this.app.plugins.unload(m.id); await this.app.plugins.enablePlugin(m.id); }
        updated.push(m.name);
      } catch (e) { failed.push(`${m.name}: ${e.message}`); }
    }
    new Notice(updated.length ? `Updated ${updated.join(", ")}` : "Everything is up to date");
    if (failed.length) new Notice(`Could not update ${failed.join("; ")}`, 0);
    this.display();
  }

  async #work(button, key, fn) {
    if (this.#busy.has(key)) return;
    this.#busy.add(key);
    button.setDisabled(true).setButtonText("Working…");
    if (!(await this.#try(fn))) this.display();
    this.#busy.delete(key);
  }
  async #try(fn) { try { await fn(); return true; } catch (e) { console.error(e); new Notice(e.message, 0); return false; } }
}
