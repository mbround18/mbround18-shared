import { runInNewContext } from "node:vm";
import { describe, expect, it, vi } from "vitest";
import type { Plugin, ResolvedConfig, Rollup } from "vite";
import { offlineShell, type OfflineShellOptions } from "./offline-shell.ts";

const ORIGIN = "https://app.test";

// ---------------------------------------------------------------------------------------------
// Build side: run the plugin's hooks the way Vite does and capture the emitted worker.

interface FakeChunk {
  readonly type: "chunk";
  readonly fileName: string;
  readonly isEntry: boolean;
  readonly imports: readonly string[];
}
interface FakeAsset {
  readonly type: "asset";
  readonly fileName: string;
}

const chunk = (fileName: string, isEntry = false, imports: readonly string[] = []): FakeChunk => ({
  type: "chunk",
  fileName,
  isEntry,
  imports,
});
const asset = (fileName: string): FakeAsset => ({ type: "asset", fileName });

function bundleOf(...items: (FakeChunk | FakeAsset)[]): Rollup.OutputBundle {
  return Object.fromEntries(items.map((i) => [i.fileName, i])) as unknown as Rollup.OutputBundle;
}

const DEFAULT_BUNDLE = (): Rollup.OutputBundle =>
  bundleOf(
    asset("index.html"),
    chunk("assets/index-AAAA.js", true, ["assets/vendor-react-BBBB.js"]),
    chunk("assets/vendor-react-BBBB.js"),
    chunk("assets/Offline-CCCC.js"),
    asset("assets/index-DDDD.css"),
    asset("assets/mbr_offline-EEEE.wasm"),
    asset("favicon.svg"),
  );

interface Emitted {
  readonly fileName: string;
  readonly source: string;
}

function build(opts?: OfflineShellOptions, bundle: Rollup.OutputBundle = DEFAULT_BUNDLE()): Emitted {
  const plugin: Plugin = offlineShell(opts);
  const { configResolved, generateBundle } = plugin;
  if (typeof configResolved !== "function") throw new Error("expected configResolved");
  const handler = typeof generateBundle === "function" ? generateBundle : generateBundle?.handler;
  if (handler === undefined) throw new Error("expected generateBundle");
  const config = { base: "/", build: { assetsDir: "assets" } } as unknown as ResolvedConfig;
  void configResolved.call(undefined as never, config);
  const emitted: Emitted[] = [];
  const ctx = {
    emitFile: (file: { type: string; fileName: string; source: string }) => {
      emitted.push({ fileName: file.fileName, source: file.source });
      return file.fileName;
    },
  };
  void handler.call(ctx as never, {} as never, bundle, false);
  expect(emitted).toHaveLength(1);
  const [first] = emitted;
  if (first === undefined) throw new Error("nothing emitted");
  return first;
}

// ---------------------------------------------------------------------------------------------
// Worker side: a fake `self`/`caches`/`fetch` to run the emitted script against.

interface FakeResponse {
  readonly ok: boolean;
  readonly status: number;
  readonly type: "basic" | "cors" | "opaque" | "error";
  readonly redirected: boolean;
  readonly body: string;
  clone: () => FakeResponse;
}

function response(body: string, init: Partial<Omit<FakeResponse, "body" | "clone">> = {}): FakeResponse {
  const r: FakeResponse = {
    ok: init.ok ?? (init.status ?? 200) < 300,
    status: init.status ?? 200,
    type: init.type ?? "basic",
    redirected: init.redirected ?? false,
    body,
    clone: () => r,
  };
  return r;
}

interface FakeRequest {
  readonly url: string;
  readonly method: string;
  readonly mode: string;
  readonly headers: Headers;
}

function request(path: string, init: { method?: string; mode?: string; headers?: Record<string, string> } = {}): FakeRequest {
  return {
    url: new URL(path, ORIGIN).href,
    method: init.method ?? "GET",
    mode: init.mode ?? "cors",
    headers: new Headers(init.headers),
  };
}

