import { mkdir, rm, writeFile } from "node:fs/promises";
import { readFileSync } from "node:fs";
import { promptEntryFixture } from "../prompt-sections/fixtures.mjs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { providerModelFixtures } from "./provider-fixtures.mjs";
import { randomUUID } from "node:crypto";

// Shared, explicit API fixtures for the real application. Unknown requests fail with 501.
const project = {
  id: 1, title: "山海之间", description: "关于记忆与归途的故事", project_kind: "text",
  project_type: "novel_long", status: "writing", lifecycle_gate: "active", my_role: "owner",
  root_project_id: null, root_project_title: null, collaboration_root_project_id: 1,
  source_mode: "self", source_sync_status: "current", derived_chapter_scope: null,
  owner_username: "写作者", member_count: 1, pending_invite_count: 0, current_chapter: 2,
  updated_at: "2026-09-11T12:00:00Z", progress: { label: "写作中", detail: null },
};
const projects = [project, {
  ...project, id: 2, title: "山海之间 · 漫画", project_kind: "comic",
  root_project_id: 1, root_project_title: project.title, source_mode: "derived",
}, {
  ...project, id: 3, title: "山海之间 · 先导短片", project_kind: "video",
  root_project_id: 1, root_project_title: project.title, source_mode: "derived",
  lifecycle_gate: "resetting",
}, {
  ...project, id: 4, title: "只读协作项目", my_role: "viewer", owner_username: "另一位作者",
}];
const chapters = ["旧书店", "未寄出的信"].map((title, index) => ({
  id: index + 1, project_id: 1, chapter_number: index + 1, title,
  content: `第 ${index + 1} 章 ${title}\n\n雨从旧书店的屋檐落下。`, word_count: 28,
  status: "draft", outline_id: null, analysis_data: null, style_tags: null, summary: null,
  created_at: null, updated_at: null, analysis_sync_status: "not_analyzed",
  analysis_sync_error: null, analysis_sync_can_resume: false, analysis_sync_has_saved_analysis: false,
  analysis_sync_resume_block_reason: null, derived_sync_status: index === 0 ? "failed" : "completed", derived_sync_error: null,
  derived_sync_can_resume: false, derived_sync_workflow_run_id: null, material_updates: [],
  material_sync: Object.fromEntries(["characters", "objects", "scenes", "content_index", "outline_and_foreshadowing"].map((key) => [key, "completed"])),
}));
const agentSnapshots = ["主 Agent", "分镜 Agent"].map((title, index) => ({
  protocol_version: 1,
  thread: {
    id: `thread-${index}`, title, kind: index === 0 ? "main" : "subagent", status: "active",
    capability: index === 0 ? null : "storyboard", bound_resource: null, context_summary: null,
    default_model_config_id: null, created_at: "2026-09-11T12:00:00Z", updated_at: "2026-09-11T12:00:00Z",
    next_event_sequence: 1, next_turn_sequence: 1, owner_user_id: 1, protocol_version: 1, revision: 1,
    scope: { allowed_capabilities: [], allowed_tools: [], chapter_id: null, project_id: null, resource_id: null, resource_kind: null },
  },
  approvals: [], delegations: [], events: [], executions: [], inbox: [], memories: [], turns: [],
  runs: [{
    id: `run-${index}`, thread_id: `thread-${index}`, turn_id: `turn-${index}`, attempt: 1,
    status: "running", waiting_reason: null, lease_owner: null, lease_expires_at: null,
    budget: {
      max_children: null, max_cost_micros: null, max_delegation_depth: null,
      max_duration_seconds: null, max_model_calls: null, max_parallel_tools: null,
      max_steps: null, max_tokens: null, max_tool_calls: null,
    },
    steps_used: 1, model_calls_used: 1, tool_calls_used: 0, tokens_used: 500,
    context_input_tokens: 420, context_capacity_tokens: 1000,
    cost_micros: null, error: null, created_at: "2026-09-11T12:00:00Z", started_at: "2026-09-15T12:00:00Z", updated_at: "2026-09-15T12:00:00Z",
  }],
  messages: [{
    id: `reply-${index}`, thread_id: `thread-${index}`, role: "assistant", status: "complete",
    content: index === 0 ? Array.from({ length: 18 }, (_, paragraph) => `第 ${paragraph + 1} 段审阅：人物的行动应与前文保持一致。保留旧书店和信件的线索，让转场来自角色的选择。`).join("\n\n") : "分镜方案已准备好，可以继续讨论角色的行动。",
    created_at: "2026-09-11T12:00:00Z", updated_at: null, metadata: null, run_id: null,
    source_id: null, source_kind: null, turn_id: null,
  }],
}));
export const uiFixtures = {
  projectLoadError: "项目暂时无法加载，请稍后重试",
  agentSnapshots,
  projectRecords: projects,
  get_current_user: {
    id: 1, username: "写作者", email: "writer@example.test", role: "user", is_active: true,
    page_cli_enabled: false, avatar_url: null, created_at: null, updated_at: null,
    last_login_at: null, oauth_provider: null, oauth_subject: null,
  },
  list_creator_notifications: {
    items: [
      { id: 401, title: "项目资料已完成整理", body: "最近一次整理已完成，涉及 3 个章节。", created_at: "2026-10-13T02:00:00Z", is_read: false },
      { id: 402, title: "补充创作计划", body: "请在下次编辑前确认角色关系与场景信息。", created_at: "2026-10-12T16:00:00Z", is_read: true },
    ],
    unread_count: 1,
  },
  mark_creator_notification_read: null,
  get_package_preferences: { host_scope: "ui-fixture-host", hidden_package_ids: [] },
  get_project_fact_feedback: {
    project_id: 1, interval_chapters: 5, consolidated_chapters: [], pending_chapters: [],
    legacy_chapters: [1, 2], last_consolidated_at: null, workflow_kind: null,
    workflow_run_id: null, workflow_status: null, can_resume: false, error: null, changes: [],
  },
  list_projects: { items: projects, page: 1, page_size: 20, total: projects.length },
  list_all_projects: projects,
  get_project: project,
  list_chapters: chapters,
  list_chapter_outline_index: [],
  list_chapter_index: chapters.map(({ content: _content, ...chapter }) => ({
    ...chapter,
    body_character_count: 28,
  })),
  list_chapter_outlines: [],
  list_my_project_invites: [],
  list_themes: [{
    id: 1, user_id: 1, name: "书房主题", mode: "light", is_active: false, is_system_default: false,
    document: { version: 1, backgrounds: {}, tokens: { "--color-primary": "151 72 29", "--color-bg-primary": "241 238 232", "--color-bg-secondary": "255 252 245", "--color-text-primary": "44 24 16", "--color-border": "205 194 181" } },
    resources: [],
  }],
  get_theme_preference: { appearance: "light", user_id: 1 },
  prompt_list: [
    {
      name: "story_prompt", title: "写作提示词", description: "写作流程", category: "writing",
      content: "保留人物行动的因果。", dependencies: [], is_modified: false,
      path: "prompts/writing/story.md", tags: [], used_by: [], version: "1",
    },
    {
      name: "image_prompt", title: "画面提示词", description: "画面生成", category: "media",
      content: "保持画面构图稳定。", dependencies: [], is_modified: false,
      path: "prompts/media/image.md", tags: [], used_by: [], version: "1",
    },
  ].map(promptEntryFixture),
  prompt_list_categories: [
    { key: "writing", label: "写作", description: "写作相关提示词", order: 1 },
    { key: "media", label: "素材", description: "素材相关提示词", order: 2 },
  ],
  get_blueprint: null,
  list_profiles: [],
  active: [],
  list_llm_config: [],
  list_model_provider_catalog: {
    llm: [
      { id: "deepseek", display_name: "DeepSeek", default_base_url: "https://api.deepseek.com/v1", protocol: "openai_chat_completions" },
      { id: "openai", display_name: "OpenAI", default_base_url: "https://api.openai.com/v1", protocol: "openai_chat_completions" },
    ],
    embedding: [], image: [], video: [],
  },
};

