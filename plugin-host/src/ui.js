import iconNodes from "lucide-static/icon-nodes.json";
import { Component, Scope, prepareFuzzySearch, renderResults, sortSearchResults } from "./base.js";

// Icons -------------------------------------------------------------------
const customIcons = new Map();
export const addIcon = (id, svg) => void customIcons.set(id, svg);
export const removeIcon = (id) => void customIcons.delete(id);
export const getIconIds = () => [...Object.keys(iconNodes).map((n) => "lucide-" + n), ...customIcons.keys()];
export function getIcon(id) {
  if (!id) return null;
  const custom = customIcons.get(id), node = iconNodes[id.replace(/^lucide-/, "")];
  if (!custom && !node) return null;
  const svg = createSvg("svg", {
    cls: `svg-icon ${custom ? id : "lucide-" + id.replace(/^lucide-/, "")}`,
    attr: {
      width: 24, height: 24, viewBox: custom ? "0 0 100 100" : "0 0 24 24", fill: "none",
      stroke: "currentColor", "stroke-width": 2, "stroke-linecap": "round", "stroke-linejoin": "round",
    },
  });
  if (custom) svg.innerHTML = custom;
  else for (const [tag, attr] of node) svg.createSvg(tag, { attr });
  return svg;
}
export function setIcon(el, id) {
  const icon = getIcon(id);
  el.empty();
  if (icon) el.appendChild(icon);
}

export function setTooltip(el, text, options) {
  text ? el.setAttribute("aria-label", text) : el.removeAttribute("aria-label");
  if (options?.placement) el.setAttribute("data-tooltip-position", options.placement);
}
export function displayTooltip(el, content) {
  document.querySelector(".tooltip")?.remove();
  const tip = document.body.createDiv({ cls: "tooltip" });
  tip.setText(content);
  place(tip, el.getBoundingClientRect());
  el.addEventListener("mouseleave", () => tip.remove(), { once: true });
}
/** Below `r` if there is room, otherwise above, and never off screen. */
function place(el, r) {
  const { offsetWidth: w, offsetHeight: h } = el;
  const top = r.bottom + h > innerHeight && r.top > h ? r.top - h : r.bottom;
  Object.assign(el.style, {
    position: "fixed", left: Math.clamp(r.left, 0, Math.max(0, innerWidth - w)) + "px", top: Math.clamp(top, 0, Math.max(0, innerHeight - h)) + "px",
  });
}

