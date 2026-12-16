---
name: scene_profile_candidates
---
<!-- a4n:definition {"schema_version":1,"task":"scene_profiles","stage":"candidates","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"scene_profile_sync_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
识别本章实际发生行动、进入或停留的场景，形成可供写作及视觉连续性使用的档案候选。

<!-- a4n:region {"id":"method","title":"地点识别方法","kind":"method","enabled":true} -->
将地点名称、别名、范围、入口、空间布局、外观和规则对应到正文。先核对是否为已有地点，再建立新的 scene_ref；具体房间、整栋建筑和连接路径保持层级清楚。每个候选必须有本章实际出场依据，后续能产生出场记录。仅被提及、设想或回忆中的地点不能据此建立实际出场候选。

<!-- a4n:region {"id":"reference","title":"身份与证据","kind":"reference","enabled":true} -->
scene_profile_id 与 parent_scene_id 仅引用 existing_scene_profiles 的真实 ID，新场景或无父场景时为 null。evidence_anchor_ids 从 chapter.content 的 ⟦id⟧ 中选择，去掉符号后输出十进制正整数，不能加引号或补造。人物、物体和心理状态不作为场景。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前 scenes 定义填写有证据的地点内容。默认类型使用 room、building、street、city、wilderness、route、landmark、other；通道、楼梯和道路属于 route。仅输出本阶段候选，章节范围、种子和出场由应用及后续阶段维护。没有有效场景时返回空数组。