const keyOf = (r: FakeRequest | string): string => (typeof r === "string" ? new URL(r, ORIGIN).href : r.url);

class FakeCache {
  readonly entries = new Map<string, FakeResponse>();
  readonly put = vi.fn((req: FakeRequest | string, res: FakeResponse) => {
    this.entries.set(keyOf(req), res);
    return Promise.resolve();
  });
  constructor(private readonly net: (r: FakeRequest | string) => Promise<FakeResponse>) {}
  match(req: FakeRequest | string): Promise<FakeResponse | undefined> {
    return Promise.resolve(this.entries.get(keyOf(req)));
  }
  async addAll(urls: readonly string[]): Promise<void> {
    for (const u of urls) this.entries.set(keyOf(u), await this.net(u));
  }
}

type Listener = (event: unknown) => void;

function worker(source: string, net: (r: FakeRequest | string) => Promise<FakeResponse> = (r) => Promise.resolve(response(`net:${keyOf(r)}`))) {
  const listeners = new Map<string, Listener>();
  const store = new Map<string, FakeCache>();
  const fetch = vi.fn(net);
  const caches = {
    open: (name: string) => {
      let c = store.get(name);
      if (c === undefined) {
        c = new FakeCache(fetch);
        store.set(name, c);
      }
      return Promise.resolve(c);
    },
    keys: () => Promise.resolve([...store.keys()]),
    delete: vi.fn((name: string) => Promise.resolve(store.delete(name))),
    match: (req: FakeRequest | string) => {
      for (const c of store.values()) {
        const hit = c.entries.get(keyOf(req));
        if (hit !== undefined) return Promise.resolve(hit);
      }
      return Promise.resolve(undefined);
    },
  };
  const self = {
    location: { origin: ORIGIN, href: `${ORIGIN}/sw.js` },
    addEventListener: (type: string, fn: Listener) => listeners.set(type, fn),
    skipWaiting: vi.fn(() => Promise.resolve()),
    clients: { claim: vi.fn(() => Promise.resolve()) },
  };
  runInNewContext(source, { self, caches, fetch, URL, Promise });

  function dispatch(type: string, extra: Record<string, unknown> = {}) {
    const fn = listeners.get(type);
    if (fn === undefined) throw new Error(`no ${type} listener`);
    const waits: Promise<unknown>[] = [];
    let responded: Promise<FakeResponse> | undefined;
    const event = {
      ...extra,
      waitUntil: (p: Promise<unknown>) => waits.push(p),
      respondWith: vi.fn((p: Promise<FakeResponse> | FakeResponse) => {
        responded = Promise.resolve(p);
      }),
    };
    fn(event);
    return {
      event,
      done: () => Promise.all(waits),
      response: () => responded,
    };
  }

  const allPuts = () => [...store.values()].flatMap((c) => c.put.mock.calls.map(([req]) => keyOf(req)));
  return { self, caches, store, fetch, dispatch, allPuts };
}

function constant(source: string, name: string): unknown {
  const m = new RegExp(`const ${name} = (.+);`).exec(source);
  if (m?.[1] === undefined) throw new Error(`${name} not found`);
  return JSON.parse(m[1]);
}

async function installed(opts?: OfflineShellOptions) {
  const sw = build(opts);
  const w = worker(sw.source);
  await w.dispatch("install").done();
  w.fetch.mockClear();
  return { sw, w, cacheName: constant(sw.source, "CACHE") as string };
}

// ---------------------------------------------------------------------------------------------

