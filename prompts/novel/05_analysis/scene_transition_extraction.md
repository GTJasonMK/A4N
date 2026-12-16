---
name: scene_transition_extraction
---
<!-- a4n:definition {"schema_version":1,"task":"scene_profiles","stage":"transitions","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"scene_profile_sync_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
整理本章有证据的场景转移，区分人物实际移动和叙事视点切换，保持空间连续性。

<!-- a4n:region {"id":"method","title":"转场判断方法","kind":"method","enabled":true} -->
对照 scenes 与 occurrences 判断起点、终点、路线、参与者和可知的时间或距离。进入、离开、旅行、追逐、传送、暗道和切镜采用不同语义。cutaway 只表示视点切换，不能据此改变人物位置。仅有离开而没有明确目的地时，在出场结束状态保留信息，不生成目标未知的转场。

<!-- a4n:region {"id":"reference","title":"可用场景与证据","kind":"reference","enabled":true} -->
to_scene_ref 必须来自输入 scenes；开头起点不明时 from_scene_ref 可为 null。occurrence_ref 只能引用输入出场，不明确时为 null。人物、物体和 source_anchor_ids 均从本次允许集合选择，来源输出十进制正整数，不推算不存在的路线或耗时。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前 transitions 定义和枚举返回结果。默认 movement_type 使用 enter、leave、travel、chase、teleport、hidden_passage、cutaway。没有明确转场时返回 []，不附解释或其他阶段字段。
