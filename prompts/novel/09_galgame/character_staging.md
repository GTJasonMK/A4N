---
name: galgame_character_staging
---
<!-- a4n:definition {"schema_version":1,"task":"galgame","stage":"character_staging","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"galgame_pipeline_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"舞台标注目标","kind":"goal","enabled":true} -->
为主线和支线每行绑定人物并给出该行结束后的完整权威舞台状态，使演出可连续重放。

<!-- a4n:region {"id":"method","title":"全量状态方法","kind":"method","enabled":true} -->
根据动作、对白和反应确定全体在场人物的表情、姿态、站位、朝向与图层。visible_cast 表示全量状态，不是局部差分；enter 和 focus 只引用本行在场人物，exit 只引用本行已不在场者。用 hold 表示刻意停顿，用 player_knowledge 记录本行实际新增或强化的认知。

<!-- a4n:region {"id":"reference","title":"人物绑定与不可改写内容","kind":"reference","enabled":true} -->
仅使用输入 profile_id，无法可靠绑定时 speaker_profile_id 为 null 并保留姓名。已绑定说话者须在 visible_cast 中。原样保留所有主支线行的 index、origin、beat_ref、line_type、text、source_span_ids 和 branch_id，不能重写台词、改号或丢弃新增内容的空来源。

<!-- a4n:region {"id":"output","title":"完整演出状态输出","kind":"output","enabled":true} -->
按当前定义始终返回主线和支线集合，每行 presentation 使用 galgame_line_presentation_v2，精确遵守表情、位置、朝向和图层枚举。不要重复顶层 expression、pose、position 派生索引，也不新增背景、CG、BGM 或选择支。
