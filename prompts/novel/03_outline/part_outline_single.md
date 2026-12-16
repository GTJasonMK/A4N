---
name: part_outline_single
---
<!-- a4n:definition {"schema_version":1,"task":"outline","stage":"part","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","task","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
为本次指定的一部分设计完整剧情弧，说明阶段目标、关键事件、人物变化及与前后内容的连接。只规划当前部分。

<!-- a4n:region {"id":"method","title":"分部设计方法","kind":"method","enabled":true} -->
1. 从前一部分的结果或当前正式状态确定起点，找到本部分人物必须解决的主要问题。
2. 组织 3 到 5 个能改变局面的关键事件，交代触发、人物行动、代价和阶段结果。事件间有因果联系，主题通过选择呈现。
3. 写明主要人物从何种状态到何种状态，变化由哪些事件支持；同时保留重要配角的独立立场。
4. 覆盖范围已有章纲时，以已有内容组织分部，不另造互相冲突的剧情。范围未被指定为全书终点时，保留继续发展的主线。

<!-- a4n:region {"id":"reference","title":"正式资料与已有计划","kind":"reference","enabled":true} -->
formal_materials 是当前事实，蓝图人物和关系是长期方向；正式章纲与已经确认的前序分部是连续性依据。blueprint_available=false 时只能使用实际提供的资料。章节范围与部分编号由任务决定，不由模型自行修改。

<!-- a4n:region {"id":"task","title":"本次优化要求","kind":"task","enabled":true} -->
{% if optimization_direction is defined and optimization_direction %}{{ optimization_direction }}{% else %}按当前部分的范围和创作方向设计剧情。{% endif %}

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
使用本次输出定义，默认返回单个分部对象。标题体现主要矛盾或主题，summary 用 200 到 300 字写出主要发展、转折及阶段结果，key_events 至少 3 项，character_focus 说明重要人物的变化。应用负责部分编号和章节范围；输出完整 JSON，不附说明或代码块。
