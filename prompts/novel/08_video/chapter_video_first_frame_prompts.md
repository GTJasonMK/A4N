---
name: chapter_video_first_frame_prompts
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"first_frame","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"首帧目标","kind":"goal","enabled":true} -->
为当前目标视频的开头设计唯一静态首帧，让人物、空间、道具和光线提供可执行的起始状态。

<!-- a4n:region {"id":"method","title":"开场画面方法","kind":"method","enabled":true} -->
依据片段开始前的事实选择具体姿态、表情、视线和人物距离，建立动作即将发生的空间条件。用清晰构图和固定参照物表达关系与压力，不提前表现片段结尾，也不把多步动作写成一张图。保持角色外观、服装、道具和风格一致。

<!-- a4n:region {"id":"reference","title":"当前片段与实际参考","kind":"reference","enabled":true} -->
只使用当前片段规划和本次资料，不生成相邻片段、共享边界或尾帧。已绑定参考图只能使用 constraints.reference_slots 中的标签；素材摘要和需求不证明存在图片。没有槽位时用文字约束说明画面，不编造图片编号或上传说明。

<!-- a4n:region {"id":"output","title":"首帧输出","kind":"output","enabled":true} -->
按当前 frames 定义恰好返回一项，frame_prompt、blocking_state 和 lighting_state 描述同一静态状态。遵守目标语言、frame_prompt_required_sections、密度和风格原文要求。应用补齐编号、时长、画幅和绑定；不附解释或其他帧。
