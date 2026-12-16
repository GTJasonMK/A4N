import { describe, expect, it, vi } from "vitest";

vi.mock(".", () => ({ apiInvoke: vi.fn() }));

import { readPackageRejection } from "./package";

describe("readPackageRejection", () => {
  it("recognizes the independent image capability and retains task details", () => {
    const rejection = readPackageRejection({
      code: "package_admission_blocked", message: "请安装图像生成", retryable: false,
      trace_id: null, details: { package_id: "image-generation", reason_code: "not_installed", task_id: "task" },
    });
    expect(rejection?.details).toEqual({ package_id: "image-generation", reason_code: "not_installed", task_id: "task" });
  });

  it("does not expose unknown identifiers as validated contract values", () => {
    const rejection = readPackageRejection({
      code: "package_admission_blocked", message: "unknown package", retryable: false,
      details: { package_id: "unknown-package", reason_code: "unknown-reason", task_id: "task" },
    });
    expect(rejection?.details.package_id).toBeUndefined();
    expect(rejection?.details.reason_code).toBeUndefined();
    expect(rejection?.details.task_id).toBe("task");
  });
});
