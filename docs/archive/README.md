# 历史归档

[文档首页](../README.md) · [当前开发与测试入口](../development/README.md)

以下文档保留原审查日期、源码基线、测量数据和验证范围。文中的“当前”“已修复”指记录时点，不能作为最新版本的功能或验收结论。

| 日期 | 记录 |
| --- | --- |
| 2026-11-16 | [冗余与恢复路径收尾审查](redundancy-cleanup-20261116.zh.md) |
| 2026-11-07 | [debug 源码修复与 WIP 收尾](debug-closeout-20261107.zh.md) |
| 2026-11-07 | [debug 冗余代码复查与清理](debug-redundancy-cleanup-20261107.zh.md) |
| 2026-11-07 | [debug 启动重复构建修复](debug-startup-cache-20261107.zh.md) |
| 2026-10-10 | [冗余审计与清理记录](redundancy-cleanup-20261010.zh.md) |
| 2026-10-09 | [章节正文分析与续写上下文审查](chapter-writing-sync-review.zh.md) |
| 2026-10-06 | [发布体积与依赖边界测量](package-size-optimization.md) |
| 2026-10-05 | [LLM 调用输入与输出字段快照](llm-call-io-fields.zh.md) |
| 2026-10-05 | [LLM 调用上下文逐项评估](llm-call-context-assessment.zh.md) |

两份 LLM 文档包含后续收尾补记，基础清单仍来自其标注的旧版本。当前调用合同和场景以 [model_calls.json](../../scripts/tests/model_calls.json) 为准，AST 调用基线见 [model_call_sites.json](../../scripts/tests/model_call_sites.json)。
