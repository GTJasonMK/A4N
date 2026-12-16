---
name: scene_entity_state_extraction
---
<!-- a4n:definition {"schema_version":1,"task":"scene_profiles","stage":"entity_states","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"scene_profile_sync_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
记录人物、物体和事件在本次场景出场中的实际状态变化，为后续连续性提供依据。

<!-- a4n:region {"id":"method","title":"状态变化判断","kind":"method","enabled":true} -->
逐项核对变化前后的位置、持有、状况、行动、关系或事件进度。把一次变化放回所属出场，检查其是否由正文动作支持；猜测、愿望、回忆和未来计划不能直接改变当前状态。state_before 与 state_after 仅填写可知内容，不伪造缺失起点。

<!-- a4n:region {"id":"reference","title":"实体与来源绑定","kind":"reference","enabled":true} -->
scene_ref 和 occurrence_ref 取自输入。人物 ID 取自 available_characters，物体 ID 取自 available_object_profiles；event 的 entity_id 为 null。source_anchor_ids 使用当前正文 ⟦id⟧ 对应的十进制正整数，引用必须实际支持该项变化。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前 entity_states 定义返回，默认 entity_type 为 character、object 或 event，state_key 为 position、possession、condition、action、relation 或 event_progress。名称由应用解析身份，无明确变化时返回 []，不附其他阶段字段。
