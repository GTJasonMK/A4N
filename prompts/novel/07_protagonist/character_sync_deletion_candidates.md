---
name: character_sync_deletion_candidates
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"deletion_candidates","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"character_sync_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"失效属性识别","kind":"goal","enabled":true} -->
识别已有属性被正文明确否定或已经失效的证据，形成删除保护候选，不直接删除属性。

<!-- a4n:region {"id":"method","title":"失效判断方法","kind":"method","enabled":true} -->
比较同步前状态、证据事件和原文，说明旧属性为何不再成立。未被提及、资料缺失、暂时例外、传闻和回忆都不等于失效。只处理确实存在的顶层属性，变化和删除保护分别交给所属阶段。

<!-- a4n:region {"id":"reference","title":"属性身份与来源","kind":"reference","enabled":true} -->
category 使用 explicit、implicit 或 social；key 使用对应分类下的已有顶层键。evidence_anchor_id 从对应章节 ⟦id⟧ 选择一个十进制正整数，不加引号或使用点路径。

<!-- a4n:region {"id":"output","title":"保护候选输出","kind":"output","enabled":true} -->
按当前 deletion_candidates 定义返回，缺少明确失效证据时为 []。候选是待处理标记，不能声称属性已经删除，不输出最终档案或其他同步阶段内容。
