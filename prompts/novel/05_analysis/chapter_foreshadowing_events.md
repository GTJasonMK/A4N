---
name: chapter_foreshadowing_events
---
<!-- a4n:definition {"schema_version":1,"task":"chapter_analysis","stage":"foreshadowing_events","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"chapter_analysis_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
从本次事实候选筛选关键事件和伏笔进展，维护既有伏笔的稳定身份，不重新抽取正文事实。

<!-- a4n:region {"id":"method","title":"筛选与状态判断","kind":"method","enabled":true} -->
1. 选择会改变行动、关系、信息或后续期待的事件，保留候选中的真实来源。
2. 新线索进入 planted；与已有伏笔是同一事实时复用其 ID，不因改写描述再次新建。新候选不能直接成为已回收旧伏笔。
3. 只有候选明确证明旧伏笔兑现时进入 resolved。部分揭示使用 partially_revealed，正文明确否定才可 abandoned；没有提到、信息缺失、传闻或猜测都不足以回收或放弃。
4. 重新分析时重新核验本章曾认定的回收，不把旧结果当作新证据。同一已有 ID 在本章最多记录一次最终进展。

<!-- a4n:region {"id":"reference","title":"可用候选与引用","kind":"reference","enabled":true} -->
只能使用 facts.event_candidates、facts.foreshadowing_candidates 和 pending_foreshadowing。本阶段没有额外正文来源。既有 ID 原样取自 pending_foreshadowing；来源短标记原样取自对应候选，不能补造、跨候选拼接不支持的事实或复制自由原文。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
使用当前输出定义记录 planted、resolved、progressed、tensions 和 key_events。新伏笔 ID 为 null，已有 ID 保持原字符串；状态、事件类别和重要性采用本次允许的枚举。没有结果的集合返回 []，不附其他阶段内容或解释。
