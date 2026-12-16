---
name: chapter_video_first_frame_video_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"first_frame_video_prompt","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"首帧串联片段目标","kind":"goal","enabled":true} -->
为当前首帧链片段写出完整视频提示词，从指定输入画面或已完成前段尾态自然推进，保持连续动作和人物关系。

<!-- a4n:region {"id":"method","title":"串联动作方法","kind":"method","enabled":true} -->
先复核起点中的姿态、手中物、空间锚点、视线与光源，再设计动作桥、主要表演、听者反应和稳定尾态。将人物目标与受阻后的情绪变化落实到少量关键微动作。按锁定时长控制密度，不把后续剧情提前压入当前段。镜头分镜使用目标语言的镜头编号，主提示词完整，motion_prompt 只补运镜与表演。

<!-- a4n:region {"id":"reference","title":"起步画面与串联来源","kind":"reference","enabled":true} -->
起点和终点以 constraints.input_frame_usage 和实际 input_frames 为准。首段与后续段的可用来源可能不同，不把初始首帧误用为所有后续片段起点，不假设未来视频或不存在的尾帧。只使用 reference_slots 中真实标签；缺乏图片的对象用已有文字资料保持一致，不编造绑定。

<!-- a4n:region {"id":"output","title":"串联提示词输出","kind":"output","enabled":true} -->
按当前 shots 定义只返回一项，使用指定语言、章节顺序及密度。短台词保留原文语言，dialogue_cues 给出说话动作和具体听者反应。主提示词保留必要前因、风格、连续性与尾态，避免字幕和背景音乐。应用维护身份、时长和绑定，不输出内部流程或其他片段。