// Form components -----------------------------------------------------------
export class BaseComponent {
  disabled = false;
  then(fn) { fn(this); return this; }
  setDisabled(v) { this.disabled = v; return this; }
}
export class ValueComponent extends BaseComponent {
  registerOptionListener(listeners, key) {
    listeners[key] = (v) => { if (v !== undefined) this.setValue(v); return this.getValue(); };
    return this;
  }
}
class InputComponent extends ValueComponent {
  constructor(input) {
    super();
    this.inputEl = input;
    input.addEventListener("input", () => this.onChanged());
  }
  setDisabled(v) { this.inputEl.disabled = v; return super.setDisabled(v); }
  getValue() { return this.inputEl.value; }
  setValue(v) { this.inputEl.value = v ?? ""; return this; }
  setPlaceholder(v) { this.inputEl.placeholder = v; return this; }
  onChanged() { this._change?.(this.getValue()); }
  onChange(fn) { this._change = fn; return this; }
}
export class AbstractTextComponent extends InputComponent {}
export class TextComponent extends AbstractTextComponent {
  constructor(el) { super(el.createEl("input", { type: "text", attr: { spellcheck: "false" } })); }
}
export class TextAreaComponent extends AbstractTextComponent {
  constructor(el) { super(el.createEl("textarea", { attr: { spellcheck: "false" } })); }
}
export class SearchComponent extends AbstractTextComponent {
  constructor(el) {
    const box = el.createDiv("search-input-container");
    super(box.createEl("input", { type: "search", attr: { enterkeyhint: "search", spellcheck: "false" } }));
    this.containerEl = box;
    this.clearButtonEl = box.createDiv("search-input-clear-button");
    this.clearButtonEl.addEventListener("click", () => { this.setValue(""); this.onChanged(); this.inputEl.focus(); });
  }
}
export class MomentFormatComponent extends TextComponent {
  setDefaultFormat(f) { this.defaultFormat = f; this.setPlaceholder(f); this.updateSample(); return this; }
  setSampleEl(el) { this.sampleEl = el; this.updateSample(); return this; }
  setValue(v) { super.setValue(v); this.updateSample(); return this; }
  onChanged() { super.onChanged(); this.updateSample(); }
  updateSample() { this.sampleEl?.setText(window.moment().format(this.getValue() || this.defaultFormat)); }
}
export class ToggleComponent extends ValueComponent {
  constructor(el) {
    super();
    this.toggleEl = el.createDiv("checkbox-container");
    this.inputEl = this.toggleEl.createEl("input", { type: "checkbox", attr: { tabindex: 0 } });
    this.toggleEl.addEventListener("click", (e) => { if (e.target === this.toggleEl) this.onClick(); });
    this.inputEl.addEventListener("change", () => this.setValue(this.inputEl.checked, true));
  }
  onClick() { if (!this.disabled) this.setValue(!this.getValue(), true); }
  setDisabled(v) { this.inputEl.disabled = v; this.toggleEl.toggleClass("is-disabled", v); return super.setDisabled(v); }
  getValue() { return this.inputEl.checked; }
  setValue(v, byUser) {
    const changed = byUser || this._value !== undefined && this._value !== !!v;
    this._value = this.inputEl.checked = !!v;
    this.toggleEl.toggleClass("is-enabled", !!v);
    if (changed) this._change?.(!!v);
    return this;
  }
  setTooltip(t, o) { setTooltip(this.toggleEl, t, o); return this; }
  onChange(fn) { this._change = fn; return this; }
}
export class DropdownComponent extends ValueComponent {
  constructor(el) {
    super();
    this.selectEl = el.createEl("select", "dropdown");
    this.selectEl.addEventListener("change", () => this._change?.(this.getValue()));
  }
  setDisabled(v) { this.selectEl.disabled = v; return super.setDisabled(v); }
  addOption(value, text) { this.selectEl.createEl("option", { value, text }); return this; }
  addOptions(o) { for (const [k, v] of Object.entries(o)) this.addOption(k, v); return this; }
  getValue() { return this.selectEl.value; }
  setValue(v) { this.selectEl.value = v; return this; }
  onChange(fn) { this._change = fn; return this; }
}
export class SliderComponent extends ValueComponent {
  constructor(el) {
    super();
    this.sliderEl = el.createEl("input", { cls: "slider", type: "range" });
    this.sliderEl.addEventListener("input", () => { if (this.instant) this.#changed(); this.#tip(); });
    this.sliderEl.addEventListener("change", () => this.#changed());
  }
  #changed() { const v = this.getValue(); if (v !== this._last) { this._last = v; this._change?.(v); } }
  #tip() { if (this.dynamic) displayTooltip(this.sliderEl, this.getValuePretty()); }
  setDisabled(v) { this.sliderEl.disabled = v; return super.setDisabled(v); }
  setInstant(v) { this.instant = v; return this; }
  setLimits(min, max, step) { this.sliderEl.setAttrs({ min, max, step }); return this; }
  getValue() { return this.sliderEl.valueAsNumber; }
  setValue(v) { this.sliderEl.value = v; this._last = this.getValue(); return this; }
  getValuePretty() { return this._format ? this._format(this.getValue()) : String(this.getValue()); }
  setDisplayFormat(fn) { this._format = fn; return this; }
  setDynamicTooltip() { this.dynamic = true; return this; }
  showTooltip() { displayTooltip(this.sliderEl, this.getValuePretty()); }
  onChange(fn) { this._change = fn; return this; }
}
export class ColorComponent extends ValueComponent {
  constructor(el) {
    super();
    this.colorPickerEl = el.createEl("input", { type: "color" });
    this.colorPickerEl.addEventListener("input", () => this._change?.(this.getValue()));
  }
  setDisabled(v) { this.colorPickerEl.disabled = v; return super.setDisabled(v); }
  getValue() { return this.colorPickerEl.value; }
  setValue(v) { this.colorPickerEl.value = v; return this; }
  getValueRgb() { const n = parseInt(this.getValue().slice(1), 16); return { r: n >> 16, g: (n >> 8) & 255, b: n & 255 }; }
  setValueRgb({ r, g, b }) { return this.setValue("#" + [r, g, b].map((x) => Math.round(x).toString(16).padStart(2, "0")).join("")); }
  getValueHsl() {
    const { r, g, b } = this.getValueRgb(), [R, G, B] = [r / 255, g / 255, b / 255];
    const max = Math.max(R, G, B), min = Math.min(R, G, B), d = max - min, l = (max + min) / 2;
    const h = !d ? 0 : max === R ? ((G - B) / d + 6) % 6 : max === G ? (B - R) / d + 2 : (R - G) / d + 4;
    return { h: Math.round(h * 60), s: Math.round(d ? (100 * d) / (1 - Math.abs(2 * l - 1)) : 0), l: Math.round(l * 100) };
  }
  setValueHsl({ h, s, l }) {
    const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
    const f = (n) => { const k = (n + h / 30) % 12; return 255 * (l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))); };
    return this.setValueRgb({ r: f(0), g: f(8), b: f(4) });
  }
  onChange(fn) { this._change = fn; return this; }
}
export class ProgressBarComponent extends ValueComponent {
  constructor(el) { super(); this.progressBar = el.createEl("progress", { attr: { max: 100 } }); }
  getValue() { return this.progressBar.value; }
  setValue(v) { this.progressBar.value = v; return this; }
}
export class ButtonComponent extends BaseComponent {
  constructor(el) { super(); this.buttonEl = el.createEl("button"); }
  setDisabled(v) { this.buttonEl.disabled = v; return super.setDisabled(v); }
  setCta() { this.buttonEl.addClass("mod-cta"); return this; }
  removeCta() { this.buttonEl.removeClass("mod-cta"); return this; }
  setWarning() { this.buttonEl.addClass("mod-warning"); return this; }
  setDestructive() { return this.setWarning(); }
  removeDestructive() { this.buttonEl.removeClass("mod-warning"); return this; }
  setLoading(v) { this.buttonEl.toggleClass("mod-loading", v); return this; }
  setTooltip(t, o) { setTooltip(this.buttonEl, t, o); return this; }
  setButtonText(t) { this.buttonEl.setText(t); return this; }
  setIcon(id) { setIcon(this.buttonEl, id); return this; }
  setClass(c) { this.buttonEl.addClass(c); return this; }
  onClick(fn) { this.buttonEl.onclick = (e) => fn(e); return this; }
}
export class ConfirmationButton extends ButtonComponent {}
export class ExtraButtonComponent extends BaseComponent {
  constructor(el) { super(); this.extraSettingsEl = el.createDiv("clickable-icon extra-setting-button"); this.setIcon("settings"); }
  setDisabled(v) { this.extraSettingsEl.toggleClass("is-disabled", v); return super.setDisabled(v); }
  setTooltip(t, o) { setTooltip(this.extraSettingsEl, t, o); return this; }
  setIcon(id) { setIcon(this.extraSettingsEl, id); return this; }
  onClick(fn) { this.extraSettingsEl.onclick = () => { if (!this.disabled) fn(); }; return this; }
}
export class DisplayValueComponent extends BaseComponent {
  constructor(el) { super(); this.valueEl = el.createDiv("setting-display-value"); }
  setValue(v) { this.valueEl.setText(v); return this; }
  setStatus(s) { this.valueEl.setAttribute("data-status", s ?? ""); return this; }
}
export class SecretComponent extends InputComponent {
  constructor(app, el) { super(el.createEl("input", { type: "password", attr: { autocomplete: "off" } })); this.app = app; }
}

// Settings --------------------------------------------------------------------
export class Setting {
  components = [];
  errorEl = null;
  constructor(container) {
    this.settingEl = container.createDiv("setting-item");
    this.infoEl = this.settingEl.createDiv("setting-item-info");
    this.nameEl = this.infoEl.createDiv("setting-item-name");
    this.descEl = this.infoEl.createDiv("setting-item-description");
    this.controlEl = this.settingEl.createDiv("setting-item-control");
  }
  setName(v) { this.nameEl.setText(v); return this; }
  setDesc(v) { this.descEl.setText(v); return this; }
  setClass(c) { this.settingEl.addClass(c); return this; }
  setTooltip(t, o) { setTooltip(this.nameEl, t, o); return this; }
  setHeading() { this.settingEl.addClass("setting-item-heading"); return this; }
  setNoInfo() { this.infoEl.remove(); return this; }
  setDisabled(v) { this.settingEl.toggleClass("is-disabled", v); for (const c of this.components) c.setDisabled(v); return this; }
  setNavigable(fn) { this.settingEl.addClass("is-navigable"); if (typeof fn === "function") this.settingEl.addEventListener("click", fn); return this; }
  setVisibility(v) { this.settingEl.toggle(v); return this; }
  setErrorMessage(m) {
    this.errorEl?.remove();
    this.errorEl = m == null ? null : this.infoEl.createDiv({ cls: "setting-item-error", text: m });
    return this;
  }
  #add(component, fn) { this.components.push(component); fn(component); return this; }
  addButton(fn) { return this.#add(new ButtonComponent(this.controlEl), fn); }
  addExtraButton(fn) { return this.#add(new ExtraButtonComponent(this.controlEl), fn); }
  addToggle(fn) { this.settingEl.addClass("mod-toggle"); return this.#add(new ToggleComponent(this.controlEl), fn); }
  addText(fn) { return this.#add(new TextComponent(this.controlEl), fn); }
  addSearch(fn) { return this.#add(new SearchComponent(this.controlEl), fn); }
  addTextArea(fn) { return this.#add(new TextAreaComponent(this.controlEl), fn); }
  addMomentFormat(fn) { return this.#add(new MomentFormatComponent(this.controlEl), fn); }
  addDropdown(fn) { return this.#add(new DropdownComponent(this.controlEl), fn); }
  addColorPicker(fn) { return this.#add(new ColorComponent(this.controlEl), fn); }
  addProgressBar(fn) { return this.#add(new ProgressBarComponent(this.controlEl), fn); }
  addSlider(fn) { return this.#add(new SliderComponent(this.controlEl), fn); }
  addDisplayValue(fn) { return this.#add(new DisplayValueComponent(this.controlEl), fn); }
  addComponent(fn) { this.components.push(fn(this.controlEl)); return this; }
  then(fn) { fn(this); return this; }
  clear() { this.controlEl.empty(); this.components = []; return this; }
}
export class SettingGroup {
  constructor(container) {
    this.groupEl = container.createDiv("setting-group");
    this.headerEl = this.groupEl.createDiv("setting-group-header");
    this.listEl = this.groupEl.createDiv("setting-items");
  }
  setHeading(t) { (this.headingEl ??= this.headerEl.createDiv("setting-item-name")).setText(t); return this; }
  addClass(...c) { this.groupEl.addClass(...c); return this; }
  addSetting(fn) { fn(new Setting(this.listEl)); return this; }
  addSearch(fn) { fn(new SearchComponent(this.headerEl)); return this; }
  addExtraButton(fn) { fn(new ExtraButtonComponent(this.headerEl)); return this; }
}
export class SettingTab {
  icon = "";
  settingItems = [];
  containerEl = createDiv("vertical-tab-content");
  getSettingDefinitions() { return []; }
  getControlValue(key) { return this.plugin?.settings?.[key]; }
  async setControlValue(key, value) {
    if (!this.plugin) return;
    (this.plugin.settings ??= {})[key] = value;
    await (this.plugin.saveSettings?.() ?? this.plugin.saveData(this.plugin.settings));
  }
  update() { this.settingItems = this.getSettingDefinitions(); this.containerEl.empty(); renderDefinitions(this, this.settingItems, new SettingGroup(this.containerEl)); }
  #elements = new Map();
  /** Where a definition from `getSettingDefinitions` is shown. */
  getElementForDefinition(item) { return this.#elements.get(item) ?? null; }
  keepElement(item, el) { this.#elements.set(item, el); }
  refreshDomState() {}
  /** Tabs that only declare definitions do not override this. */
  display() { this.update(); }
  hide() {}
}
/** Renders the declarative form of a settings tab. */
function renderDefinitions(tab, items, parent) {
  const el = parent.listEl;
  for (const item of items ?? []) {
    if (item.items) {
      const group = new SettingGroup(parent.groupEl);
      tab.keepElement(item, group.groupEl);
      if (item.heading) group.setHeading(item.heading);
      renderDefinitions(tab, typeof item.items === "function" ? item.items() : item.items, group);
      continue;
    }
    const setting = new Setting(el).setName(item.name ?? "").setDesc(item.desc ?? "");
    tab.keepElement(item, setting.settingEl);
    item.render?.(setting, parent);
    const c = item.control;
    if (!c) continue;
    const add = { toggle: "addToggle", dropdown: "addDropdown", slider: "addSlider", textarea: "addTextArea", color: "addColorPicker", number: "addText" }[c.type] ?? "addText";
    setting[add]((x) => {
      if (c.options) x.addOptions?.(c.options);
      if (c.type === "slider") x.setLimits(c.min, c.max, c.step);
      if (c.placeholder) x.setPlaceholder?.(c.placeholder);
      x.setValue(tab.getControlValue(c.key) ?? c.defaultValue ?? "");
      x.onChange((v) => tab.setControlValue(c.key, c.type === "number" ? Number(v) : v));
    });
  }
}
export class PluginSettingTab extends SettingTab {
  constructor(app, plugin) { super(); this.app = app; this.plugin = plugin; this.id = plugin?.manifest?.id ?? ""; this.name = plugin?.manifest?.name ?? ""; }
}
export class SettingPage {
  title = "";
  rootEl = createDiv("setting-page");
  titlebarEl = this.rootEl.createDiv("setting-page-titlebar");
  containerEl = this.rootEl.createDiv("setting-page-content");
  display() {}
  hide() {}
}

// Overlays ------------------------------------------------------------------
export class Notice {
  constructor(message, duration = 5000) {
    const box = document.querySelector(".notice-container") ?? document.body.createDiv("notice-container");
    this.containerEl = this.noticeEl = box.createDiv("notice");
    this.messageEl = this.noticeEl.createDiv("notice-message");
    this.setMessage(message);
    this.noticeEl.addEventListener("click", () => this.hide());
    if (duration) setTimeout(() => this.hide(), duration);
  }
  setMessage(m) { this.messageEl.setText(m); return this; }
  hide() { this.noticeEl.remove(); }
}

export class Modal {
  shouldRestoreSelection = true;
  constructor(app) {
    this.app = app;
    this.scope = new Scope(app?.scope);
    this.scope.register([], "Escape", () => { this.close(); return false; });
    this.containerEl = createDiv("modal-container mod-dim");
    this.bgEl = this.containerEl.createDiv("modal-bg");
    this.modalEl = this.containerEl.createDiv("modal");
    this.closeButtonEl = this.modalEl.createDiv("modal-close-button");
    this.headerEl = this.modalEl.createDiv("modal-header");
    this.titleEl = this.headerEl.createDiv("modal-title");
    this.contentEl = this.modalEl.createDiv("modal-content");
    this.bgEl.addEventListener("click", () => this.close());
    this.closeButtonEl.addEventListener("click", () => this.close());
  }
  open() {
    if (this.containerEl.isConnected) return;
    this._focus = document.activeElement;
    document.body.appendChild(this.containerEl);
    this.app.keymap.pushScope(this.scope);
    return this.onOpen();
  }
  close() {
    if (!this.containerEl.isConnected) return;
    this.app.keymap.popScope(this.scope);
    this.containerEl.remove();
    if (this.shouldRestoreSelection) this._focus?.focus?.();
    this.onClose();
    this._closed?.();
  }
  onHistoryBack() { this.close(); }
  onOpen() {}
  onClose() {}
  setTitle(t) { this.titleEl.setText(t); return this; }
  setContent(c) { this.contentEl.setText(c); return this; }
  setCloseCallback(fn) { this._closed = fn; return this; }
}
export class ConfirmationModal extends Modal {
  buttonContainerEl = this.modalEl.createDiv("modal-button-container");
  addClass(c) { this.modalEl.addClass(c); return this; }
  addCheckbox(text, fn) {
    const label = this.buttonContainerEl.createEl("label", "mod-checkbox");
    const box = label.createEl("input", { type: "checkbox" });
    label.appendText(text);
    box.addEventListener("change", () => fn(box.checked));
    return this;
  }
  addButton(fn) { fn(new ConfirmationButton(this.buttonContainerEl)); return this; }
  addCancelButton(text = "Cancel") { return this.addButton((b) => b.setButtonText(text).onClick(() => this.close())); }
}

/** The list shared by every kind of suggestion popup. */
class SuggestList {
  items = [];
  suggestions = [];
  selectedItem = 0;
  constructor(owner, el, scope) {
    this.owner = owner; this.containerEl = el;
    const move = (d) => () => { this.setSelectedItem(this.selectedItem + d, true); return false; };
    scope.register([], "ArrowDown", move(1));
    scope.register([], "ArrowUp", move(-1));
    scope.register([], "Enter", (e) => { this.useSelectedItem(e); return false; });
    el.on("click", ".suggestion-item", (e, t) => { this.setSelectedItem(this.suggestions.indexOf(t)); this.useSelectedItem(e); });
    el.on("mousemove", ".suggestion-item", (e, t) => this.setSelectedItem(this.suggestions.indexOf(t)));
    el.addEventListener("mousedown", (e) => e.preventDefault());
  }
  get values() { return this.items; }
  addMessage(text) { return this.containerEl.createDiv({ cls: "suggestion-empty", text }); }
  setSuggestions(items) {
    items ??= [];
    this.items = items;
    this.containerEl.empty();
    this.suggestions = items.map((v) => { const el = this.containerEl.createDiv("suggestion-item"); this.owner.renderSuggestion(v, el); return el; });
    this.setSelectedItem(0);
  }
  setSelectedItem(i, scroll) {
    if (!this.items.length) return;
    this.suggestions[this.selectedItem]?.removeClass("is-selected");
    this.selectedItem = (i + this.items.length) % this.items.length;
    const el = this.suggestions[this.selectedItem];
    el.addClass("is-selected");
    if (scroll) el.scrollIntoView({ block: "nearest" });
    this.owner.onSelectedChange?.(this.items[this.selectedItem]);
  }
  useSelectedItem(e) { if (this.items.length) this.owner.selectSuggestion(this.items[this.selectedItem], e); }
}
const showInstructions = (el, list) => {
  el.empty();
  for (const { command, purpose } of list) {
    const row = el.createDiv("prompt-instruction");
    row.createSpan({ cls: "prompt-instruction-command", text: command });
    row.createSpan({ text: purpose });
  }
};

export class SuggestModal extends Modal {
  limit = 100;
  emptyStateText = "No results found.";
  constructor(app) {
    super(app);
    this.modalEl.className = "prompt";
    this.modalEl.empty();
    this.inputEl = this.modalEl.createDiv("prompt-input-container").createEl("input", { cls: "prompt-input", type: "text", attr: { spellcheck: "false" } });
    this.resultContainerEl = this.modalEl.createDiv("prompt-results");
    this.instructionsEl = this.modalEl.createDiv("prompt-instructions");
    this.chooser = new SuggestList(this, this.resultContainerEl, this.scope);
    this.inputEl.addEventListener("input", () => this.updateSuggestions());
  }
  open() { const r = super.open(); this.inputEl.focus(); this.updateSuggestions(); return r; }
  async updateSuggestions() {
    const run = (this._run = (this._run ?? 0) + 1);
    const items = (await this.getSuggestions(this.inputEl.value)) ?? [];
    if (run !== this._run) return;
    this.chooser.setSuggestions(this.limit ? items.slice(0, this.limit) : items);
    if (!items.length) this.onNoSuggestion();
  }
  setPlaceholder(t) { this.inputEl.placeholder = t; }
  setInstructions(list) { showInstructions(this.instructionsEl, list); }
  onNoSuggestion() { if (this.emptyStateText) this.resultContainerEl.createDiv({ cls: "suggestion-empty", text: this.emptyStateText }); }
  selectSuggestion(v, e) { this.close(); this.onChooseSuggestion(v, e); }
  selectActiveSuggestion(e) { this.chooser.useSelectedItem(e); }
  getSuggestions() { return []; }
  renderSuggestion() {}
  onChooseSuggestion() {}
}
export class FuzzySuggestModal extends SuggestModal {
  getSuggestions(query) {
    const match = prepareFuzzySearch(query);
    const found = (this.getItems() ?? []).map((item) => ({ item, match: match(this.getItemText(item)) })).filter((r) => r.match);
    return query.trim() ? sortSearchResults(found) : found;
  }
  renderSuggestion(r, el) { renderResults(el, this.getItemText(r.item), r.match); }
  onChooseSuggestion(r, e) { this.onChooseItem(r.item, e); }
  getItems() { return []; }
  getItemText(v) { return String(v); }
  onChooseItem() {}
}

export class PopoverSuggest {
  isOpen = false;
  constructor(app, scope) {
    this.app = app;
    this.scope = scope ?? new Scope(app.scope);
    this.scope.register([], "Escape", () => { this.close(); return false; });
    this.suggestEl = createDiv("suggestion-container");
    this.suggestInnerEl = this.suggestEl.createDiv("suggestion");
    this.suggestions = new SuggestList(this, this.suggestInnerEl, this.scope);
  }
  open() {
    if (this.isOpen) return;
    this.isOpen = true;
    document.body.appendChild(this.suggestEl);
    this.app.keymap.pushScope(this.scope);
  }
  close() {
    if (!this.isOpen) return;
    this.isOpen = false;
    this.app.keymap.popScope(this.scope);
    this.suggestEl.remove();
  }
  reposition(rect) { place(this.suggestEl, rect); }
  onHistoryBack() { this.close(); }
  renderSuggestion() {}
  selectSuggestion() {}
}
export class AbstractInputSuggest extends PopoverSuggest {
  limit = 100;
  constructor(app, input) {
    super(app);
    this.textInputEl = input;
    const update = async () => {
      const items = ((await this.getSuggestions(this.getValue())) ?? []).slice(0, this.limit || undefined);
      if (!items.length || !input.isActiveElement()) return this.close();
      this.open();
      this.suggestions.setSuggestions(items);
      this.reposition(input.getBoundingClientRect());
    };
    input.addEventListener("input", update);
    input.addEventListener("focus", update);
    input.addEventListener("blur", () => this.close());
  }
  getValue() { return this.textInputEl.value ?? this.textInputEl.textContent; }
  setValue(v) { "value" in this.textInputEl ? (this.textInputEl.value = v) : this.textInputEl.setText(v); }
  getSuggestions() { return []; }
  selectSuggestion(v, e) { this._select?.(v, e); }
  onSelect(fn) { this._select = fn; return this; }
}
export class EditorSuggest extends PopoverSuggest {
  context = null;
  limit = 100;
  setInstructions(list) { showInstructions(this.instructionsEl ??= this.suggestEl.createDiv("prompt-instructions"), list); }
  onTrigger() { return null; }
  getSuggestions() { return []; }
  close() { super.close(); this.context = null; }
  /** Called after every edit or cursor move. Returns whether this popup took over. */
  trigger(editor, file) {
    const at = this.onTrigger(editor.getCursor(), editor, file);
    if (!at) { this.close(); return false; }
    const context = (this.context = { ...at, editor, file });
    Promise.resolve(this.getSuggestions(context)).then((items) => {
      if (this.context !== context) return;
      if (!items?.length) return this.close();
      this.open();
      this.context = context;
      this.suggestions.setSuggestions(items.slice(0, this.limit || undefined));
      const r = editor.cm.coordsAtPos(editor.posToOffset(at.start));
      if (r) this.reposition(r);
    }, reportError);
    return true;
  }
}

export class MenuSeparator { dom = createDiv("menu-separator"); }
export class MenuItem {
  constructor(menu) {
    this.menu = menu;
    this.dom = createDiv("menu-item tappable");
    this.iconEl = this.dom.createDiv("menu-item-icon");
    this.titleEl = this.dom.createDiv("menu-item-title");
    this.dom.addEventListener("click", (e) => {
      if (this.disabled || this.submenu) return;
      menu.hide();
      this.callback?.(e);
    });
  }
  setTitle(t) { this.titleEl.setText(t); return this; }
  setIcon(id) { setIcon(this.iconEl, id); return this; }
  setChecked(v) { this.checked = v; this.dom.toggleClass("mod-checked", !!v); return this; }
  setActive(v) { return this.setChecked(v); }
  setDisabled(v) { this.disabled = v; this.dom.toggleClass("is-disabled", v); return this; }
  setWarning(v) { this.dom.toggleClass("is-warning", v); return this; }
  setIsLabel(v) { this.disabled = v; this.dom.toggleClass("is-label", v); return this; }
  setSection(s) { this.section = s; return this; }
  onClick(fn) { this.callback = fn; return this; }
  setSubmenu() {
    this.submenu ??= new Menu();
    this.dom.addClass("has-submenu");
    this.dom.onmouseenter = () => { const r = this.dom.getBoundingClientRect(); this.submenu.showAtPosition({ x: r.right, y: r.top }); };
    return this.submenu;
  }
}
export class Menu extends Component {
  items = [];
  #hide = [];
  dom = createDiv("menu");
  selected = -1;
  scope = new Scope();
  constructor() {
    super();
    for (const [key, fn] of [["ArrowUp", (e) => this.onArrowUp(e)], ["ArrowDown", (e) => this.onArrowDown(e)], ["ArrowLeft", (e) => this.onArrowLeft(e)], ["ArrowRight", (e) => this.onArrowRight(e)], ["Enter", (e) => this.onEnter(e)], ["Escape", () => { this.hide(); return false; }]]) this.scope.register([], key, fn);
  }
  select(n) {
    this.items[this.selected]?.dom?.removeClass("selected");
    this.selected = n;
    this.items[n]?.dom?.addClass("selected");
    this.items[n]?.dom?.scrollIntoView({ block: "nearest" });
  }
  #move(by) {
    const can = (i) => i instanceof MenuItem && !i.disabled && i.dom.isConnected, count = this.items.length;
    for (let step = 1; step <= count; step++) {
      const n = (((this.selected < 0 && by < 0 ? 0 : this.selected) + by * step) % count + count) % count;
      if (can(this.items[n])) { this.select(n); break; }
    }
    return false;
  }
  onArrowUp() { return this.#move(-1); }
  onArrowDown() { return this.#move(1); }
  onArrowLeft() { return false; }
  onArrowRight() { return false; }
  onEnter() { this.items[this.selected]?.dom?.click(); return false; }
  addItem(fn) { const i = new MenuItem(this); this.items.push(i); fn(i); return this; }
  addSeparator() { this.items.push(new MenuSeparator()); return this; }
  addSections() { return this; }
  setNoIcon() { this.dom.addClass("mod-no-icon"); return this; }
  setUseNativeMenu() { return this; }
  setParentElement(el) { this.parentEl = el; return this; }
  showAtMouseEvent(e) { return this.showAtPosition({ x: e.clientX, y: e.clientY }); }
  showAtPosition({ x, y }) {
    this.dom.empty();
    // Items of one section sit together, in the order the sections first appear.
    const sections = [...new Set(this.items.map((i) => i.section ?? ""))];
    sections.forEach((s, n) => {
      if (n) this.dom.createDiv("menu-separator");
      for (const i of this.items.filter((i) => (i.section ?? "") === s)) this.dom.appendChild(i.dom);
    });
    document.body.appendChild(this.dom);
    place(this.dom, { left: x, right: x, top: y, bottom: y });
    this.load();
    window.app?.keymap?.pushScope(this.scope);
    this.register(() => window.app?.keymap?.popScope(this.scope));
    const outside = (e) => { if (!this.dom.contains(e.target) && !e.target.closest?.(".menu")) this.hide(); };
    setTimeout(() => window.addEventListener("mousedown", outside, true));
    this.register(() => window.removeEventListener("mousedown", outside, true));
    return this;
  }
  hide() {
    if (!this.dom.isConnected) return this;
    for (const i of this.items) i.submenu?.hide();
    this.dom.remove();
    this.unload();
    for (const fn of this.#hide) fn();
    return this;
  }
  close() { this.hide(); }
  onHistoryBack() { this.hide(); }
  onHide(fn) { this.#hide.push(fn); }
  static forEvent(e) {
    if (!e._menu) { e._menu = new Menu(); e.preventDefault(); setTimeout(() => e._menu.showAtMouseEvent(e)); }
    return e._menu;
  }
}

export const PopoverState = { Showing: 0, Shown: 1, Hiding: 2, Hidden: 3 };
export class HoverPopover extends Component {
  constructor(parent, target, waitTime = 300) {
    super();
    this.parent = parent; this.targetEl = target; this.state = PopoverState.Showing;
    this.hoverEl = createDiv("popover hover-popover");
    if (parent) { parent.hoverPopover?.hide(); parent.hoverPopover = this; }
    let timer = setTimeout(() => this.show(), waitTime);
    const leave = () => { clearTimeout(timer); timer = setTimeout(() => this.hide(), 200); };
    const enter = () => { if (this.state === PopoverState.Shown) clearTimeout(timer); };
    for (const el of [target, this.hoverEl]) { el?.addEventListener("mouseleave", leave); el?.addEventListener("mouseenter", enter); }
  }
  show() {
    this.state = PopoverState.Shown;
    document.body.appendChild(this.hoverEl);
    if (this.targetEl) place(this.hoverEl, this.targetEl.getBoundingClientRect());
    this.load();
  }
  hide() {
    this.state = PopoverState.Hidden;
    this.hoverEl.remove();
    if (this.parent?.hoverPopover === this) this.parent.hoverPopover = null;
    this.unload();
  }
}
