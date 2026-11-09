import { describe, expect, it, vi } from "vitest";

const initializeFaro = vi.fn((config: unknown) => ({ config }));
const getWebInstrumentations = vi.fn((opts: unknown) => [{ opts }]);
vi.mock("@grafana/faro-web-sdk", () => ({ initializeFaro, getWebInstrumentations }));

const { startFaro } = await import("./faro");

interface Config {
  url: string;
  app: { name: string; environment: string };
  view: { name: string };
  trackResources: boolean;
  sessionTracking: { persistent: boolean };
  batching: { enabled: boolean; sendTimeout: number; itemLimit: number };
  ignoreErrors: RegExp[];
}

describe("startFaro", () => {
  it("starts Faro with the privacy-minded defaults", () => {
    startFaro({ app: "site", view: "home" });
    expect(getWebInstrumentations).toHaveBeenCalledWith({ captureConsole: false });
    const config = initializeFaro.mock.calls[0]?.[0] as Config;
    expect(config).toMatchObject({
      url: "/faro/collect",
      app: { name: "site", environment: "production" },
      view: { name: "home" },
      trackResources: false,
      sessionTracking: { persistent: false },
      batching: { enabled: true, sendTimeout: 5000, itemLimit: 50 },
    });
    const ignored = (m: string): boolean => config.ignoreErrors.some((r) => r.test(m));
    expect(ignored("Script error.")).toBe(true);
    expect(ignored("at chrome-extension://abc/x.js")).toBe(true);
    expect(ignored("TypeError: x is undefined")).toBe(false);
  });

  it("takes another intake URL and environment", () => {
    startFaro({ app: "site", view: "v", url: "/rum", environment: "staging" });
    expect(initializeFaro.mock.calls.at(-1)?.[0]).toMatchObject({ url: "/rum", app: { environment: "staging" } });
  });
});
