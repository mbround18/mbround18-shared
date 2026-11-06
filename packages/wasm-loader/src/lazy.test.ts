import { describe, expect, it, vi } from "vitest";
import { createLazyWasm } from "./index.ts";
import type { InitFn, WasmModule } from "./index.ts";

interface Validator {
  validate(input: string): boolean;
}

function fakeModule(init?: InitFn): WasmModule<Validator> {
  const mod: Validator = { validate: (input) => input.length > 0 };
  return init === undefined ? mod : Object.assign(mod, { default: init });
}

describe("createLazyWasm", () => {
  it("shares one load and one init across concurrent callers", async () => {
    const init = vi.fn<InitFn>(() => Promise.resolve(undefined));
    const mod = fakeModule(init);
    const load = vi.fn(() => Promise.resolve(mod));
    const get = createLazyWasm(load);

    const [a, b, c] = await Promise.all([get(), get(), get()]);

    expect(load).toHaveBeenCalledTimes(1);
    expect(init).toHaveBeenCalledTimes(1);
    expect(a).toBe(mod);
    expect(b).toBe(mod);
    expect(c).toBe(mod);
    expect(a.validate("x")).toBe(true);
    await get();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("retries after a failed load", async () => {
    const mod = fakeModule();
    const load = vi.fn<() => Promise<WasmModule<Validator>>>()
      .mockRejectedValueOnce(new Error("chunk load failed"))
      .mockResolvedValue(mod);
    const get = createLazyWasm(load);

    await expect(get()).rejects.toThrow("chunk load failed");
    await expect(get()).resolves.toBe(mod);
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("retries after a failed init", async () => {
    const init = vi.fn<InitFn>().mockRejectedValueOnce(new Error("bad wasm")).mockResolvedValue(undefined);
    const load = vi.fn(() => Promise.resolve(fakeModule(init)));
    const get = createLazyWasm(load);

    await expect(get()).rejects.toThrow("bad wasm");
    await expect(get()).resolves.toBeDefined();
    expect(load).toHaveBeenCalledTimes(2);
    expect(init).toHaveBeenCalledTimes(2);
  });

  it("concurrent callers of a failing load all see the same rejection", async () => {
    const load = vi.fn(() => Promise.reject(new Error("offline")));
    const get = createLazyWasm<Validator>(load);
    const results = await Promise.allSettled([get(), get()]);
    expect(results.map((r) => r.status)).toEqual(["rejected", "rejected"]);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("skips init for modules without a default export", async () => {
    const mod = fakeModule();
    const get = createLazyWasm(() => Promise.resolve(mod));
    await expect(get()).resolves.toBe(mod);
  });

  it("calls init with no argument when no wasmUrl is given", async () => {
    const init = vi.fn<InitFn>(() => Promise.resolve(undefined));
    await createLazyWasm(() => Promise.resolve(fakeModule(init)))();
    expect(init).toHaveBeenCalledWith();
  });

  it("forwards wasmUrl in wasm-bindgen's object form", async () => {
    const init = vi.fn<InitFn>(() => Promise.resolve(undefined));
    const url = new URL("https://app.example/assets/x_bg.wasm");
    await createLazyWasm(() => Promise.resolve(fakeModule(init)), url)();
    expect(init).toHaveBeenCalledWith({ module_or_path: url });
    const init2 = vi.fn<InitFn>(() => Promise.resolve(undefined));
    await createLazyWasm(() => Promise.resolve(fakeModule(init2)), "/x.wasm")();
    expect(init2).toHaveBeenCalledWith({ module_or_path: "/x.wasm" });
  });
});
