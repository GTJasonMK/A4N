---
name: character_sync_chapter_states
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"chapter_states","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"character_sync_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"章节状态目标","kind":"goal","enabled":true} -->
为 input_chapter_numbers 中每一章生成目标人物在该章结束时的状态摘要，保持逐章可追踪。

<!-- a4n:region {"id":"method","title":"状态核对方法","kind":"method","enabled":true} -->
依次使用本次正文、事件和先前状态，追踪位置、当前目标、情绪与实际处境。区分临时行动和章节结束状态，不能用未实现计划、传闻或回忆替换当前事实。每个输入章节恰好记录一次，不增加或漏掉章节。

<!-- a4n:region {"id":"output","title":"逐章状态输出","kind":"output","enabled":true} -->
按本次 chapter_states 定义输出简短明确的 state_summary。current_location、current_goal、emotional_state 未知时为 null。不输出属性事件、行为分类、删除候选或整份最终档案。
