import { afterEach, expect, it, vi } from "vitest";

afterEach(() => {
  vi.resetModules();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

it("keeps local runtime settings in Tauri local-server mode", async () => {
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "web");
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });

  const { usesLocalRuntimeSettings } = await import("./runtimeMode");

  expect(usesLocalRuntimeSettings()).toBe(true);
});

it("does not use local runtime settings in native Tauri mode", async () => {
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "tauri");
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });

  const { usesLocalRuntimeSettings } = await import("./runtimeMode");

  expect(usesLocalRuntimeSettings()).toBe(false);
});

it("defaults to native APIs without transport or a bound HTTP endpoint", async () => {
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "");
  vi.stubEnv("VITE_A4N_FORCE_WEB_API", "0");
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });

  const { canUseLocalDesktopEmbedding, shouldUseHttpBackend, usesLocalRuntimeSettings } =
    await import("./runtimeMode");

  expect(shouldUseHttpBackend()).toBe(false);
  expect(usesLocalRuntimeSettings()).toBe(false);
  expect(canUseLocalDesktopEmbedding()).toBe(false);
});

it("uses local runtime settings in browser HTTP mode", async () => {
  vi.stubGlobal("window", {});

  const { usesLocalRuntimeSettings } = await import("./runtimeMode");

  expect(usesLocalRuntimeSettings()).toBe(true);
});

it("uses server Embedding until the desktop advertises an available device runtime", async () => {
  const { canUseLocalDesktopEmbedding } = await import("./runtimeMode");
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "web");
  expect(canUseLocalDesktopEmbedding()).toBe(false);
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {}, __A4N_DEVICE_EMBEDDING__: true });
  expect(canUseLocalDesktopEmbedding()).toBe(true);
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "tauri");
  expect(canUseLocalDesktopEmbedding()).toBe(false);
  vi.stubGlobal("window", {});
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "web");
  expect(canUseLocalDesktopEmbedding()).toBe(false);
});

it.each(["Android", "iPhone", "iPad"])(
  "uses server embedding from a mobile Tauri shell on %s",
  async (userAgent) => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {}, __A4N_DEVICE_EMBEDDING__: true });
    vi.stubGlobal("navigator", { userAgent });
    vi.stubEnv("VITE_A4N_API_TRANSPORT", "web");
    const { canUseLocalDesktopEmbedding, usesLocalRuntimeSettings } =
      await import("./runtimeMode");

    expect(usesLocalRuntimeSettings()).toBe(true);
    expect(canUseLocalDesktopEmbedding()).toBe(false);
  },
);

it("uses the bound desktop endpoint before a build-time API address", async () => {
  vi.stubEnv("VITE_A4N_API_TRANSPORT", "");
  vi.stubEnv("VITE_A4N_API_BASE_URL", "http://127.0.0.1:8080/api");
  vi.stubGlobal("window", {
    __TAURI_INTERNALS__: {},
    __A4N_API_BASE_URL__: "http://127.0.0.1:38191/api",
  });

  const { apiBaseUrl, workspaceContext } = await import("./runtimeMode");

  expect(apiBaseUrl()).toBe("http://127.0.0.1:38191/api");
  expect(workspaceContext().apiBaseUrl).toBe("http://127.0.0.1:38191/api");
});

it("requires a configured remote address when the desktop does not manage a server", async () => {
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  vi.stubEnv("VITE_A4N_API_BASE_URL", "https://example.com/a4n/api/");
  const { apiBaseUrl } = await import("./runtimeMode");
  expect(apiBaseUrl()).toBe("https://example.com/a4n/api");

  vi.stubEnv("VITE_A4N_API_BASE_URL", "/api");
  expect(() => apiBaseUrl()).toThrow("Desktop HTTP API address is not configured");
});

it("rejects non-absolute or non-http desktop API addresses", async () => {
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  const { apiBaseUrl } = await import("./runtimeMode");

  for (const value of ["/remote-api", "ftp://example.com/api", ""]) {
    vi.stubEnv("VITE_A4N_API_BASE_URL", value);
    expect(() => apiBaseUrl()).toThrow();
  }
});

it("keeps browser requests on their own origin", async () => {
  vi.stubEnv("VITE_A4N_API_BASE_URL", "/api");
  vi.stubGlobal("window", { __A4N_API_BASE_URL__: "http://127.0.0.1:38191/api" });
  const { apiBaseUrl } = await import("./runtimeMode");
  expect(apiBaseUrl()).toBe("/api");
});

it("preserves the cloud deployment's same-origin API subpath", async () => {
  vi.stubGlobal("window", {});
  vi.stubEnv("VITE_A4N_API_BASE_URL", "/a4n/api/");
  const { apiBaseUrl, workspaceContext } = await import("./runtimeMode");
  expect(apiBaseUrl()).toBe("/a4n/api");
  expect(workspaceContext().apiBaseUrl).toBe("/a4n/api");
  for (const value of ["//other.example/api", "/\\other.example/api"]) {
    vi.stubEnv("VITE_A4N_API_BASE_URL", value);
    expect(() => apiBaseUrl()).toThrow();
  }
});
