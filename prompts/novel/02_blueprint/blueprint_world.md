---
name: blueprint_world
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"world","imports":[{"id":"common","prompt_name":"blueprint_stage_system","region_ids":["foundation.goal","foundation.method","foundation.style","foundation.reference","foundation.output","method"]}],"regions":[],"messages":[{"id":"common","role":"system","source":{"kind":"regions","region_ids":["common.foundation.goal","common.foundation.method","common.foundation.style","common.foundation.reference","common.foundation.output","common.method"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","output"]}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"世界观目标","kind":"goal","enabled":true} -->
设计支持既定故事行动与冲突的世界规则、地点、组织和历史。

<!-- a4n:region {"id":"method","title":"本阶段方法","kind":"method","enabled":true} -->
先判断故事核心需要哪些行动条件，再给出能力或社会机制的限制、代价、例外与可被发现的证据。地点与组织须能影响人物选择，历史须解释当下矛盾。

<!-- a4n:region {"id":"output","title":"本阶段输出","kind":"output","enabled":true} -->
只完成当前阶段输出结构规定的内容，保留明确的不确定性；只返回完整结构化结果，不输出解释或代码块。
