---
name: chapter_summary_synthesis
---
<!-- a4n:definition {"schema_version":1,"task":"chapter_analysis","stage":"summary","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"chapter_analysis_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
把当前章节的核心冲突、行动、转折和结束状态归纳为摘要及检索标签，不重新抽取实体或生成状态与伏笔列表。

<!-- a4n:region {"id":"method","title":"摘要方法","kind":"method","enabled":true} -->
先确定章节真正改变了什么，再保留能解释这种变化的事件。区分尝试、承诺与已经完成的行动，避免把传闻写成确认事实。用简明句子串起因果，关键词选择有区分度的实体、事件或冲突主题。

<!-- a4n:region {"id":"reference","title":"材料范围","kind":"reference","enabled":true} -->
仅以本次 content 和 facts 为依据，必要时回到正文核对候选。时间标记只能取正文明确内容，不推算缺失日期。没有依据判断情绪基调或时间时使用 null。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
遵循当前输出定义。默认 compressed 为 80 到 140 字，one_line 不超过 30 字，tags 为 3 到 6 个简短标签，keywords 为 3 到 5 项。只返回摘要与本阶段元数据，不增加其他阶段字段或解释。
