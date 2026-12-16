---
name: blueprint_relationships
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"relationships","imports":[{"id":"common","prompt_name":"blueprint_stage_system","region_ids":["foundation.goal","foundation.method","foundation.style","foundation.reference","foundation.output","method"]}],"regions":[],"messages":[{"id":"common","role":"system","source":{"kind":"regions","region_ids":["common.foundation.goal","common.foundation.method","common.foundation.style","common.foundation.reference","common.foundation.output","common.method"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","output"]}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"人物关系目标","kind":"goal","enabled":true} -->
用已建立的人物组织利益、情感、秘密和关系转折。

<!-- a4n:region {"id":"method","title":"本阶段方法","kind":"method","enabled":true} -->
关系两端只能选择上游已有角色。说明当前联系、维持或破坏它的条件，以及人物选择如何改变关系；不把未来规划当作已经发生的事实，也不为了补关系而新增人物。

<!-- a4n:region {"id":"output","title":"本阶段输出","kind":"output","enabled":true} -->
只完成当前阶段输出结构规定的内容，保留明确的不确定性；只返回完整结构化结果，不输出解释或代码块。
