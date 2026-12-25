// Links and addresses. Nothing may take the page itself elsewhere, since that would end the app.
import { Notice } from "./ui.js";

const tell = (e) => { new Notice(String(e?.message ?? e)); };

/** What `obsidian://` addresses do, apart from those of plugins. */
async function act(app, url) {
  const { workspace, vault } = app, action = url.hostname || url.pathname.replace(/^\/+/, "");
  const params = { ...Object.fromEntries(url.searchParams), action };
  const handler = workspace.protocolHandlers.get(action);
  if (handler) return handler(params);
  if (params.vault && ![vault.getName(), app.appId].includes(params.vault)) throw new Error(`The link leads to another vault, “${params.vault}”`);
  if (action === "open" && params.file) return workspace.openLinkText(params.file, "", params.paneType === "tab" ? "tab" : false);
  if (action === "new" && (params.file || params.name)) {
    const name = params.file || params.name, path = /\.\w+$/.test(name) ? name : name + ".md", old = vault.getFileByPath(path);
    const file = old ?? (await vault.create(path, params.content ?? ""));
    if (old && params.append !== undefined) await vault.append(old, params.content ?? "");
    else if (old && params.overwrite !== undefined) await vault.modify(old, params.content ?? "");
    if (params.silent === undefined) await workspace.getLeaf().openFile(file);
    return;
  }
  throw new Error(`Nothing here opens obsidian://${action}`);
}

export function openAddress(app, address) {
  let url;
  try { url = new URL(address, document.baseURI); } catch { return tell(`“${address}” is not an address`); }
  if (url.protocol === "obsidian:") act(app, url).catch(tell);
  else if (["http:", "https:", "mailto:"].includes(url.protocol) && url.origin !== location.origin) Promise.resolve(app.backend.openExternal(url.href)).catch(tell);
}

const sourceOf = (app, el) => {
  let path = null;
  app.workspace.iterateAllLeaves((l) => { if (l.view.containerEl?.contains(el)) path = l.view.file?.path ?? null; });
  return path ?? app.workspace.getActiveFile()?.path ?? "";
};

export function installLinks(app) {
  const original = window.open;
  window.open = function (address, ...rest) {
    if (!address || /^(about|blob|data):/i.test(address)) return original.call(window, address, ...rest);
    openAddress(app, String(address));
    return null;
  };
  // Heard last, so that plugins can do something else with a click.
  const follow = (e) => {
    const a = e.target.closest?.("a");
    if (!a || e.defaultPrevented || e.button > 1) return;
    const href = a.getAttribute("href") ?? a.dataset.href;
    if (!href || a.hasAttribute("download")) return;
    e.preventDefault();
    if (a.hasClass("internal-link")) app.workspace.openLinkText(a.dataset.href ?? href, sourceOf(app, a), e.ctrlKey || e.metaKey || e.button === 1 ? "tab" : false).catch(tell);
    else if (href.startsWith("#")) {
      // Footnotes and other places in the same note.
      const id = CSS.escape(decodeURIComponent(href.slice(1)));
      if (id) (a.closest(".markdown-rendered, .markdown-preview-view, .view-content") ?? document).querySelector(`#${id}`)?.scrollIntoView({ block: "center" });
    } else openAddress(app, href);
  };
  window.addEventListener("click", follow);
  window.addEventListener("auxclick", follow);
  // `location.href = …`. Older versions of WebKit have no way to stop it.
  window.navigation?.addEventListener("navigate", (e) => {
    const to = e.destination.url;
    if (e.navigationType === "reload" || e.downloadRequest !== null && e.downloadRequest !== undefined || !e.cancelable || to.split("#")[0] === location.href.split("#")[0]) return;
    e.preventDefault();
    openAddress(app, to);
  });
}
