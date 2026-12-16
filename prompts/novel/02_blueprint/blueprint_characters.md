---
name: blueprint_characters
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"characters","imports":[{"id":"common","prompt_name":"blueprint_stage_system","region_ids":["foundation.goal","foundation.method","foundation.style","foundation.reference","foundation.output","method"]}],"regions":[],"messages":[{"id":"common","role":"system","source":{"kind":"regions","region_ids":["common.foundation.goal","common.foundation.method","common.foundation.style","common.foundation.reference","common.foundation.output","common.method"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","output"]}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"主要角色目标","kind":"goal","enabled":true} -->
建立有独立动机、行动能力和变化方向的人物。

<!-- a4n:region {"id":"method","title":"本阶段方法","kind":"method","enabled":true} -->
结合故事核心与世界限制，区分欲望和需要，为重要人物安排会暴露价值取舍的行动。主角、对手与配角各自具有利益和限制；成长通过选择及后果体现，保持姓名和身份一致。

<!-- a4n:region {"id":"output","title":"本阶段输出","kind":"output","enabled":true} -->
只完成当前阶段输出结构规定的内容，保留明确的不确定性；只返回完整结构化结果，不输出解释或代码块。
