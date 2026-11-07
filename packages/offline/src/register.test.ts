// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";

import { registerOfflineShell } from "./register";

const registration = { scope: "/" } as ServiceWorkerRegistration;

type Register = (url: string) => Promise<ServiceWorkerRegistration>;

function stubServiceWorker() {
  const register = vi.fn<Register>(() => Promise.resolve(registration));
  Object.defineProperty(navigator, "serviceWorker", { value: { register }, configurable: true });
  return register;
}

function viteClient(): void {
  const s = document.createElement("script");
  s.type = "module";
  s.src = "/@vite/client";
  document.head.append(s);
}

afterEach(() => {
  Reflect.deleteProperty(navigator, "serviceWorker");
  document.head.replaceChildren();
});

describe("registerOfflineShell", () => {
  it("registers /sw.js by default and returns the registration", async () => {
    const register = stubServiceWorker();
    await expect(registerOfflineShell()).resolves.toBe(registration);
    expect(register).toHaveBeenCalledWith("/sw.js");
  });

  it("registers the given URL", async () => {
    const register = stubServiceWorker();
    await registerOfflineShell("/app/sw.js");
    expect(register).toHaveBeenCalledWith("/app/sw.js");
  });

  it("returns undefined without service worker support", async () => {
    expect("serviceWorker" in navigator).toBe(false);
    await expect(registerOfflineShell()).resolves.toBeUndefined();
  });

  it("does nothing on a Vite dev server unless dev is set", async () => {
    const register = stubServiceWorker();
    viteClient();
    await expect(registerOfflineShell()).resolves.toBeUndefined();
    expect(register).not.toHaveBeenCalled();
    await expect(registerOfflineShell("/sw.js", { dev: true })).resolves.toBe(registration);
    expect(register).toHaveBeenCalledTimes(1);
  });

  it("passes a registration failure to the caller", async () => {
    const register = stubServiceWorker();
    register.mockImplementation(() => Promise.reject(new Error("insecure")));
    await expect(registerOfflineShell()).rejects.toThrow("insecure");
  });
});
