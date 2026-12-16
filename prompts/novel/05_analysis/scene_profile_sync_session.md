---
name: scene_profile_sync_session
---
<!-- a4n:definition {"schema_version":1,"task":"scene_profiles","stage":"session","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
执行当前场景同步阶段，建立有来源的地点、出场、转场和实体状态记录。

<!-- a4n:region {"id":"method","title":"空间与状态核对","kind":"method","enabled":true} -->
先核对当前阶段可用的章节和已校验结果，区分地点本身、一次出场、场景间转移和实体状态变化。按叙述顺序记录，不把回忆、想象或仅被提及的地点当作实际到场。沿用输入身份与来源，不替其他阶段生成结果。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
遵循本阶段输出定义，引用实际可用的场景、人物、物体和来源。没有有据可查的结果时使用允许的空集合。只返回完整结构化结果。
