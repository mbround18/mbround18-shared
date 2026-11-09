// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { autoFlush, beaconTransport, observeSections, optedOut, referrerAttrs, visitId } from "./browser";

afterEach(() => {
  vi.useRealTimers();
  Reflect.deleteProperty(navigator, "sendBeacon");
  Reflect.deleteProperty(navigator, "globalPrivacyControl");
  Reflect.deleteProperty(navigator, "doNotTrack");
  sessionStorage.clear();
  document.body.replaceChildren();
});

/** `xs[i]`, failing the test when it is missing. */
function nth<T>(xs: readonly T[], i = 0): T {
  const x = xs[i];
  if (x === undefined) throw new Error(`no element ${String(i)}`);
  return x;
}

function define(target: object, key: string, value: unknown): void {
  Object.defineProperty(target, key, { value, configurable: true, writable: true });
}

describe("beaconTransport", () => {
  it("sends a JSON blob with sendBeacon", () => {
    const beacon = vi.fn(() => true);
    define(navigator, "sendBeacon", beacon);
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    beaconTransport("/otel/v1/logs").send("{}");
    expect(beacon).toHaveBeenCalledOnce();
    const [url, blob] = beacon.mock.calls[0] as unknown as [string, Blob];
    expect(url).toBe("/otel/v1/logs");
    expect(blob.type).toBe("application/json");
    expect(fetch).not.toHaveBeenCalled();
  });

  it("falls back to a keepalive fetch when the beacon is refused or missing", () => {
    const fetch = vi.fn(() => Promise.resolve(new Response(null, { status: 204 })));
    vi.stubGlobal("fetch", fetch);
    define(navigator, "sendBeacon", vi.fn(() => false));
    beaconTransport("/a").send("{}");
    Reflect.deleteProperty(navigator, "sendBeacon");
    beaconTransport("/b").send("{}");
    expect(fetch.mock.calls.map((c) => (c as unknown as [string, RequestInit])[0])).toEqual(["/a", "/b"]);
    const init = (fetch.mock.calls[0] as unknown as [string, RequestInit])[1];
    expect(init).toMatchObject({ method: "POST", keepalive: true });
  });

  it("swallows a failed fetch", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new Error("offline"))));
    expect(() => {
      beaconTransport("/a").send("{}");
    }).not.toThrow();
    await Promise.resolve();
  });
});

describe("optedOut", () => {
  it("is false with no signal", () => {
    expect(optedOut()).toBe(false);
  });
  it("honours Global Privacy Control", () => {
    define(navigator, "globalPrivacyControl", true);
    expect(optedOut()).toBe(true);
  });
  it("honours Do Not Track", () => {
    define(navigator, "doNotTrack", "1");
    expect(optedOut()).toBe(true);
  });
  it("is true in development when told so", () => {
    expect(optedOut({ dev: true })).toBe(true);
  });
});

describe("visitId", () => {
  it("is stable within the tab and kept in sessionStorage", () => {
    const a = visitId("site.visit");
    expect(a).not.toBe("");
    expect(visitId("site.visit")).toBe(a);
    expect(sessionStorage.getItem("site.visit")).toBe(a);
    expect(document.cookie).toBe("");
  });

  it("still returns an id when storage is blocked", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("blocked", "SecurityError");
    });
    expect(visitId("site.visit")).not.toBe("");
  });
});

describe("autoFlush", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  it("flushes on an interval, on hidden and on pagehide, until stopped", () => {
    const tracker = { flush: vi.fn() };
    const stop = autoFlush(tracker, 1000);
    vi.advanceTimersByTime(2500);
    expect(tracker.flush).toHaveBeenCalledTimes(2);

    define(document, "visibilityState", "hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(tracker.flush).toHaveBeenCalledTimes(3);
    define(document, "visibilityState", "visible");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(tracker.flush).toHaveBeenCalledTimes(3);

    window.dispatchEvent(new Event("pagehide"));
    expect(tracker.flush).toHaveBeenCalledTimes(4);

    stop();
    vi.advanceTimersByTime(5000);
    window.dispatchEvent(new Event("pagehide"));
    expect(tracker.flush).toHaveBeenCalledTimes(4);
    Reflect.deleteProperty(document, "visibilityState");
  });
});

describe("observeSections", () => {
  type Callback = (entries: { isIntersecting: boolean; target: Element }[]) => void;
  let observers: { callback: Callback; options: IntersectionObserverInit | undefined; observed: Element[]; unobserved: Element[] }[] = [];

  beforeEach(() => {
    observers = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        readonly state: (typeof observers)[number];
        constructor(callback: Callback, options?: IntersectionObserverInit) {
          this.state = { callback, options, observed: [], unobserved: [] };
          observers.push(this.state);
        }
        observe(el: Element): void {
          this.state.observed.push(el);
        }
        unobserve(el: Element): void {
          this.state.unobserved.push(el);
        }
        disconnect(): void {
          this.state.observed = [];
        }
      },
    );
  });

  it("tracks each section once, at half visibility, and picks up late sections on rescan", () => {
    document.body.innerHTML = '<main><section id="rig"></section><section></section></main>';
    const track = vi.fn();
    const sections = observeSections(track, "main section[id]");
    const io = nth(observers);
    expect(io.options?.threshold).toBe(0.5);
    expect(io.observed.map((e) => e.id)).toEqual(["rig"]);

    const rig = nth(io.observed);
    io.callback([{ isIntersecting: false, target: rig }]);
    io.callback([{ isIntersecting: true, target: rig }]);
    io.callback([{ isIntersecting: true, target: rig }]);
    expect(track).toHaveBeenCalledOnce();
    expect(track).toHaveBeenCalledWith("section_view", { section: "rig" });
    expect(io.unobserved).toEqual([rig]);

    document.querySelector("main")?.insertAdjacentHTML("beforeend", '<section id="gallery"></section>');
    sections.rescan();
    expect(io.observed.map((e) => e.id)).toEqual(["rig", "gallery"]);
    sections.disconnect();
  });
});

describe("referrerAttrs", () => {
  it("reports the referrer host and utm_source", () => {
    expect(referrerAttrs({ referrer: "https://news.example.org/a?b=c", search: "?utm_source=mail&x=1" })).toEqual({
      "referrer.host": "news.example.org",
      "utm.source": "mail",
    });
  });
  it("defaults to direct and none, and survives a bad referrer", () => {
    expect(referrerAttrs({ referrer: "", search: "" })).toEqual({ "referrer.host": "direct", "utm.source": "none" });
    expect(referrerAttrs({ referrer: "not a url", search: "" })["referrer.host"]).toBe("direct");
  });
  it("reads the live document and location by default", () => {
    expect(referrerAttrs()).toEqual({ "referrer.host": "direct", "utm.source": "none" });
  });
});
