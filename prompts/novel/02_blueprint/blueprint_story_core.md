---
name: blueprint_story_core
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"story_core","imports":[{"id":"common","prompt_name":"blueprint_stage_system","region_ids":["foundation.goal","foundation.method","foundation.style","foundation.reference","foundation.output","method"]}],"regions":[],"messages":[{"id":"common","role":"system","source":{"kind":"regions","region_ids":["common.foundation.goal","common.foundation.method","common.foundation.style","common.foundation.reference","common.foundation.output","common.method"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","output"]}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"故事核心目标","kind":"goal","enabled":true} -->
把作者意图组织成一条由人物选择、阻力和代价推动的完整故事线。

<!-- a4n:region {"id":"method","title":"本阶段方法","kind":"method","enabled":true} -->
明确主角目标、对抗力量、题材承诺、核心困境与情感变化。梗概用关键行动和后果串起开端、发展、转折与结局，不把主题口号或人物性格词当作剧情。

<!-- a4n:region {"id":"output","title":"本阶段输出","kind":"output","enabled":true} -->
只完成当前阶段输出结构规定的内容，保留明确的不确定性；只返回完整结构化结果，不输出解释或代码块。
