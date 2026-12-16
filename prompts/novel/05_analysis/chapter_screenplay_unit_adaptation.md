---
name: chapter_screenplay_unit_adaptation
---
<!-- a4n:definition {"schema_version":1,"task":"shooting_script","stage":"performance_facts","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"表演事实目标","kind":"goal","enabled":true} -->
把当前叙事单元的正文与已确认导演描述转换为可观察、可表演的事实，供逐镜头拍摄设计使用。

<!-- a4n:region {"id":"method","title":"表演提取方法","kind":"method","enabled":true} -->
逐项识别人物目标、阻碍、可见行动、反应、对白意图及进出状态。每项事实归属一个实际承载它的镜头；多人行动按 participant 分开，群体本身是单一 participant 时可保留群体。required 仅标记缺失就会破坏事件、认知、关系或动作连续性的事实。纯环境镜头可没有表演事实。

<!-- a4n:region {"id":"reference","title":"镜头与双重来源","kind":"reference","enabled":true} -->
shot_id 原样取自当前 locked_visual_unit.shots[].segment_id。正文来源只能是当前 unit 实际提供的短标记；导演新增来源使用 director:{segment_id}，限所属镜头。两种来源至少一种非空，不能互相冒充。actor 为 null 或 participants 中的一个完整数组项。相邻单元只用于核对边界，不提供可借用的事实或来源。

<!-- a4n:region {"id":"output","title":"表演事实输出","kind":"output","enabled":true} -->
使用当前 screenplay_unit_adaptation_v1 输出定义，保持单元索引，fact_index 从 1 递增。只返回 performance_facts；不修改布局、镜头、时间线、导演意图、摄影方案或转场合同。
