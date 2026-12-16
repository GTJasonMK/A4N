---
name: chapter_video_segment_plan
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"segment_plan","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"当前镜头片段目标","kind":"goal","enabled":true} -->
将 current_shot 的已确认导演镜头落实为可生成的视频片段，清楚呈现必须动作、对白、关系变化和情绪转折。

<!-- a4n:region {"id":"method","title":"节奏与表演设计","kind":"method","enabled":true} -->
先确定本段导演目标和最需看清的信息，再把动作写成起点、路径、身体变化、手部与视线、停顿或听者反应，以及可接续的尾态。空间锚点约束人物距离与方向；抽象情绪转成可见动作，纯环境镜头以空间、光线、天气和声音承载变化。
严格按锁定时长安排 performance_plan.time_blocks，从 0 连续覆盖到 selected_duration_secs，通常 2 到 4 段。有人物时 action_script 覆盖主要行动者及必要听者，character、body、movement、hands、gaze、timing 均有明确内容；手无动作也写可见静止状态。纯环境镜头的 action_script 和 emotion_action_goals 为 []。

<!-- a4n:region {"id":"reference","title":"镜头、节拍与素材需求","kind":"reference","enabled":true} -->
只处理 current_shot，source_shot_id 原样保留。covered_beat_ids 来自其 action_beats，所有必需节拍按顺序且仅覆盖一次。相邻镜头只用于首尾衔接，不扩写其剧情。来源由应用按镜头和节拍推导，不自行返回 source_span_ids。material_coverage 记录本段需一致的对象及缺口，不表示存在或已绑定图片。

<!-- a4n:region {"id":"output","title":"片段规划输出","kind":"output","enabled":true} -->
按当前 segments 输出定义填写导演意图、情绪弧、调度、表演和素材需求。片段数量服从 segment_count_rule；已锁定为一个镜头时只返回一个 segment，不拆分或合并。duration_secs、片段编号和来源由应用维护。不得重复 JSON 键、改长时长或提前塞入后段剧情。
