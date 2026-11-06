import { describe, expect, it } from "vitest";
import { defineProjects, GPU_ANGLE_ARGS } from "./index.ts";

describe("defineProjects", () => {
  it("creates one project per feature area plus serial", () => {
    const projects = defineProjects(["auth", "dashboard"]);
    expect(projects.map((p) => p.name)).toEqual(["auth", "dashboard", "serial"]);
    const [auth, dashboard, serial] = projects;
    expect(auth).toMatchObject({ name: "auth", testDir: "tests/e2e/auth", grepInvert: /@serial/ });
    expect(dashboard).toMatchObject({ testDir: "tests/e2e/dashboard", grepInvert: /@serial/ });
    expect(auth?.grep).toBeUndefined();
    expect(serial).toMatchObject({ testDir: "tests/e2e", grep: /@serial/, workers: 1, dependencies: ["auth", "dashboard"] });
    expect(serial?.grepInvert).toBeUndefined();
    expect(auth?.use?.defaultBrowserType).toBe("chromium");
    expect(auth?.use?.viewport).toEqual({ width: 1280, height: 720 });
  });

  it("honours testRoot", () => {
    const [smoke, serial] = defineProjects(["smoke"], { testRoot: "e2e" });
    expect(smoke?.testDir).toBe("e2e/smoke");
    expect(serial?.testDir).toBe("e2e");
  });

  it("returns only serial for no feature areas", () => {
    const projects = defineProjects([]);
    expect(projects).toHaveLength(1);
    expect(projects[0]).toMatchObject({ name: "serial", dependencies: [] });
  });

  it("adds swiftshader args only for gpu angle", () => {
    expect(GPU_ANGLE_ARGS).toEqual(["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]);
    for (const p of defineProjects(["a"], { gpu: "angle" })) {
      expect(p.use?.launchOptions?.args).toEqual(GPU_ANGLE_ARGS);
    }
    for (const p of [...defineProjects(["a"]), ...defineProjects(["a"], { gpu: "none" })]) {
      expect(p.use?.launchOptions?.args).toEqual([]);
    }
  });

  it("names projects <area>-<browser> with several browsers; serial runs on the first", () => {
    const projects = defineProjects(["auth", "api"], { browsers: ["firefox", "chromium"], gpu: "angle" });
    expect(projects.map((p) => p.name)).toEqual(["auth-firefox", "auth-chromium", "api-firefox", "api-chromium", "serial"]);
    const serial = projects.at(-1);
    expect(serial?.dependencies).toEqual(["auth-firefox", "auth-chromium", "api-firefox", "api-chromium"]);
    expect(serial?.use?.defaultBrowserType).toBe("firefox");
    const firefox = projects.find((p) => p.name === "auth-firefox");
    const chromium = projects.find((p) => p.name === "auth-chromium");
    expect(firefox?.use?.launchOptions?.args).toEqual([]);
    expect(chromium?.use?.launchOptions?.args).toEqual(GPU_ANGLE_ARGS);
    expect(firefox?.testDir).toBe("tests/e2e/auth");
  });
});
