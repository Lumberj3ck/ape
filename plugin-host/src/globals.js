// Imported first: some bundled libraries read these while they load.
const hrtime = () => [Math.floor(performance.now() / 1e3), Math.round((performance.now() % 1e3) * 1e6)];
hrtime.bigint = () => BigInt(Math.round(performance.now() * 1e6));
window.process = {
  platform: "linux", arch: "x64", env: {}, argv: [], execArgv: [], pid: 1, type: "renderer",
  version: "v22.0.0", versions: { node: "22.0.0", electron: "39.0.0", chrome: "142.0.0" },
  cwd: () => "/", umask: () => 18, getuid: () => 1000, binding() { throw new Error("Not available to plugins: process.binding"); }, nextTick: (fn, ...args) => queueMicrotask(() => fn(...args)), hrtime, uptime: () => performance.now() / 1e3,
  on() {}, once() {}, off() {}, addListener() {}, removeListener() {}, removeAllListeners() {}, emit() {}, emitWarning() {}, listeners: () => [],
  memoryUsage: () => ({ rss: 0, heapUsed: 0, heapTotal: 0 }), stdout: { write() {}, isTTY: false }, stderr: { write() {}, isTTY: false }, stdin: {},
};
window.global = window;
