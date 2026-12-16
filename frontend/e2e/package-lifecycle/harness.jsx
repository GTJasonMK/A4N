import React from "react";
import { createRoot } from "react-dom/client";
import { PackageSection } from "../../src/pages/settings/admin/PackageSection";
import { I18nProvider } from "../../src/i18n";
import { useAuthStore } from "../../src/store/auth";
import { initializePortableStorage } from "../../src/utils/portableStorage";
import { ConfirmDialogHost } from "../../src/components/feedback/ConfirmDialog";
import { CAPABILITY_MODULES_CHANGED_EVENT } from "../../src/api/package";
import { installTauriEventMock } from "../tauriEventMock.js";
import "../../src/index.css";

const packageState = (package_id, installation, installed_version) => ({
  package_id, installation, installed_version, required: false, host_state: "disabled",
  health: "unknown", status_version: 1, lifecycle: null,
});
const state = {
  overview: [packageState("video", "missing", null), packageState("manga", "installed", "1.0.0"),
    packageState("image-generation", "missing", null),
    packageState("embedding-api", "missing", null), packageState("embedding-local", "missing", null),
    { ...packageState("ai-workflow", "installed", "1.0.0"), host_state: "enabled" }],
  calls: [], pending: null, progress: null, preferences: { hidden_package_ids: [] }, failRegistry: false,
  moduleRefreshes: 0,
};
window.addEventListener(CAPABILITY_MODULES_CHANGED_EVENT, () => { state.moduleRefreshes += 1; });
const finish = () => {
  const pending = state.pending;
  if (!pending) throw new Error("No pending installation");
  const item = state.overview.find((item) => item.package_id === pending.input.package_id);
  item.installation = "installed";
  item.installed_version = pending.input.version;
  item.status_version += 1;
  state.progress.state = "ready";
  pending.resolve({ operation_id: pending.input.operation_id, packages: [item.package_id], version: item.installed_version });
  state.pending = null;
};
window.packageFixture = { state, finish };
window.__TAURI_INTERNALS__ = { invoke: async (command, args = {}) => {
  if (command === "invoke_host_command") { command = args.command; args = args.args; }
  state.calls.push({ command, args: structuredClone(args) });
  if (command === "get_all_frontend_state") return { "a4n:current_user_id": "1" };
  if (["log_from_frontend", "set_frontend_state", "delete_frontend_state"].includes(command)) return;
  if (command === "save_frontend_state") return;
  if (command === "get_package_overview") return structuredClone(state.overview);
  if (command === "start_package_lifecycle") {
    const { action, operation_id, package_id } = args.input;
    const item = state.overview.find((entry) => entry.package_id === package_id);
    item.host_state = action === "enable" ? "enabled" : "disabled";
    item.status_version += 1;
    item.lifecycle = { operation_id, action, state: "completed", requested_version: item.installed_version,
      status_version: item.status_version, reason_code: null, error: null };
    return structuredClone(item.lifecycle);
  }
  if (command === "get_package_preferences") return structuredClone(state.preferences);
  if (command === "update_package_preferences") {
    state.preferences = structuredClone(args.input); return state.preferences;
  }
  if (command === "list_available_packages") {
    if (state.failRegistry) throw new Error("签名索引已过期");
    return { core_version: "0.1.0", target: "x86_64-unknown-linux-gnu", expires_at: 2000000000,
      packages: state.overview.map((item) => ({ package_id: item.package_id, version: "2.0.0", dependencies: [] })) };
  }
  if (command === "install_registry_package") {
    if (state.pending) throw new Error("Duplicate installation");
    state.progress = { operation_id: args.input.operation_id, state: "downloading", downloaded_bytes: 25, total_bytes: 100, error: null };
    return new Promise((resolve, reject) => { state.pending = { input: args.input, resolve, reject }; });
  }
  if (command === "get_package_download_progress") return structuredClone(state.progress ?? {
    operation_id: args.input.operation_id, state: "pending", downloaded_bytes: 0, total_bytes: null, error: null,
  });
  if (command === "cancel_package_download") {
    state.progress.state = "cancelled";
    state.pending.reject(new Error("下载已取消"));
    state.pending = null;
    return structuredClone(state.progress);
  }
  if (command === "remove_package_bundle") {
    const item = state.overview.find((item) => item.package_id === args.input.package_id);
    item.installation = "missing"; item.installed_version = null; item.status_version += 1;
    return { operation_id: args.input.operation_id, package_id: item.package_id, remaining_packages: ["manga"] };
  }
  if (command === "rollback_package_bundle") {
    const item = state.overview.find((item) => item.package_id === args.input.package_id);
    item.installed_version = "1.0.0"; item.status_version += 1;
    return { operation_id: args.input.operation_id, package_id: item.package_id, restored_version: "1.0.0" };
  }
  throw new Error(`Unexpected package fixture command: ${command}`);
} };
installTauriEventMock(window.__TAURI_INTERNALS__);
await initializePortableStorage();
useAuthStore.setState({ initialized: true, user: { id: 1, role: "admin" }, modelMigrationError: null });
createRoot(document.getElementById("root")).render(
  <I18nProvider initialLocale="zh-CN">
    <main className="mx-auto max-w-5xl p-4"><PackageSection /></main>
    <ConfirmDialogHost />
  </I18nProvider>,
);
