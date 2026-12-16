---
name: chapter_character_state
---
<!-- a4n:definition {"schema_version":1,"task":"chapter_analysis","stage":"character_state","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"chapter_analysis_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
为输入角色整理本章结束时可判断的状态，服务于后续章节连续性。

<!-- a4n:region {"id":"method","title":"状态推导方法","kind":"method","enabled":true} -->
沿正文追踪实际移动、交接、伤病、获知信息与关系变化，区分开始状态、过程和结束状态。只把已发生事件造成的变化写入 changes；计划、传闻、假设和回忆不能直接替换当前状态。保持位置、持有物与知识状态互相一致。

<!-- a4n:region {"id":"reference","title":"角色与事实范围","kind":"reference","enabled":true} -->
只处理输入 characters 中的角色，姓名与 characters[].name 完全一致。结合 content 与 event_candidates，不能新增候选外角色。没有明确变化时保守保留正文支持的状态，未知位置、状况和情绪使用 null。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按本次输出定义返回 character_states，各字段保持短句，changes 无明确变化时为 []。不附摘要、事件、伏笔、实体清单或解释文字。
