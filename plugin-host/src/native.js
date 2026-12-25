/** The backend provided by the `vellum-plugins` program. */
export async function nativeBackend(token) {
  const call = async (operation, args = {}, body = null) => {
    const query = Object.entries(args).map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join("&");
    const res = await fetch(`/rpc/${operation}?${query}`, { method: "POST", headers: { "X-Vellum-Token": token }, body });
    if (!res.ok) throw Object.assign(new Error(`${await res.text()}${args.path ? `: ${args.path}` : ""}`), { code: res.status === 404 ? "ENOENT" : "EIO" });
    return res;
  };
  const json = async (...args) => (await call(...args)).json();
  const info = await json("info");
  return {
    ...info,
    entries: () => json("entries"), plugins: () => json("plugins"),
    stat: (path) => json("stat", { path }), list: (path) => json("list", { path }),
    read: async (path) => (await call("read", { path })).arrayBuffer(),
    write: (path, data) => call("write", { path }, data),
    mkdir: (path) => call("mkdir", { path }), remove: (path, recursive) => call("remove", { path, recursive: !!recursive }),
    rename: (path, to) => call("rename", { path, to }), trash: (path) => json("trash", { path }),
    resourceUrl: (path) => `vellum://app/vault/${token}/${path.split("/").map(encodeURIComponent).join("/")}`,
    async request({ url, method, headers = {}, contentType, body }) {
      if (contentType) headers = { ...headers, "Content-Type": contentType };
      const res = new Uint8Array(await (await call("request", {}, new Blob([JSON.stringify({ url, method, headers }), "\n", body ?? ""]))).arrayBuffer());
      const split = res.indexOf(10), head = JSON.parse(new TextDecoder().decode(res.subarray(0, split)));
      return { ...head, body: res.slice(split + 1).buffer };
    },
    openExternal: (url) => call("open", { url }).then(() => {}),
    report: (data) => call("report", {}, JSON.stringify(data)),
  };
}
