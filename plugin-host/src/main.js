import "./polyfills.js";
import "./globals.js";
import { install } from "./dom.js";
import { moment } from "./base.js";
import { App } from "./app.js";
import { installLinks } from "./links.js";
import "./shell.js";
import { Buffer } from "buffer";
import "./legacy.js";

install();
Object.assign(window, { moment, Buffer });

/** Starts the app on a backend; see `memory.js` for what a backend provides. */
window.vellumStart = async (backend) => {
  const app = (window.app = new App(backend));
  window.require = (name) => app.plugins.require(name);
  window.electron = window.require("electron");
  window.electronWindow = window.electron.remote.getCurrentWindow();
  installLinks(app);
  await app.start();
  return app;
};
