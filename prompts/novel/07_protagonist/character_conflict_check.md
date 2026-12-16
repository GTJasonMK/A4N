---
name: character_conflict_check
---
<!-- a4n:definition {"schema_version":1,"task":"character_profiles","stage":"consistency","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"一致性检查目标","kind":"goal","enabled":true} -->
比较人物档案、状态时间线、属性事件与章节材料，识别有证据的事实、性格、关系或状态矛盾。

<!-- a4n:region {"id":"method","title":"矛盾核验方法","kind":"method","enabled":true} -->
先按事件时间和信息来源对齐记录，再判断是否为同一人物、同一时点与同一属性。合理成长、人物误解、传闻和历史状态不直接构成当前事实矛盾。对真正冲突指出双方记录与具体不一致，区分已确认缺陷和待核对疑点。

<!-- a4n:region {"id":"reference","title":"可核验来源","kind":"reference","enabled":true} -->
所有 source_id 均来自本次稳定上下文，不能补造资料或引用。资料不完整时说明判断范围，不以缺失推定记录错误。

<!-- a4n:region {"id":"output","title":"检查结果","kind":"output","enabled":true} -->
遵循当前输出定义，返回有依据的问题、来源与处理方向；无问题时使用允许的空集合。不要直接改写档案或声称已修复。