describe("offlineShell plugin", () => {
  it("is inert in serve (build only)", () => {
    const plugin = offlineShell();
    expect(plugin.name).toBe("mbround18:offline-shell");
    expect(plugin.apply).toBe("build");
  });

  it("emits sw.js by default, or the given fileName", () => {
    expect(build().fileName).toBe("sw.js");
    expect(build({ fileName: "shell-worker.js" }).fileName).toBe("shell-worker.js");
  });

  it("names the cache mbr-shell-<12 hex> and changes it when emitted file names change", () => {
    const a = constant(build().source, "CACHE");
    expect(a).toMatch(/^mbr-shell-[0-9a-f]{12}$/);
    expect(constant(build().source, "CACHE")).toBe(a); // deterministic
    const reordered = bundleOf(...Object.values(DEFAULT_BUNDLE()).reverse() as unknown as FakeAsset[]);
    expect(constant(build(undefined, reordered).source, "CACHE")).toBe(a); // sorted
    const changed = bundleOf(asset("index.html"), chunk("assets/index-ZZZZ.js", true), asset("assets/index-DDDD.css"));
    expect(constant(build(undefined, changed).source, "CACHE")).not.toBe(a);
  });

  it("precaches /, the entry chunk with its static imports, CSS and extra URLs", () => {
    const precache = constant(build({ precache: ["/favicon.svg"] }).source, "PRECACHE") as string[];
    expect(precache[0]).toBe("/");
    expect(precache).toEqual(
      expect.arrayContaining(["/assets/index-AAAA.js", "/assets/vendor-react-BBBB.js", "/assets/index-DDDD.css", "/favicon.svg"]),
    );
    expect(precache).not.toContain("/assets/Offline-CCCC.js"); // lazy chunks are cached on use
    expect(precache).not.toContain("/sw.js");
  });

  it("excludes the defaults plus options.exclude", () => {
    expect(constant(build({ exclude: ["/uploads/"] }).source, "EXCLUDE")).toEqual(["/api/", "/auth/", "/graphql", "/mcp", "/otel/", "/uploads/"]);
  });
});

