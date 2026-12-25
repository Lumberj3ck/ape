import { CommunityTab } from "./community.js";
import * as cmState from "@codemirror/state";
import * as cmView from "@codemirror/view";
import * as cmLanguage from "@codemirror/language";
import * as cmCommands from "@codemirror/commands";
import * as cmSearch from "@codemirror/search";
import * as cmAutocomplete from "@codemirror/autocomplete";
import * as cmLint from "@codemirror/lint";
import * as lezerCommon from "@lezer/common";
import * as lezerLr from "@lezer/lr";
import * as lezerHighlight from "@lezer/highlight";
import * as base from "./base.js";
import * as ui from "./ui.js";
import * as markdown from "./markdown.js";
import * as vault from "./vault.js";
import * as workspace from "./workspace.js";
import { CanvasView } from "./canvas.js";
import { FileExplorerView } from "./explorer.js";
import * as values from "./values.js";
import { lineClassNodeProp, tokenClassNodeProp } from "./language.js";
import { nodeModule } from "./node.js";

const { Component, Events, Keymap, Scope } = base;

export class SecretStorage extends Events {
  #secrets; #backend;
  constructor(backend) { super(); this.#backend = backend; this.#secrets = new Map(Object.entries(backend.secrets ?? {})); }
  setSecret(id, v) {
    this.#secrets.set(id, v);
    this.trigger("change", id);
    this.#backend.saveSecrets(Object.fromEntries(this.#secrets)).catch((e) => new ui.Notice(`The secret could not be saved: ${e.message}`));
  }
  getSecret(id) { return this.#secrets.get(id) ?? null; }
  listSecrets() { return [...this.#secrets.keys()]; }
}
export class RenderContext { constructor(app) { this.app = app; this.hoverPopover = null; } }

class ViewRegistry extends Events {
  viewByType = { markdown: (leaf) => new workspace.MarkdownView(leaf), canvas: (leaf) => new CanvasView(leaf), "file-explorer": (leaf) => new FileExplorerView(leaf) };
  typeByExtension = { md: "markdown", canvas: "canvas" };
  registerView(type, make) { if (this.viewByType[type]) throw new Error(`View type “${type}” is already registered`); this.viewByType[type] = make; }
  unregisterView(type) { delete this.viewByType[type]; }
  getViewCreatorByType(type) { return this.viewByType[type]; }
  getTypeByExtension(e) { return this.typeByExtension[e]; }
  isExtensionRegistered(e) { return e in this.typeByExtension; }
  registerExtensions(list, type) { for (const e of list) this.typeByExtension[e] = type; this.trigger("extensions-updated"); }
  unregisterExtensions(list) { for (const e of list) delete this.typeByExtension[e]; this.trigger("extensions-updated"); }
}

class Commands {
  commands = {}; editorCommands = {};
  constructor(app) { this.app = app; }
  /** Set by the window, to tell the native app. */
  onChange = () => {};
  addCommand(c) { this.onChange(); this.commands[c.id] = c; if (c.editorCallback || c.editorCheckCallback) this.editorCommands[c.id] = c; }
  removeCommand(id) { this.onChange(); delete this.commands[id]; delete this.editorCommands[id]; }
  findCommand(id) { return this.commands[id]; }
  listCommands() { return Object.values(this.commands).filter((c) => this.#call(c, true)); }
  executeCommandById(id) { const c = this.commands[id]; return c ? this.executeCommand(c) : false; }
  executeCommand(c) { return this.#call(c, true) && (this.#call(c, false), true); }
  #call(c, checking) {
    const view = this.app.workspace.activeEditor;
    if (c.editorCheckCallback) return view ? c.editorCheckCallback(checking, view.editor, view) !== false : false;
    if (c.checkCallback) { const r = c.checkCallback(checking); return checking ? !!r : true; }
    if (c.editorCallback) { if (!view) return false; if (!checking) c.editorCallback(view.editor, view); return true; }
    if (!checking) c.callback?.();
    return !!c.callback;
  }
}

class SettingModal extends ui.Modal {
  pluginTabs = []; settingTabs = []; activeTab = null;
  constructor(app) { super(app); this.modalEl.addClass("mod-settings"); this.tabHeadersEl = this.contentEl.createDiv("vertical-tab-header"); this.tabContentContainer = this.contentEl.createDiv("vertical-tab-content-container"); }
  addSettingTab(tab) { this.pluginTabs.push(tab); }
  removeSettingTab(tab) { if (this.activeTab === tab) this.closeActiveTab(); this.pluginTabs.remove(tab); }
  openTabById(id) { const tab = [...this.settingTabs, ...this.pluginTabs].find((t) => t.id === id); if (tab) this.openTab(tab); return tab ?? null; }
  openTab(tab) { this.closeActiveTab(); this.activeTab = tab; this.tabContentContainer.appendChild(tab.containerEl); tab.display(); }
  // Emptied after `hide`, where some plugins still take apart what they put in.
  closeActiveTab() { const tab = this.activeTab; this.activeTab = null; tab?.hide(); tab?.containerEl.detach(); tab?.containerEl.empty(); }
  onOpen() {
    this.tabHeadersEl.empty();
    for (const t of [...this.settingTabs, ...this.pluginTabs]) this.tabHeadersEl.createDiv({ cls: "vertical-tab-nav-item", text: t.name }).addEventListener("click", () => this.openTab(t));
  }
  onClose() { this.closeActiveTab(); }
}

/** Plugins compiled to ES5 call their base class as a function, which a class forbids. */
function callable(C) {
  function Callable(...args) { return Reflect.construct(C, args, new.target ?? this?.constructor ?? Callable); }
  Object.defineProperty(Callable, "name", { value: C.name });
  Object.setPrototypeOf(Callable, C);
  Callable.prototype = C.prototype;
  Object.defineProperty(C.prototype, "constructor", { value: Callable, writable: true, configurable: true });
  return Callable;
}
const obsidianModule = { ...base, ...ui, ...markdown, ...vault, ...workspace, ...values, SecretStorage, RenderContext };
for (const [name, v] of Object.entries(obsidianModule)) if (typeof v === "function" && /^class\b/.test(Function.prototype.toString.call(v))) obsidianModule[name] = callable(v);

export class Plugin extends Component {
  #data = null;
  constructor(app, manifest) { super(); this.app = app; this.manifest = manifest; }
  get #dir() { return this.manifest.dir ?? `${this.app.vault.configDir}/plugins/${this.manifest.id}`; }
  addRibbonIcon(icon, title, fn) {
    const el = this.app.workspace.leftRibbon.addRibbonItemButton(`${this.manifest.id}:${title}`, icon, title, fn);
    this.register(() => el.detach());
    return el;
  }
  addStatusBarItem() { const el = this.app.statusBar.containerEl.createDiv(`status-bar-item plugin-${this.manifest.id}`); this.register(() => el.detach()); return el; }
  addCommand(c) {
    c.id = c.id.startsWith(this.manifest.id + ":") ? c.id : `${this.manifest.id}:${c.id}`;
    c.name = `${this.manifest.name}: ${c.name}`;
    this.app.commands.addCommand(c);
    this.register(() => this.app.commands.removeCommand(c.id));
    return c;
  }
  removeCommand(id) { this.app.commands.removeCommand(`${this.manifest.id}:${id}`); }
  addSettingTab(tab) { tab.id ??= this.manifest.id; tab.name ??= this.manifest.name; this.app.setting.addSettingTab(tab); this.register(() => this.app.setting.removeSettingTab(tab)); }
  registerView(type, make) { this.app.viewRegistry.registerView(type, make); this.register(() => { this.app.workspace.detachLeavesOfType(type); this.app.viewRegistry.unregisterView(type); }); }
  registerExtensions(list, type) { this.app.viewRegistry.registerExtensions(list, type); this.register(() => this.app.viewRegistry.unregisterExtensions(list)); }
  registerHoverLinkSource(id, info) { this.app.workspace.registerHoverLinkSource(id, info); this.register(() => this.app.workspace.unregisterHoverLinkSource(id)); }
  /** For the editor Obsidian had before version 1; there are none of those to change. */
  registerCodeMirror() {}
  registerPropertyType() {}
  registerCliHandler() {}
  registerBasesView() { return false; }
  registerMarkdownPostProcessor(fn, order, language) {
    const { MarkdownPreviewRenderer: renderer } = markdown, { workspace: ws } = this.app;
    renderer.registerPostProcessor(fn, order);
    this.register(() => { renderer.unregisterPostProcessor(fn); if (language) { delete renderer.codeBlockPostProcessors[language]; ws.updateOptions(); } });
    // Open notes may already have blocks in this language.
    if (language) ws.updateOptions();
    return fn;
  }
  registerMarkdownCodeBlockProcessor(lang, fn, order) { return this.registerMarkdownPostProcessor(markdown.MarkdownPreviewRenderer.createCodeBlockPostProcessor(lang, fn), order ?? -100, lang); }
  registerEditorExtension(ext) {
    const ws = this.app.workspace;
    ws.editorExtensions.push(ext);
    ws.updateOptions();
    this.register(() => { ws.editorExtensions.remove(ext); ws.updateOptions(); });
  }
  registerObsidianProtocolHandler(action, fn) { const ws = this.app.workspace; ws.registerObsidianProtocolHandler(action, fn); this.register(() => ws.unregisterObsidianProtocolHandler(action)); }
  registerEditorSuggest(s) { this.app.workspace.editorSuggest.addSuggest(s); this.register(() => this.app.workspace.editorSuggest.removeSuggest(s)); }
  async loadData() {
    const path = `${this.#dir}/data.json`, { adapter } = this.app.vault;
    return (await adapter.exists(path)) ? JSON.parse(await adapter.read(path)) : null;
  }
  async saveData(data) { await this.app.vault.adapter.mkdir(this.#dir); await this.app.vault.adapter.write(`${this.#dir}/data.json`, JSON.stringify(data, null, 2)); }
  onUserEnable() {}
}
obsidianModule.Plugin = callable(Plugin);

const language = { ...cmLanguage, tokenClassNodeProp, lineClassNodeProp };

class Plugins extends Events {
  plugins = {}; manifests = {}; enabledPlugins = new Set();
  constructor(app) { super(); this.app = app; }
  getPlugin(id) { return this.plugins[id] ?? null; }
  isEnabled() { return true; }
  getPluginFolder() { return `${this.app.vault.configDir}/plugins`; }
  /** Runs a plugin's bundle and starts it. */
  async load(manifest, code, css) {
    const module = { exports: {} };
    // The page is the plugin's sandbox: it reaches the disk and network only through the backend.
    new Function("require", "module", "exports", "global", "process", `${code}\n//# sourceURL=plugin:${encodeURIComponent(manifest.id)}`)(
      (name) => this.require(name), module, module.exports, window, nodeModule("process", this.app.backend));
    manifest.dir ??= `${this.getPluginFolder()}/${manifest.id}`;
    const Main = module.exports.default ?? module.exports;
    if (typeof Main !== "function") throw new Error("The plugin does not export a class");
    const plugin = new Main(this.app, manifest);
    if (!(plugin instanceof Plugin)) throw new Error("The plugin's class does not extend Plugin");
    this.manifests[manifest.id] = manifest;
    this.plugins[manifest.id] = plugin;
    this.enabledPlugins.add(manifest.id);
    if (css) { const style = document.head.createEl("style", { text: css }); plugin.register(() => style.remove()); }
    try { await plugin.load(); } catch (e) {
      // A plugin that is half loaded often cannot unload, which matters less than why.
      try { this.unload(manifest.id); } catch (after) { console.error(after); }
      throw e;
    }
    return plugin;
  }
  unload(id) { const p = this.plugins[id]; delete this.plugins[id]; this.enabledPlugins.delete(id); p?.unload(); }
  async disablePlugin(id) { this.unload(id); }
  /** Starts an installed plugin from the files in its folder. */
  async enablePlugin(id) {
    if (this.plugins[id]) return true;
    const { adapter } = this.app.vault, dir = `${this.getPluginFolder()}/${id}`, read = async (f) => ((await adapter.exists(`${dir}/${f}`)) ? adapter.read(`${dir}/${f}`) : null);
    const [manifest, code, css] = await Promise.all(["manifest.json", "main.js", "styles.css"].map(read));
    if (!manifest || !code) throw new Error(`The plugin “${id}” is not installed`);
    await this.load(JSON.parse(manifest), code, css);
    return true;
  }
  async #saveEnabled(id, on) {
    const { adapter } = this.app.vault, path = `${this.app.vault.configDir}/community-plugins.json`, list = (await adapter.exists(path)) ? JSON.parse(await adapter.read(path)) : [];
    await adapter.write(path, JSON.stringify(on ? [...new Set([...list, id])] : list.filter((x) => x !== id), null, 2));
  }
  async enablePluginAndSave(id) { const ok = await this.enablePlugin(id); await this.#saveEnabled(id, true); return ok; }
  async disablePluginAndSave(id) { this.unload(id); await this.#saveEnabled(id, false); }
  require(name) {
    const found = {
      obsidian: obsidianModule, "@codemirror/state": cmState, "@codemirror/view": cmView, "@codemirror/language": language, "@codemirror/commands": cmCommands,
      "@codemirror/search": cmSearch, "@codemirror/autocomplete": cmAutocomplete, "@codemirror/lint": cmLint, "@lezer/common": lezerCommon, "@lezer/lr": lezerLr, "@lezer/highlight": lezerHighlight,
    }[name] ?? nodeModule(name, this.app.backend);
    if (!found) throw new Error(`Cannot find module '${name}'`);
    return found;
  }
}

const CORE = ["audio-recorder", "backlink", "bases", "bookmarks", "canvas", "command-palette", "daily-notes", "editor-status", "file-explorer", "file-recovery", "footnotes", "global-search", "graph", "markdown-importer", "note-composer", "outgoing-link", "outline", "page-preview", "properties", "publish", "random-note", "slash-command", "slides", "switcher", "sync", "tag-pane", "templates", "webviewer", "word-count", "workspaces", "zk-prefixer"];
export class Switcher extends ui.FuzzySuggestModal {
  constructor(app) { super(app); this.setPlaceholder("Open a note…"); }
  getItems() { return this.app.vault.getMarkdownFiles(); }
  getItemText(f) { return f.path.slice(0, -3); }
  onChooseItem(f) { this.app.workspace.getLeaf().openFile(f); }
}
/** Just enough of the graph for plugins that change how it reacts to the pointer. */
class GraphEngine { onNodeHover() {} onNodeUnhover() {} onNodeClick() {} render() {} }
class LocalGraphView extends workspace.ItemView { engine = new GraphEngine(); renderer = null; getViewType() { return "localgraph"; } getDisplayText() { return "Local graph"; } }
/** The built-in features live in the native app, so here they all read as turned off. */
class InternalPlugins extends Events {
  config = {}; plugins = {};
  constructor(app) {
    super();
    for (const id of CORE) {
      const instance = Object.assign(new Events(), { id, name: id, app, options: {}, workspaces: {}, items: [], defaultOn: false, getBookmarks: () => [], getRecentFiles: () => [], apiList: async () => null, syncStatus: "", openGlobalSearch() {}, getGlobalSearchQuery: () => "", revealInFolder() {} });
      this.plugins[id] = { id, enabled: false, instance, views: {}, commands: {}, _loaded: false, manager: this, async load() {}, async enable() {}, disable() {}, loadData: async () => null, saveData: async () => {}, addChild: (c) => c, register() {}, on: () => null };
    }
    for (const p of Object.values(this.plugins)) p.instance.plugin = p;
    const files = this.plugins["file-explorer"];
    files.enabled = files._loaded = true;
    files.views["file-explorer"] = (leaf) => new FileExplorerView(leaf);
    files.instance.revealInFolder = (f) => app.workspace.getLeavesOfType("file-explorer")[0]?.view.revealInFolder(f);
    this.plugins.canvas.views.canvas = (leaf) => new CanvasView(leaf);
    this.plugins.switcher.instance.QuickSwitcherModal = Switcher;
    this.plugins.graph.views.localgraph = (leaf) => new LocalGraphView(leaf);
    this.plugins["page-preview"].instance.overrides = {};
  }
  getPluginById(id) { return this.plugins[id] ?? null; }
  getEnabledPluginById(id) { return this.plugins[id]?.enabled ? this.plugins[id].instance : null; }
  getEnabledPlugins() { return Object.values(this.plugins).filter((p) => p.enabled); }
  requestSaveConfig() {}
}

/** The theme and snippets that are turned on in the vault. */
class CustomCss {
  oldThemes = []; theme = ""; themes = {}; snippets = []; enabledSnippets = new Set(); #styles = new Map();
  constructor(app) { this.app = app; }
  get #dir() { return this.app.vault.configDir; }
  getSnippetsFolder() { return `${this.#dir}/snippets`; }
  getThemeFolder() { return `${this.#dir}/themes`; }
  getSnippetPath(name) { return `${this.getSnippetsFolder()}/${name}.css`; }
  async load() {
    const { adapter } = this.app.vault, look = (await this.app.vault.readConfigJson("appearance")) ?? {};
    this.theme = look.cssTheme ?? "";
    this.enabledSnippets = new Set(look.enabledCssSnippets);
    await this.readSnippets();
    const path = `${this.getThemeFolder()}/${this.theme}/theme.css`;
    await this.#show("theme", this.theme && (await adapter.exists(path)) ? path : null);
  }
  async readSnippets() {
    const { adapter } = this.app.vault, folder = this.getSnippetsFolder();
    const files = (await adapter.exists(folder)) ? (await adapter.list(folder)).files.filter((f) => f.endsWith(".css")) : [];
    this.snippets = files.map((f) => f.slice(folder.length + 1, -4));
    for (const key of [...this.#styles.keys()]) if (key !== "theme") await this.#show(key, null);
    for (const name of this.snippets) if (this.enabledSnippets.has(name)) await this.#show(`snippet ${name}`, this.getSnippetPath(name));
    this.app.workspace.trigger("css-change");
  }
  requestLoadSnippets() { return this.readSnippets(); }
  async #show(key, path) {
    this.#styles.get(key)?.remove(); this.#styles.delete(key);
    if (path) this.#styles.set(key, document.head.createEl("style", { text: await this.app.vault.adapter.read(path) }));
  }
  async #save(change) { await this.app.vault.writeConfigJson("appearance", { ...(await this.app.vault.readConfigJson("appearance")), ...change }); }
  async setCssEnabledStatus(name, on) {
    this.enabledSnippets[on ? "add" : "delete"](name);
    await this.#save({ enabledCssSnippets: [...this.enabledSnippets] });
    await this.readSnippets();
  }
  async setTheme(name) { await this.#save({ cssTheme: name }); await this.load(); }
}

export class App {
  lastEvent = null; isMobile = false; appId = "";
  constructor(backend) {
    this.backend = backend;
    this.appId = backend.id;
    this.scope = new Scope();
    this.keymap = new Keymap(this.scope);
    this.vault = new vault.Vault(new vault.FileSystemAdapter(backend));
    this.metadataCache = new vault.MetadataCache(this, this.vault);
    this.fileManager = new vault.FileManager(this);
    this.viewRegistry = new ViewRegistry();
    this.dom = { appContainerEl: createDiv("app-container") };
    this.workspace = new workspace.Workspace(this);
    this.statusBar = { containerEl: createDiv("status-bar") };
    this.dom.statusBarEl = this.statusBar.containerEl;
    this.dom.appContainerEl.append(this.workspace.containerEl, this.statusBar.containerEl);
    this.commands = new Commands(this);
    this.setting = new SettingModal(this);
    this.plugins = new Plugins(this);
    this.secretStorage = new SecretStorage(backend);
    this.renderContext = new RenderContext(this);
    this.internalPlugins = new InternalPlugins(this);
    this.customCss = new CustomCss(this);
    this.hotkeyManager = { customKeys: {}, defaultKeys: {}, getHotkeys: () => undefined, getDefaultHotkeys: (id) => this.commands.commands[id]?.hotkeys, setHotkeys() {}, removeHotkeys() {}, addDefaultHotkeys() {}, removeDefaultHotkeys() {}, printHotkeyForCommand: () => "", bake() {}, save() {}, load() {} };
    this.metadataTypeManager = { properties: {}, types: {}, registeredTypeWidgets: {}, getAllProperties: () => this.metadataCache.getAllPropertyInfos(), getPropertyInfo: () => undefined, getAssignedType: () => null, getAssignedWidget: () => null, getTypeInfo: () => ({ expected: { type: "text" }, inferred: { type: "text" } }), setType() {}, on: () => null, off() {}, offref() {}, trigger() {} };
    this.embedRegistry = { embedByExtension: { md: (info, file, subpath) => new workspace.MarkdownEmbed(info, file, subpath) }, registerExtension(e, fn) { this.embedByExtension[e] = fn; }, registerExtensions(l, fn) { for (const e of l) this.embedByExtension[e] = fn; }, unregisterExtension(e) { delete this.embedByExtension[e]; }, unregisterExtensions(l) { for (const e of l) delete this.embedByExtension[e]; }, isExtensionRegistered(e) { return e in this.embedByExtension; }, getEmbedCreator(f) { return this.embedByExtension[f.extension]; }, on: () => null, off() {}, offref() {}, trigger() {} };
    this.foldManager = { load: () => null, save() {} };
    this.dragManager = { handleDrag() {}, handleDrop() {}, dragFile: () => null, dragLink: () => null, onDragStart() {}, draggable: null, setAction() {} };
    obsidianModule.request = async (r) => (await this.#request(r)).text;
    obsidianModule.requestUrl = (r) => {
      const p = this.#request(r);
      for (const key of ["text", "json", "arrayBuffer"]) Object.defineProperty(p, key, { get: () => p.then((x) => x[key]) });
      return p;
    };
  }
  async #request(r) {
    const o = typeof r === "string" ? { url: r } : r, res = await this.backend.request({ method: "GET", ...o });
    if (res.status >= 400 && o.throw !== false) throw Object.assign(new Error(`Request failed, status ${res.status}`), { status: res.status, headers: res.headers });
    const text = new TextDecoder().decode(res.body);
    return { status: res.status, headers: res.headers, arrayBuffer: res.body, text, get json() { return JSON.parse(text); } };
  }
  on(...args) { return this.workspace.on(...args); }
  off(...args) { return this.workspace.off(...args); }
  isDarkMode() { return document.body.hasClass("theme-dark"); }
  getTheme() { return this.vault.getConfig("theme"); }
  setTheme(theme) { this.vault.setConfig("theme", theme); this.updateTheme(); }
  changeTheme(theme) { this.setTheme(theme); }
  updateTheme() { const light = this.getTheme() === "moonstone"; document.body.toggleClass("theme-light", light); document.body.toggleClass("theme-dark", !light); this.workspace.trigger("css-change"); }
  updateFontSize() { document.body.style.setProperty("--font-text-size", this.vault.getConfig("baseFontSize") + "px"); }
  updateAccentColor() {}
  getWebviewPartition() { return `persist:vault-${this.appId}`; }
  updateInlineTitleDisplay() {}
  updateViewHeaderDisplay() {}
  updateRibbonDisplay() {}
  getAccentColor() { return "#78beaa"; }
  loadLocalStorage(k) { const v = localStorage.getItem(`${this.appId}-${k}`); return v && JSON.parse(v); }
  saveLocalStorage(k, v) { v == null ? localStorage.removeItem(`${this.appId}-${k}`) : localStorage.setItem(`${this.appId}-${k}`, JSON.stringify(v)); }
  #open(path) { return this.backend.openFile(path).catch((e) => { new ui.Notice(e.message); }); }
  openWithDefaultApp(path) { return this.#open(path); }
  showInFolder(path) { return this.#open(path.split("/").slice(0, -1).join("/")); }
  async start() {
    this.setting.settingTabs.push(new CommunityTab(this));
    this.vault.loadEntries(await this.backend.entries());
    await this.metadataCache.indexAll();
    // A damaged theme is not worth keeping the window closed for.
    await this.customCss.load().catch((e) => console.error(e));
    document.body.addClass("is-linux", "is-focused");
    this.updateTheme();
    this.updateFontSize();
    document.body.appendChild(this.dom.appContainerEl);
  }
}
obsidianModule.App = App;