let fixtureScript;
let fixtureSessionId;
const fixturePath = process.env.A4N_UI_FIXTURE_PATH
  ?? fileURLToPath(new URL("../../../.dev-runtime/ui-pages/ui-audit-fixtures.json", import.meta.url));

const capabilityModules = JSON.parse(readFileSync(new URL(
  "../../../crates/process/a4n-capability-catalog/capability-package-catalog.json", import.meta.url,
), "utf8")).frontend_modules.map(({ id, package_id, routes, settings_tab }) => ({
  module_id: id, package_id, routes, settings_tab, manifest_sha256: "a".repeat(64),
}));

export async function installUiFixtures(browser, overrides = {}) {
  if (fixtureScript && fixtureSessionId === browser.sessionId) await fixtureScript.remove();
  fixtureScript = undefined;
  fixtureSessionId = undefined;
  await mkdir(dirname(fixturePath), { recursive: true });
  const data = {
    ...uiFixtures, capabilityModules, ...overrides, accountModelsKey: `a4n:ui-models:${randomUUID()}`,
  };
  await writeFile(fixturePath, JSON.stringify({ ...data, ...providerModelFixtures(data) }));

  const installFixtures = () => {
    const nativeFetch = window.fetch.bind(window);
    const params = new URL(location.href).searchParams;
    const authenticated = !params.has("ui-auth");
    // Production modules can initialize auth before the fixture request resolves.
    if (authenticated) {
      localStorage.setItem("a4n:current_user_id", "1");
      localStorage.setItem("a4n:current_access_token", "ui-test-fixture");
    } else {
      localStorage.removeItem("a4n:current_user_id");
      localStorage.removeItem("a4n:current_access_token");
    }
    localStorage.setItem("a4n:settings:locale", params.get("ui-locale") ?? "zh-CN");
    const guestAppearance = params.get("ui-appearance");
    if (["system", "light", "dark"].includes(guestAppearance)) {
      localStorage.setItem("a4n:theme-appearance:guest", guestAppearance);
    }
    let fixtureReady;
    const nativeDraftStorage = params.get("ui-native-draft-storage") === "1";
    if (nativeDraftStorage) {
      // Runtime mode is selected while the first application modules load. Mark
      // the page as Tauri before that load; the real fixture invoke bridge is
      // installed below once the shared fixture document is ready.
      window.__A4N_API_BASE_URL__ = `${location.origin}/api`;
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        invoke: async (...args) => {
          await fixtureReady;
          const invoke = window.__uiAuditNativeInvoke;
          if (!invoke) throw new Error("Native fixture bridge is not ready");
          return invoke(...args);
        },
      };
    }
    window.fetch = async (input, options) => {
      const url = new URL(typeof input === "string" ? input : input.url, location.href);
      if (!url.pathname.startsWith("/api/")) return nativeFetch(input, options);
      const handleApiRequest = await fixtureReady;
      return handleApiRequest(input, options);
    };
    fixtureReady = (async () => {
      const response = await nativeFetch("/__ui-audit-fixtures.json", { cache: "no-store" });
      if (!response.ok) throw new Error(`UI audit fixture request failed: HTTP ${response.status}`);
      const fixtures = await response.json();
      Object.assign(fixtures, JSON.parse(params.get("ui-fixtures") ?? "{}"));
      if (window.name === "a4n-test-center") {
        const encoded = sessionStorage.getItem("a4n:test-center-fixtures");
        if (encoded) Object.assign(fixtures, JSON.parse(decodeURIComponent(encoded)));
      }
      if (params.has("ui-creator")) {
        fixtures.get_current_user = { ...fixtures.get_current_user, role: "user" };
      }
      const profileReviewRole = params.has("ui-object-summary-review") || params.has("ui-n11-viewer")
        ? "viewer"
        : "owner";
      for (const record of [
        fixtures.projectRecords?.find((item) => item.id === 1),
        fixtures.list_projects?.items?.find((item) => item.id === 1),
      ]) {
        if (record) record.my_role = profileReviewRole;
      }
      const deferred = [...new Set([...(fixtures.deferred ?? []), ...params.getAll("ui-defer")])];
      const failNext = [...(fixtures.failNext ?? []), ...JSON.parse(params.get("ui-fail") ?? "[]")];
      window.__uiAudit = {
        fixtures,
        projectState: params.get("ui-state"),
        commands: [],
        requests: [],
        deferred,
        failNext,
        pending: [],
        unexpected: [],
        errors: [],
        modelRequests: [],
        agentMessages: [],
        moduleRequests: [],
        emitPageSessionNavigate: null,
        draws: { attached: 0, detached: 0 },
      };
      window.addEventListener("error", (event) => window.__uiAudit.errors.push(`${event.message}\n${event.error?.stack ?? ""}`));
      window.addEventListener("unhandledrejection", (event) => window.__uiAudit.errors.push(String(event.reason)));
      const handleApiRequest = async (input, options) => {
        const url = new URL(typeof input === "string" ? input : input.url, location.href);
        if (!url.pathname.startsWith("/api/")) return nativeFetch(input, options);
        if (url.pathname === "/api/meta/frontend-modules") {
          const modules = window.__TAURI_INTERNALS__ ? [] : fixtures.capabilityModules;
          return Response.json({ schema_version: 3, modules });
        }
        const moduleMatch = url.pathname.match(/^\/api\/capability-modules\/([a-z0-9-]+)$/);
        if (moduleMatch) {
          const moduleId = moduleMatch[1];
          const manifestSha256 = url.searchParams.get("manifest_sha256");
          const active = fixtures.capabilityModules.some((module) =>
            module.module_id === moduleId && module.manifest_sha256 === manifestSha256);
          if (!active || window.__TAURI_INTERNALS__) return new Response("not found", { status: 404 });
          window.__uiAudit.moduleRequests.push({ moduleId, manifestSha256 });
          const response = await nativeFetch("/__ui-audit-capabilities/" + moduleId + ".js");
          if (!response.ok) return response;
          return Response.json({ source: await response.text() });
        }
        const method = options?.method ?? "GET";
        const agentPath = url.pathname.match(/^\/api\/agent-threads\/([^/]+)(?:\/(messages|events))?$/);
      const command = fixtures.commandByPath?.[url.pathname] ?? (
        url.pathname === "/api/commands/get_current_user"
          ? "get_current_user"
          : url.pathname === "/api/commands/get_package_preferences"
            ? "get_package_preferences"
            : agentPath
              ? agentPath[2] === "events"
                ? "agent-events"
                : agentPath[2] === "messages"
                  ? "agent-messages"
                  : decodeURIComponent(agentPath[1])
              : url.pathname === "/api/agent-threads" && method === "POST"
                ? "create_agent_thread"
                : url.pathname.split("/").at(-1)
      );
        window.__uiAudit.commands.push(command);
        const body = options?.body ? JSON.parse(options.body) : {};
        window.__uiAudit.requests.push({ command, body });
        const failureIndex = window.__uiAudit.failNext.findIndex((failure) => failure.command === command);
        if (failureIndex >= 0) {
          const [failure] = window.__uiAudit.failNext.splice(failureIndex, 1);
          return Response.json({
            code: failure.code ?? "unavailable",
            message: failure.message,
            retryable: failure.retryable ?? true,
            trace_id: null,
            details: {},
          }, { status: failure.status ?? 503 });
        }
        if (window.__uiAudit.deferred.includes(command)) {
          return new Promise((resolve) => window.__uiAudit.pending.push({ command, body, resolve }));
        }
        if (command === "list_provider_connections") {
          return Response.json(fixtures.list_provider_connections.map((connection) => ({ ...connection, scope: body.input.scope })));
        }
        if (body.scope === "personal" && command in (fixtures.accountModels ?? {})) {
          const models = JSON.parse(localStorage.getItem(fixtures.accountModelsKey) ?? "null") ?? fixtures.accountModels;
          return Response.json(models[command]);
        }
        const modelCommand = {
          set_default_llm_config: "list_llm_config", set_default_image_config: "list_image_configs", set_default_video_config: "list_video_configs", set_default_embedding_config: "list_embedding_config",
          update_llm_config: "list_llm_config", update_image_config: "list_image_configs", update_video_config: "list_video_configs", update_embedding_config: "list_embedding_config",
        }[command];
        if (modelCommand && (body.scope ?? body.input?.config?.binding.scope) === "personal") {
          const models = JSON.parse(localStorage.getItem(fixtures.accountModelsKey) ?? "null") ?? fixtures.accountModels;
          const current = models[modelCommand].find((model) => model.id === body.configId);
          if (!current) throw new Error(`Missing account model fixture: ${body.configId}`);
          if (command.startsWith("set_default_")) {
            for (const model of models[modelCommand]) model.is_default = model.id === body.configId;
          } else {
            if (body.input.expected_revision !== current.revision) return Response.json({ message: "fixture revision conflict" }, { status: 409 });
            Object.assign(current, body.input.config, { revision: current.revision + 1 });
          }
          localStorage.setItem(fixtures.accountModelsKey, JSON.stringify(models));
          return Response.json(command.startsWith("set_default_") ? null : current);
        }
        if (url.pathname.startsWith("/api/ui-sessions") && fixtures.pageSessions) {
          const state = fixtures.pageSessions.createResponse;
          const method = options?.method ?? "GET";
          const touch = () => Object.assign(state.session, {
            last_seen_at: new Date().toISOString(), updated_at: new Date().toISOString(),
            expires_at: new Date(Date.now() + state.lease_seconds * 1000).toISOString(),
          });
          if (url.pathname === "/api/ui-sessions" && method === "POST") {
            Object.assign(state.session, { client: body.client, tab_id: body.tab_id });
            touch();
            return Response.json(state);
          }
          if (new Headers(options?.headers).get("X-UI-Session-Token") !== state.ui_session_token) {
            return Response.json({ message: "Missing fixture UI session token" }, { status: 401 });
          }
          if (url.pathname === "/api/ui-sessions/events" && method === "GET") {
            return new Response(new ReadableStream({ start(controller) {
              const emitPageSessionNavigate = (route) => {
                const session = fixtures.pageSessions.createResponse.session;
                session.route = route;
                session.context_revision += 1;
                touch();
                const event = { kind: "navigate", operation: null, reason: "fixture", route, session: { ...session } };
                controller.enqueue(new TextEncoder().encode(`event: page_session\ndata: ${JSON.stringify(event)}\n\n`));
              };
              const close = () => {
                controller.close();
                if (window.__uiAudit.emitPageSessionNavigate === emitPageSessionNavigate) {
                  window.__uiAudit.emitPageSessionNavigate = null;
                }
              };
              window.__uiAudit.emitPageSessionNavigate = emitPageSessionNavigate;
              if (options?.signal?.aborted) close();
              else {
                for (const event of fixtures.pageSessions.events ?? []) {
                  Object.assign(state.session, event.session);
                  controller.enqueue(new TextEncoder().encode(`event: page_session\ndata: ${JSON.stringify(event)}\n\n`));
                }
                options?.signal?.addEventListener("abort", close, { once: true });
              }
            } }), { headers: { "Content-Type": "text/event-stream" } });
          }
          const prefix = `/api/ui-sessions/${state.session.ui_session_id}`;
          if (url.pathname === `${prefix}/authorize` && method === "POST") return Response.json(fixtures.pageSessions.authorizationResponse);
          if ((url.pathname === `${prefix}/context` && method === "PATCH")
            || (url.pathname === `${prefix}/heartbeat` && method === "POST")) {
            if (state.session.status === "offline") {
              return Response.json({ code: "conflict", message: "page_session_offline", retryable: false, trace_id: null, details: {} }, { status: 409 });
            }
            Object.assign(state.session, command === "context" ? body : body.context ?? {});
            touch();
            return Response.json(state.session);
          }
          if (url.pathname === `${prefix}/control/detach` && method === "POST") {
            state.session.status = "idle";
            state.session.agent_id = null;
            state.session.operation_id = null;
            state.session.mode = "page";
            return Response.json(state.session);
          }
        }
        if (command === "get_current_user" && !authenticated) {
          return new Response(JSON.stringify({ code: "unauthorized", message: "Not signed in" }), { status: 401 });
        }
        if (command === "get_current_user" || command === "get_package_preferences") {
          if (!(command in fixtures)) throw new Error(`Missing UI fixture: ${command}`);
          return Response.json(fixtures[command]);
        }
        if (command === "agent-events") {
          return new Response(new ReadableStream({
            start(controller) {
              if (options?.signal?.aborted) controller.close();
              else options?.signal?.addEventListener("abort", () => controller.close(), { once: true });
            },
          }), { headers: { "Content-Type": "text/event-stream" } });
        }
        if (command === "agent-messages") {
          return new Promise((resolve) => window.__uiAudit.agentMessages.push({ input: body, resolve }));
        }
        if (command === "list_projects") {
          const state = window.__uiAudit.projectState;
          if (state === "empty") return Response.json({ items: [], page: 1, page_size: 20, total: 0 });
          if (state === "error") return Response.json({ code: "unavailable", message: fixtures.projectLoadError, retryable: true, trace_id: null, details: {} }, { status: 503 });
          if (state === "loading") return new Promise((_resolve, reject) => {
            options?.signal?.addEventListener("abort", () => reject(new DOMException("Aborted", "AbortError")), { once: true });
          });
          const page = body.page ?? 1, pageSize = body.pageSize ?? 20;
          const access = body.accessScope ?? "all";
          if (!Number.isInteger(page) || page < 1 || !Number.isInteger(pageSize) || pageSize < 1
            || !["all", "owned", "collaborating"].includes(access)) throw new Error("Invalid project-list fixture query");
          const items = fixtures.list_projects.items.filter((project) =>
            (!body.projectKind || project.project_kind === body.projectKind)
            && (access === "all" || (access === "owned" ? project.my_role === "owner" : project.my_role !== "owner")),
          );
          return Response.json({ items: items.slice((page - 1) * pageSize, page * pageSize), page, page_size: pageSize, total: items.length });
        }
        if (command === "list_all_projects") {
          if (!Array.isArray(fixtures.list_all_projects)) throw new Error("Missing UI fixture: list_all_projects");
          return Response.json(fixtures.list_all_projects);
        }
        if (command === "list_object_profile_index") {
          const projectId = body.input?.project_id;
          const profiles = fixtures.byProject?.[projectId]?.list_object_profiles
            ?? fixtures.list_object_profiles;
          if (!Array.isArray(profiles)) throw new Error(`Missing object profile index fixture: ${projectId}`);
          return Response.json(profiles.map((profile) => ({
            created_at: profile.created_at,
            evidence_present: Array.isArray(profile.evidence_json) && profile.evidence_json.length > 0,
            first_seen_chapter: profile.first_seen_chapter,
            generated_image_count: profile.generated_image_count,
            id: profile.id,
            importance: profile.importance,
            last_seen_chapter: profile.last_seen_chapter,
            location_context: profile.location_context,
            name: profile.name,
            object_type: profile.object_type,
            ownership_kind: profile.ownership_kind,
            project_id: profile.project_id,
            story_usage: profile.story_usage,
            updated_at: profile.updated_at,
            visual_description: profile.visual_description,
          })));
        }
        if (url.pathname === "/api/agent-threads") {
          if (method === "POST") {
            if (fixtures.agentThreadCreateResponses) {
              const created = fixtures.agentThreadCreateResponses.find(({ thread }) =>
                thread.kind === body.kind && thread.capability === body.capability
                && thread.scope?.project_id === body.scope?.project_id
                && thread.scope?.chapter_id === body.scope?.chapter_id
                && thread.scope?.resource_kind === body.scope?.resource_kind
                && thread.scope?.resource_id === body.scope?.resource_id,
              );
              if (!created) throw new Error(`Missing Agent thread creation fixture for ${body.capability ?? "unscoped"}`);
              return Response.json(created.thread, { status: 201 });
            }
            if ("create_agent_thread" in fixtures) {
              return Response.json(fixtures.create_agent_thread, { status: 201 });
            }
            throw new Error("Missing create_agent_thread fixture");
          }
          if (method !== "GET") throw new Error(`Unexpected Agent thread fixture method: ${method}`);
          return new Response(JSON.stringify(fixtures.agentSnapshots.map((item) => item.thread)), { headers: { "Content-Type": "application/json" } });
        }
        const agentRunControlPath = url.pathname.match(/^\/api\/agent-runs\/([^/]+)\/control$/);
        if (agentRunControlPath && method === "POST") {
          const run = fixtures.agentSnapshots.flatMap((snapshot) => snapshot.runs).find((item) => item.id === agentRunControlPath[1]);
          if (!run) throw new Error(`Missing Agent run fixture: ${agentRunControlPath[1]}`);
          if (body.budget) run.budget = { ...run.budget, ...body.budget };
          Object.assign(run, {
            status: body.action === "pause" ? "paused" : body.action === "resume" ? "running" : body.action === "cancel" ? "cancelled" : run.status,
            waiting_reason: body.action === "resume" ? null : run.waiting_reason,
          });
          return Response.json(run);
        }
        const agentRunPath = url.pathname.match(/^\/api\/agent-runs\/([^/]+)$/);
        if (agentRunPath) {
          if ((options?.method ?? "GET") !== "GET") throw new Error(`Unexpected Agent run fixture method: ${options.method}`);
          const run = fixtures.agentSnapshots.flatMap((snapshot) => snapshot.runs).find((item) => item.id === agentRunPath[1]);
          if (!run) throw new Error(`Missing Agent run fixture: ${agentRunPath[1]}`);
          return Response.json(run);
        }
        if (url.pathname === "/api/generation-tasks/active" && fixtures.generationTasks) {
          const projectId = url.searchParams.get("project_id");
          const tasks = Object.values(fixtures.generationTasks).map((task) => task.summary);
          return Response.json(tasks.filter((task) => ["reserved", "running", "finalizing", "cancelling"].includes(task.handle.status)
            && (projectId == null || task.started.project_id === Number(projectId))));
        }
        if (command === "visual-plan-edits") {
          return new Response(new ReadableStream({
            start(controller) {
              if (options?.signal?.aborted) controller.close();
              else options?.signal?.addEventListener("abort", () => controller.close(), { once: true });
            },
          }), { headers: { "Content-Type": "text/event-stream" } });
        }
        const generationPath = url.pathname.match(/^\/api\/generation-tasks\/([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})(?:\/(snapshot|events))?$/i);
        if (generationPath && fixtures.generationTasks) {
          const task = fixtures.generationTasks[generationPath[1]];
          if (!task) throw new Error(`Missing generation task fixture: ${generationPath[1]}`);
          if (generationPath[2] === "events") {
            const headers = new Headers(options?.headers);
            const after = Number((headers.get("Last-Event-ID") ?? "0:0").split(":").at(-1));
            const stream = task.events.filter((event) => event.sequence > after)
              .map((event) => `id: ${event.attempt}:${event.sequence}\nevent: generation_task_event\ndata: ${JSON.stringify(event)}\n\n`).join("");
            return new Response(stream, { headers: { "Content-Type": "text/event-stream" } });
          }
          return Response.json(generationPath[2] === "snapshot" ? task.snapshot : task.summary);
        }
        if (agentPath) {
          const snapshot = [...fixtures.agentSnapshots, ...(fixtures.agentThreadCreateResponses ?? [])]
            .find((item) => item.thread.id === agentPath[1]);
          if (!snapshot) throw new Error(`Missing Agent fixture: ${agentPath[1]}`);
          if (agentPath[2] === "messages" && options.method === "POST") {
            return new Promise((resolve) => window.__uiAudit.agentMessages.push({ input: JSON.parse(options.body), resolve }));
          }
          if (agentPath[2] === "events") {
            return new Response(new ReadableStream({
              start(controller) {
                if (options.signal.aborted) controller.close();
                else options.signal.addEventListener("abort", () => controller.close(), { once: true });
              },
            }), { headers: { "Content-Type": "text/event-stream" } });
          }
          if (!agentPath[2]) return new Response(JSON.stringify(snapshot), { headers: { "Content-Type": "application/json" } });
          throw new Error(`Unexpected Agent fixture request: ${options.method} ${url.pathname}`);
        }
        if (url.pathname.startsWith("/api/agent-approvals/") && options?.method === "POST") {
          const approvalId = url.pathname.split("/").at(-1);
          const approval = fixtures.agentSnapshots.flatMap((item) => item.approvals).find((item) => item.id === approvalId);
          if (!approval) throw new Error(`Missing Agent approval fixture: ${approvalId}`);
          Object.assign(approval, {
            status: body.decision === "approve" ? "approved" : "rejected",
            decision: body.decision,
            decided_at: new Date().toISOString(),
            decided_by_user_id: 1,
          });
          return Response.json(approval);
        }
        if (command === "get_project") {
          const projectId = JSON.parse(options.body).projectId;
          const record = fixtures.projectRecords.find((item) => item.id === projectId);
          if (!record) throw new Error(`Missing project fixture: ${projectId}`);
          return new Response(JSON.stringify(record), { headers: { "Content-Type": "application/json" } });
        }
        if (command === "update_project") {
          const { projectId, input } = JSON.parse(options.body);
          const record = fixtures.projectRecords.find((item) => item.id === projectId);
          if (!record) throw new Error(`Missing project fixture: ${projectId}`);
          Object.assign(record, input);
          return Response.json(record);
        }
        if (command === "add_profile_attribute") {
          const { profile_id: profileId, chapter_number: chapterNumber, category, key, value: nextValue, cause, evidence } = body.input;
          const profile = fixtures.list_profiles?.find((item) => item.id === profileId);
          if (!profile) throw new Error(`Missing profile fixture: ${profileId}`);
          const field = category === "explicit" ? "explicit_attributes" : category === "implicit" ? "implicit_attributes" : "social_attributes";
          profile.base_attributes[field][key] = nextValue;
          profile.attribute_counts[category] = (profile.attribute_counts[category] ?? 0) + 1;
          return Response.json({
            event: {
              id: profileId * 1000 + profile.attribute_counts[category],
              chapter_number: chapterNumber,
              category,
              key,
              old_value: null,
              new_value: nextValue,
              operation: "add",
              cause,
              evidence,
              source_kind: "manual",
              change_description: "界面测试新增属性",
              timestamp: new Date().toISOString(),
            },
            warnings: [],
          });
        }
        if (command === "update_project_member_role") {
          const { projectId, memberUserId, input } = JSON.parse(options.body);
          if (projectId !== 1) throw new Error(`Missing project member fixture: ${projectId}/${memberUserId}`);
          const member = fixtures.list_project_members.find((item) => item.user_id === memberUserId);
          if (!member) throw new Error(`Missing project member fixture: ${projectId}/${memberUserId}`);
          member.role = input.role;
          return new Response(null, { status: 204 });
        }
        if (command === "remove_project_member") {
          const { projectId, memberUserId } = JSON.parse(options.body);
          if (projectId !== 1) throw new Error(`Missing project member fixture: ${projectId}/${memberUserId}`);
          fixtures.list_project_members = fixtures.list_project_members.filter((item) => item.user_id !== memberUserId);
          return new Response(null, { status: 204 });
        }
        if (command === "revoke_project_invite") {
          const { projectId, inviteId } = JSON.parse(options.body);
          if (projectId !== 1) throw new Error(`Missing project invite fixture: ${projectId}/${inviteId}`);
          fixtures.list_project_invites = fixtures.list_project_invites.filter((item) => item.id !== inviteId);
          return new Response(null, { status: 204 });
        }
        if (command === "cancel_admin_task") {
          const { taskId } = JSON.parse(options.body);
          if (!Array.isArray(fixtures.list_pending_task_index)
            || !fixtures.list_pending_task_index.some((task) => task.id === taskId)) {
            throw new Error(`Missing pending task fixture: ${taskId}`);
          }
          fixtures.list_pending_task_index = fixtures.list_pending_task_index.filter((task) => task.id !== taskId);
          return Response.json(true);
        }
        if (command === "update_theme") {
          const { themeId, input } = JSON.parse(options.body);
          const record = fixtures.list_themes.find((item) => item.id === themeId);
          Object.assign(record, input);
          return new Response(JSON.stringify(record), { headers: { "Content-Type": "application/json" } });
        }
        if (command === "detect_llm_config_models" && !(command in fixtures)) {
          return new Promise((resolve) => {
            window.__uiAudit.modelRequests.push({ resolve });
          });
        }
        const projectId = body.input?.project_id ?? body.input?.derived_project_id ?? body.projectId ?? body.project_id;
        const chapterId = body.input?.chapter_id ?? body.input?.source_chapter_id ?? body.chapterId ?? body.chapter_id ?? body.input?.chapter_number ?? body.chapterNumber ?? body.chapter_number;
        const profileName = body.input?.name ?? body.name;
        const profileId = body.input?.profile_id ?? body.profileId ?? body.characterId
          ?? fixtures.list_profiles?.find((profile) => profile.name === profileName)?.id;
        if (command === "list_import_queue_index" && Array.isArray(fixtures.list_import_queue)) {
          return Response.json(fixtures.list_import_queue
            .filter((review) => review.project_id === projectId)
            .map(({ id, project_id, filename, review_status, created_at, updated_at }) => ({
              id, project_id, filename, review_status, created_at, updated_at,
            })));
        }
        if (command === "get_import_review" && Array.isArray(fixtures.list_import_queue)) {
          const review = fixtures.list_import_queue.find((item) => item.id === body.input?.review_id);
          if (!review) throw new Error(`Missing import review fixture: ${body.input?.review_id}`);
          return Response.json(review);
        }
        if (command === "get_profile_state_at_chapter" && fixtures.byProfileChapter) {
          const value = fixtures.byProfileChapter[profileId]?.[body.input?.chapter_number];
          if (!value) throw new Error(`Missing profile chapter fixture: ${profileId}/${body.input?.chapter_number}`);
          return Response.json(value);
        }
        if (command === "get_chapter" && fixtures.list_chapters) {
          const requestedChapterId = body.input?.chapter_id ?? body.chapter_id;
          const value = fixtures.list_chapters.find((chapter) => chapter.id === requestedChapterId)
            ?? fixtures.list_chapters[0];
          if (!value) throw new Error(`Missing chapter fixture: ${requestedChapterId}`);
          return Response.json(value);
        }
        if (command === "get_snapshot" && fixtures.bySnapshot) {
          const value = fixtures.bySnapshot[body.input?.content_hash];
          if (!value) throw new Error(`Missing snapshot fixture: ${body.input?.content_hash}`);
          return Response.json(value);
        }
        if (command === "get_project_asset_dependency_graph_node_detail" && fixtures.byAssetNode) {
          const value = fixtures.byAssetNode[body.nodeId];
          if (!value) throw new Error(`Missing asset node fixture: ${body.nodeId}`);
          return Response.json(value);
        }
        if (command === "get_primary_portrait" && fixtures.byProfile) {
          return Response.json(fixtures.list_portraits_by_project.find((portrait) => portrait.profile_id === profileId && portrait.is_primary) ?? null);
        }
        if (["load_video_playback_data", "load_video_scrub_playback_data"].includes(command) && fixtures.playbackData) {
          const value = fixtures.playbackData[fixtures.videoDurations[body.videoId]];
          if (!value) throw new Error(`Missing playback fixture: ${body.videoId}`);
          return Response.json(value);
        }
        if (["load_cached_assembled_chapter_video_preview", "assemble_chapter_videos"].includes(command) && fixtures.assemblyPreviews) {
          const metadata = fixtures.assemblyPreviews[chapterId];
          if (!metadata) throw new Error(`Missing assembly fixture: ${chapterId}`);
          return Response.json({ ...metadata, ...fixtures.playbackData[metadata.duration_secs], cached: command.startsWith("load_cached") });
        }
        if (command === "list_source_snapshot_chapter_index" || command === "get_source_snapshot_chapter") {
          const snapshot = [fixtures.byProject?.[projectId], fixtures].find(
            (item) => item && Object.hasOwn(item, "list_source_snapshot_chapters"),
          );
          if (!snapshot) throw new Error(`Missing source snapshot fixture: ${projectId}`);
          if (command === "list_source_snapshot_chapter_index") {
            return Response.json(snapshot.list_source_snapshot_chapters.map(({ id, snapshot_id, source_chapter_id, chapter_number, title }) => ({
              id, snapshot_id, source_chapter_id, chapter_number, title,
            })));
          }
          const chapter = snapshot.list_source_snapshot_chapters.find(
            (item) => item.source_chapter_id === chapterId,
          );
          if (!chapter) throw new Error(`Missing source snapshot chapter fixture: ${projectId}/${chapterId}`);
          return Response.json(chapter);
        }
        const sources = [fixtures.byProject?.[projectId]?.byChapter?.[chapterId], fixtures.byChapter?.[chapterId], fixtures.byProfile?.[profileId], fixtures.byProject?.[projectId], fixtures];
        const source = sources.find((item) => item && Object.hasOwn(item, command));
        if (!source) {
          window.__uiAudit.unexpected.push(command);
          return new Response(JSON.stringify({ message: `Missing UI fixture: ${command}` }), { status: 501 });
        }
        let value = source[command];
        if (Array.isArray(value)) {
          if (command === "list_images_by_projects") value = value.filter((image) => body.input.project_ids.includes(image.project_id));
          if (command === "list_images_by_project") value = value.filter((image) => image.project_id === projectId);
          if (command === "list_images_by_chapter") value = value.filter((image) => image.project_id === projectId && image.chapter_id === chapterId);
          if (command === "list_manga_pipeline_statuses") value = value.filter((status) => body.input.chapter_ids.includes(status.chapter_id));
          if (command === "list_profile_materials") {
            const { kind, filter, query } = body.input;
            value = value.filter((item) => (!kind || kind === "all" || item.kind === kind)
              && (!filter || filter === "all" || item.material_state === filter)
              && (!query || `${item.profile.name} ${item.profile.primary_text}`.includes(query)));
          }
        }
        if (command === "cancel_import_analysis") {
          fixtures.get_project_import_analysis_progress = value;
        } else if (command === "run_import_project_analysis") {
          fixtures.get_project_import_analysis_progress = value.progress;
        } else if (command === "import_project_text_upload" && Array.isArray(fixtures.list_import_queue)) {
          fixtures.list_import_queue.push(...value);
        } else if (command === "batch_accept_reviews" && Array.isArray(fixtures.list_import_queue)) {
          const accepted = new Map(value.accepted_reviews.map((review) => [review.id, review]));
          fixtures.list_import_queue = fixtures.list_import_queue.map((review) => accepted.get(review.id) ?? review);
        } else if (["accept_import_review", "reject_import_review"].includes(command)
          && Array.isArray(fixtures.list_import_queue)) {
          fixtures.list_import_queue = fixtures.list_import_queue.map((review) =>
            review.id === value.id ? value : review,
          );
        } else if (command === "delete_import_review" && Array.isArray(fixtures.list_import_queue)) {
          fixtures.list_import_queue = fixtures.list_import_queue.filter(
            (review) => review.id !== body.input?.review_id,
          );
        }
        return Response.json(value);
      };
      if (params.get("ui-native-draft-storage") === "1") {
        const storageKey = "__a4n_ui_audit_native_frontend_state";
        const state = JSON.parse(sessionStorage.getItem(storageKey) ?? "{}");
        for (let index = 0; index < localStorage.length; index += 1) {
          const key = localStorage.key(index);
          const value = key?.startsWith("a4n:") ? localStorage.getItem(key) : null;
          if (key && value !== null && !Object.hasOwn(state, key)) state[key] = value;
        }
        const nativeStorage = window.__uiAudit.nativeStorage = {
          calls: [], removedDraftKeys: [], pendingDraftWrite: false, releaseDraftWrite: null, state,
        };
        const persistNativeState = () => sessionStorage.setItem(storageKey, JSON.stringify(state));
        const eventCallbacks = new Map();
        const eventListeners = new Map();
        let nextCallbackId = 1;
        let nextEventId = 1;
        const emitNativeEvent = (event, payload) => {
          for (const [eventId, listener] of eventListeners) {
            if (listener.event !== event) continue;
            const callback = eventCallbacks.get(listener.handler);
            if (!callback) throw new Error(`Unknown native event callback: ${listener.handler}`);
            callback({ event, id: eventId, payload });
          }
        };
        window.__A4N_API_BASE_URL__ = `${location.origin}/api`;
        window.__TAURI_INTERNALS__ = {
          metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
          invoke: async (command, args = {}) => {
            nativeStorage.calls.push({ command, args });
            if (command === "get_all_frontend_state") return { ...state };
            if (command === "plugin:event|listen") {
              if (!eventCallbacks.has(args.handler)) {
                throw new Error(`Unknown native event callback: ${args.handler}`);
              }
              const eventId = nextEventId++;
              eventListeners.set(eventId, { event: args.event, handler: args.handler, target: args.target });
              return eventId;
            }
            if (command === "plugin:event|unlisten") {
              const listener = eventListeners.get(args.eventId);
              if (!listener || listener.event !== args.event) {
                throw new Error(`Unknown native event listener: ${args.eventId}`);
              }
              eventListeners.delete(args.eventId);
              eventCallbacks.delete(listener.handler);
              return null;
            }
            if (command === "set_frontend_state_many") {
              const entries = args.entries ?? {};
              if (Object.keys(entries).some((key) => key.startsWith("a4n:writing_draft:"))) {
                if (nativeStorage.pendingDraftWrite) throw new Error("A draft storage write is already pending");
                nativeStorage.pendingDraftWrite = true;
                return new Promise((resolve) => {
                  nativeStorage.releaseDraftWrite = () => {
                    Object.assign(state, entries);
                    persistNativeState();
                    emitNativeEvent("a4n:frontend-state-changed", { keys: Object.keys(entries) });
                    nativeStorage.pendingDraftWrite = false;
                    nativeStorage.releaseDraftWrite = null;
                    resolve(null);
                  };
                });
              }
              Object.assign(state, entries);
              persistNativeState();
              emitNativeEvent("a4n:frontend-state-changed", { keys: Object.keys(entries) });
              return null;
            }
            if (command === "remove_frontend_state_many") {
              const keys = args.keys ?? [];
              nativeStorage.removedDraftKeys.push(...keys.filter((key) => key.startsWith("a4n:writing_draft:")));
              for (const key of keys) delete state[key];
              persistNativeState();
              emitNativeEvent("a4n:frontend-state-changed", { keys });
              return null;
            }
            if (command === "log_from_frontend") return null;
            throw new Error(`Unexpected native fixture command: ${command}`);
          },
          convertFileSrc: (path) => path,
          transformCallback: (callback) => {
            const callbackId = nextCallbackId++;
            eventCallbacks.set(callbackId, callback);
            return callbackId;
          },
          unregisterCallback: (callbackId) => eventCallbacks.delete(callbackId),
        };
        window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
          unregisterListener: (event, eventId) => {
            const listener = eventListeners.get(eventId);
            if (!listener || listener.event !== event) {
              throw new Error(`Unknown native event listener: ${eventId}`);
            }
            eventCallbacks.delete(listener.handler);
          },
        };
        window.__uiAuditNativeInvoke = window.__TAURI_INTERNALS__.invoke;
      }
      const clearRect = CanvasRenderingContext2D.prototype.clearRect;
      CanvasRenderingContext2D.prototype.clearRect = function (...args) {
        if (this.canvas.width === 520 && this.canvas.height === 240) {
          window.__uiAudit.draws[this.canvas.isConnected ? "attached" : "detached"]++;
        }
        return clearRect.apply(this, args);
      };
      return handleApiRequest;
    })();
  };
  const result = await browser.scriptAddPreloadScript({
    functionDeclaration: `() => (${installFixtures.toString()})()`,
  });
  fixtureScript = {
    remove: () => browser.scriptRemovePreloadScript({ script: result.script }),
  };
  fixtureSessionId = browser.sessionId;
}

export async function cleanUiFixtures() {
  if (fixtureScript && fixtureSessionId === browser.sessionId) await fixtureScript.remove();
  fixtureScript = undefined;
  fixtureSessionId = undefined;
  await rm(fixturePath, { force: true });
}
