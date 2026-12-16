---
name: outline
---
<!-- a4n:definition {"schema_version":1,"task":"outline","stage":"chapters","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","task","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
为当前指定范围生成章节计划。每章应有可执行的剧情目标、人物行动和局面变化，使后续写作者能够据此展开场景。

<!-- a4n:region {"id":"method","title":"章节组织方法","kind":"method","enabled":true} -->
1. 先确定本范围的起点状态、分部目标和必须承接的悬念。已有正式章纲属于已确定计划，不重复生成。
2. 为每章选择一个主要推进目标，以阻碍、选择、行动和后果连接各章。转折应改变人物的下一步行动，避免只写“冲突升级”或“关系加深”。
3. 让关键场景承担推进、揭示或情感变化的作用。安排伏笔时说明可被看见的线索；回收须有已埋设内容及成立的因果。
4. 检查角色的信息、持有物、关系与时间变化能否由上一章到达。阶段结尾留下当前任务需要的后续空间，不擅自收束整部作品。

<!-- a4n:region {"id":"reference","title":"资料与范围","kind":"reference","enabled":true} -->
formal_materials 描述当前正式事实；蓝图人物和关系描述长期规划。blueprint_available=false 时，使用已提供的项目资料规划，不假称存在完整蓝图。active_part_outline 存在时服务于该分部目标；不存在时仍按当前范围推进。beat_sheet 存在时把节拍落实到允许的内容字段。

<!-- a4n:region {"id":"task","title":"本次优化要求","kind":"task","enabled":true} -->
{% if optimization_direction is defined and optimization_direction %}{{ optimization_direction }}{% else %}按本次任务指定的章节范围与当前正式资料完成规划。{% endif %}

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前输出定义返回章节内容。默认结构使用 chapters；数量与 wait_to_generate.num_chapters 一致，顺序对应指定章节范围。标题须具体，summary 写清 100 到 200 字的事件、转折和结果。若使用 pacing_score 或 word_count_target，保持数字类型。编号、归属和版本由应用维护，不另加章节编号或未声明字段。
