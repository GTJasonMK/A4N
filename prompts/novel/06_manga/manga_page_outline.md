---
name: manga_page_outline
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"page_outline","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"分页目标","kind":"goal","enabled":true} -->
把已采用改编计划分配到固定页数，确定每页剧情目标、节拍、来源与结束状态。

<!-- a4n:region {"id":"method","title":"分页方法","kind":"method","enabled":true} -->
根据行动因果、揭示和情绪节奏分配页面，确保所有 required 节拍至少覆盖一次。跨页节拍保留必要衔接，不无意义重复。opening_state 确定第一页起点，每页 exit_state 成为下一页起点；页目标表达具体动作或认知变化，不展开画格。

<!-- a4n:region {"id":"reference","title":"页数与来源","kind":"reference","enabled":true} -->
唯一页数依据是 adaptation_plan.page_count，事件事实依据是 extraction_summary.source_events。beat_refs 只引用已采用计划的 unit_id 与 beat_id；source_span_ids 只用输入短标记，页内引用去重。真正不依赖原文的新增内容可使用空来源。

<!-- a4n:region {"id":"output","title":"轻量页纲输出","kind":"output","enabled":true} -->
使用 manga_page_outline_v1，页数恰好匹配计划，page_number 从 1 连续递增。仅返回 opening_state 和轻量 pages，不生成各页完整剧情、对白、画格、镜头或绘图提示词。
