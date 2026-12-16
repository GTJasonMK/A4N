---
name: character_sync_evidence_events
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"evidence_events","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"character_sync_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"证据事件目标","kind":"goal","enabled":true} -->
抽取与指定人物直接相关、可能影响档案更新的事实事件，供后续阶段判断。

<!-- a4n:region {"id":"method","title":"事件选择方法","kind":"method","enabled":true} -->
关注身份、关系、位置、目标、持有物、关键行为和已有属性失效的实际线索。每项说明发生了什么，区分事实与角色宣称；不复述无关剧情，不在本阶段决定属性、最终状态或删除。

<!-- a4n:region {"id":"reference","title":"证据绑定","kind":"reference","enabled":true} -->
每个事件选择对应章节正文 ⟦id⟧ 的一个 evidence_anchor_id，以单个十进制正整数输出，不加引号、括号或小数。锚点须实际支持目标人物的该事件。

<!-- a4n:region {"id":"output","title":"事件输出","kind":"output","enabled":true} -->
按本次 events 定义输出简短事实；无事件时为 []。只返回完整 JSON，不输出其他同步阶段字段。
