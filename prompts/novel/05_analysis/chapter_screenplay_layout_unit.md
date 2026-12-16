---
name: chapter_screenplay_layout_unit
---
<!-- a4n:definition {"schema_version":1,"task":"shooting_script","stage":"layout_unit","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"叙事单元目标","kind":"goal","enabled":true} -->
细化当前 narrative_unit_index 对应的叙事布局，让戏剧问题、人物目标、阻碍和进出状态能够指导后续改编。

<!-- a4n:region {"id":"method","title":"布局细化方法","kind":"method","enabled":true} -->
将已确认导演单元放回章节骨架，说明本单元发生什么变化、观众需要知道什么、切入和切出应保留什么。转场分别处理动作、声音、知识和强制切点，目标只能指向骨架中的其他单元。只做布局，不在本阶段设计表演、景别、机位、摄影运动或镜头调度。

<!-- a4n:region {"id":"reference","title":"导演锁定与来源","kind":"reference","enabled":true} -->
保持 locked_visual_unit 和稳定骨架的身份及顺序。source_span_ids 从当前导演单元实际提供的正文短标记中选择并去重，覆盖理解本单元动作、状态和对白所需的段落；不复制全章候选或借用其他单元。仅依据导演新增内容时允许空来源数组。

<!-- a4n:region {"id":"output","title":"布局输出要求","kind":"output","enabled":true} -->
按当前 screenplay_layout_unit_detail_v2 输出定义填写。narrative_unit_index 与任务一致，文本明确且非空，participants 和 source_span_ids 为数组。没有转场时 transition_contracts 为 []；转场类型、字段及可空规则以当前 Schema 为准，不附镜头或表演事实。
