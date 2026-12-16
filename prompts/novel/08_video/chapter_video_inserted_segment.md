---
name: chapter_video_inserted_segment
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"inserted_segment","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"插入片段目标","kind":"goal","enabled":true} -->
为当前时间线位置生成一个可直接使用的片段草稿，让用户要求在前后项之间成立。

<!-- a4n:region {"id":"method","title":"邻接连续性方法","kind":"method","enabled":true} -->
承接 previous_item 的真实尾态及实际参考，尊重 next_item 的起始状态，不提前完成下一片段动作。写清角色、地点、时间、道具和空间关系的变化过程。没有视觉锚点时仅在明确允许纯文本的条件下使用文字起点。

<!-- a4n:region {"id":"reference","title":"本次插入位置与资料","kind":"reference","enabled":true} -->
使用本次上下文提供的章节摘录、相邻片段、视觉锚点及镜头约束。

<!-- a4n:region {"id":"output","title":"草稿输出","kind":"output","enabled":true} -->
按当前输出定义返回非空标题、摘要、visual_prompt、motion_prompt 和 negative_prompt。使用 payload 指定语言、章节顺序及最低长度；镜头用编号组织，补充动作不重复主提示词分镜与尾态。正文不写内部 ID、上传状态、JSON 片段或接口流程。
