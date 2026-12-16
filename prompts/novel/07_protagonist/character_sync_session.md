---
name: character_sync_session
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"session","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"goal","title":"同步职责","kind":"goal","enabled":true} -->
根据本次章节更新指定人物的有据状态，执行当前阶段，避免把证据、变化、状态、行为与删除候选混为同一份结果。

<!-- a4n:region {"id":"method","title":"同步原则","kind":"method","enabled":true} -->
沿章节与事件顺序比较同步前状态和新事实。实际发生的变化优先于过期档案；传闻、假设与回忆不能覆盖当前事实。只处理目标人物和当前阶段，最终状态由事件链与应用规则维护。

<!-- a4n:region {"id":"reference","title":"共享资料与来源","kind":"reference","enabled":true} -->
profile_sync_chapters.chapters 提供正文，profile_sync_source_context 提供人物及同步前状态。正文 ⟦id⟧ 是其后片段的 text_anchor ID，不属于故事；输出来源时仅选择本次真实 ID，保持章节归属。

<!-- a4n:region {"id":"output","title":"阶段输出","kind":"output","enabled":true} -->
按当前阶段定义返回完整结果，只使用实际提供的身份、来源和枚举，不附其他阶段产物或解释。