describe("emitted sw.js", () => {
  it("1. install: opens CACHE, adds PRECACHE, then skipWaiting", async () => {
    const sw = build();
    const w = worker(sw.source);
    const cacheName = constant(sw.source, "CACHE") as string;
    await w.dispatch("install").done();
    const cache = w.store.get(cacheName);
    expect(cache).toBeDefined();
    for (const url of constant(sw.source, "PRECACHE") as string[]) expect(cache?.entries.has(keyOf(url))).toBe(true);
    expect(w.self.skipWaiting).toHaveBeenCalledTimes(1);
  });

  it("2. activate: deletes other mbr-shell-* caches only, then claims", async () => {
    const { w, cacheName } = await installed();
    await w.caches.open("mbr-shell-000000000000");
    await w.caches.open("someone-elses-cache");
    await w.dispatch("activate").done();
    expect([...w.store.keys()].sort()).toEqual([cacheName, "someone-elses-cache"].sort());
    expect(w.caches.delete).toHaveBeenCalledWith("mbr-shell-000000000000");
    expect(w.caches.delete).toHaveBeenCalledTimes(1);
    expect(w.self.clients.claim).toHaveBeenCalledTimes(1);
  });

  describe("3. never intercepted, never cached (FR-071)", () => {
    const cases: [string, FakeRequest][] = [
      ["POST", request("/assets/index-AAAA.js", { method: "POST" })],
      ["PUT navigation", request("/", { method: "PUT", mode: "navigate" })],
      ["cross-origin", request("https://cdn.example/assets/x.js")],
      ["cross-origin navigation", request("https://other.example/", { mode: "navigate" })],
      ["/api/", request("/api/notes")],
      ["/api/ navigation", request("/api/notes", { mode: "navigate" })],
      ["/auth/", request("/auth/session")],
      ["/auth/ navigation", request("/auth/login?return_to=%2F", { mode: "navigate" })],
      ["/graphql", request("/graphql")],
      ["/graphql?query", request("/graphql?query=%7Bme%7D")],
      ["/mcp", request("/mcp")],
      ["/otel/", request("/otel/v1/traces")],
      ["option exclude", request("/uploads/abc")],
      ["Authorization on an asset", request("/assets/index-AAAA.js", { headers: { Authorization: "Bearer t" } })],
      ["Authorization on a navigation", request("/offline", { mode: "navigate", headers: { authorization: "Bearer t" } })],
    ];
    it.each(cases)("%s", async (_name, req) => {
      const { w } = await installed({ exclude: ["/uploads/"] });
      const putsBefore = w.allPuts().length;
      const { event } = w.dispatch("fetch", { request: req });
      expect(event.respondWith).not.toHaveBeenCalled();
      await Promise.resolve();
      expect(w.allPuts().length).toBe(putsBefore);
      expect(w.allPuts()).not.toContain(req.url);
    });
  });

  it("4. navigations are network-first and stored under /", async () => {
    const { w, cacheName } = await installed();
    w.fetch.mockImplementation(() => Promise.resolve(response("fresh shell")));
    const { event, response: res } = w.dispatch("fetch", { request: request("/offline", { mode: "navigate" }) });
    expect(event.respondWith).toHaveBeenCalledTimes(1);
    expect((await res())?.body).toBe("fresh shell");
    const cache = w.store.get(cacheName);
    expect(cache?.put).toHaveBeenCalledTimes(1);
    expect(keyOf(cache?.put.mock.calls[0]?.[0] ?? "")).toBe(`${ORIGIN}/`);
    expect(cache?.entries.get(`${ORIGIN}/`)?.body).toBe("fresh shell");
    expect(cache?.entries.has(`${ORIGIN}/offline`)).toBe(false);
  });

  it("4. a failed navigation serves the cached /", async () => {
    const { w } = await installed();
    w.fetch.mockImplementation(() => Promise.reject(new TypeError("offline")));
    const { response: res } = w.dispatch("fetch", { request: request("/offline", { mode: "navigate" }) });
    expect((await res())?.body).toBe(`net:${ORIGIN}/`);
  });

  it("4. a non-ok navigation is returned but not stored", async () => {
    const { w, cacheName } = await installed();
    w.fetch.mockImplementation(() => Promise.resolve(response("oops", { status: 503 })));
    const { response: res } = w.dispatch("fetch", { request: request("/", { mode: "navigate" }) });
    expect((await res())?.status).toBe(503);
    expect(w.store.get(cacheName)?.put).not.toHaveBeenCalled();
  });

  it("5. /assets/ is cache-first", async () => {
    const { w } = await installed();
    const { response: res } = w.dispatch("fetch", { request: request("/assets/index-AAAA.js") });
    expect((await res())?.body).toBe(`net:${ORIGIN}/assets/index-AAAA.js`);
    expect(w.fetch).not.toHaveBeenCalled();
  });

  it("5. /assets/ misses are fetched and stored when ok and not opaque", async () => {
    const { w, cacheName } = await installed();
    const { response: res } = w.dispatch("fetch", { request: request("/assets/Offline-CCCC.js") });
    expect((await res())?.body).toBe(`net:${ORIGIN}/assets/Offline-CCCC.js`);
    expect(w.store.get(cacheName)?.entries.has(`${ORIGIN}/assets/Offline-CCCC.js`)).toBe(true);
  });

  it.each([
    ["404", response("missing", { status: 404 })],
    ["opaque", response("", { ok: false, status: 0, type: "opaque" })],
  ])("5. a %s /assets/ response is returned but not stored", async (_name, res) => {
    const { w, cacheName } = await installed();
    w.fetch.mockImplementation(() => Promise.resolve(res));
    const out = w.dispatch("fetch", { request: request("/assets/missing-0000.js") });
    expect(await out.response()).toBe(res);
    expect(w.store.get(cacheName)?.put).not.toHaveBeenCalled();
  });

  it.each(["/favicon.svg", "/robots.txt", "/healthz"])("6. %s is network only", async (path) => {
    const { w } = await installed();
    const { event } = w.dispatch("fetch", { request: request(path) });
    expect(event.respondWith).not.toHaveBeenCalled();
    expect(w.allPuts()).not.toContain(`${ORIGIN}${path}`);
  });
});
