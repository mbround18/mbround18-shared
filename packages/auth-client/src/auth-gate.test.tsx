// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AuthGate, resetAuthGateForTests } from "./auth-gate";
import { createUnauthenticatedStore } from "./store";

beforeEach(() => {
  resetAuthGateForTests();
  window.history.replaceState(null, "", "/a?b=1#c");
});

afterEach(() => {
  cleanup();
});

describe("<AuthGate>", () => {
  it("renders children while no signal has arrived", () => {
    const store = createUnauthenticatedStore();
    render(
      <AuthGate store={store} fallback={<p>redirecting</p>} assign={vi.fn()}>
        <p>app</p>
      </AuthGate>,
    );
    expect(screen.getByText("app")).toBeTruthy();
  });

  it("two signals cause exactly one assign with the signInHref and render the fallback", () => {
    const store = createUnauthenticatedStore();
    const assign = vi.fn<(href: string) => void>();
    render(
      <AuthGate store={store} fallback={<p>redirecting</p>} assign={assign}>
        <p>app</p>
      </AuthGate>,
    );
    act(() => {
      store.signal("/auth/login");
      store.signal("/auth/login");
    });
    expect(assign).toHaveBeenCalledTimes(1);
    expect(assign).toHaveBeenCalledWith("/auth/login?return_to=%2Fa%3Fb%3D1%23c");
    expect(screen.getByText("redirecting")).toBeTruthy();
    expect(screen.queryByText("app")).toBeNull();
  });

  it("ignores later signals from a second gate until resetAuthGateForTests()", () => {
    const assign = vi.fn<(href: string) => void>();
    const first = createUnauthenticatedStore();
    const { unmount } = render(<AuthGate store={first} assign={assign}>x</AuthGate>);
    act(() => {
      first.signal("/auth/login");
    });
    unmount();
    const second = createUnauthenticatedStore();
    const again = render(<AuthGate store={second} assign={assign}>x</AuthGate>);
    act(() => {
      second.signal("/auth/login");
    });
    expect(assign).toHaveBeenCalledTimes(1);
    again.unmount();

    resetAuthGateForTests();
    const third = createUnauthenticatedStore();
    render(<AuthGate store={third} assign={assign}>x</AuthGate>);
    act(() => {
      third.signal("/auth/login");
    });
    expect(assign).toHaveBeenCalledTimes(2);
  });

  it("redirects for a signal that happened before mount", () => {
    const store = createUnauthenticatedStore();
    store.signal("/auth/login");
    const assign = vi.fn<(href: string) => void>();
    render(<AuthGate store={store} assign={assign}>x</AuthGate>);
    expect(assign).toHaveBeenCalledTimes(1);
  });

  it("does not redirect when already on the login path", () => {
    window.history.replaceState(null, "", "/auth/login");
    const store = createUnauthenticatedStore();
    const assign = vi.fn<(href: string) => void>();
    render(<AuthGate store={store} assign={assign}>x</AuthGate>);
    act(() => {
      store.signal("/auth/login?silent=1");
    });
    expect(assign).not.toHaveBeenCalled();
  });
});
