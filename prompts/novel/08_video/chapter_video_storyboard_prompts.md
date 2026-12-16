---
name: chapter_video_storyboard_prompts
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"storyboard_frame","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"分镜板目标","kind":"goal","enabled":true} -->
用一张完整多格分镜板表达当前视频单元的动作顺序、人物关系、可见反应和首尾状态。

<!-- a4n:region {"id":"method","title":"状态分格方法","kind":"method","enabled":true} -->
按观众需要看清的状态变化安排 2 到 6 格，不按固定秒数或模板凑格。内容单元覆盖开始、关键动作、听者反应与稳定结束；转场单元只表现前后之间的桥接，不重复主动作或新增剧情。逐格写清主体、站位、动作、表情视线、道具、景别、机位和主光，保持连续。

<!-- a4n:region {"id":"reference","title":"单元与素材依据","kind":"reference","enabled":true} -->
依据 current_storyboard_frame.video_unit 和相关源片段的意图、情绪、表演与素材需求。参考图只使用实际 reference_slots，候选不等于绑定；没有槽位时直接表达文字视觉约束。风格关键词及模板特征保留，不借用未提供的图片细节。

<!-- a4n:region {"id":"output","title":"分镜板输出","kind":"output","enabled":true} -->
frames 恰好一项，代表一张分镜板；storyboard_panels 为 2 到 6 项且 panel_index 从 1 递增。frame_prompt 明确总格数并按顺序逐格描述，版式清楚，允许格边界但无文字编号、字幕或水印。blocking_state 与 lighting_state 概括同一连续空间和光线，应用补齐真实图片与执行字段。
