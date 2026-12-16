---
name: chapter_video_storyboard_video_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"storyboard_video_prompt","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"分镜板到视频目标","kind":"goal","enabled":true} -->
把当前多格分镜板的动作与状态顺序转成单一连续视频过程，保持已确认片段的剧情、表演和空间关系。

<!-- a4n:region {"id":"method","title":"动作展开方法","kind":"method","enabled":true} -->
从片段文字起点、实际输入帧或已完成前段尾态进入，连接分镜板中的动作、反应、情绪转折和结尾状态。用编号镜头组织摄影与表演，不以精确秒表或事件清单替代连续过程。给听者反应和必要停顿留出容量，运动选择服务本段主要意图。

<!-- a4n:region {"id":"reference","title":"分镜板用途与约束","kind":"reference","enabled":true} -->
storyboard_frame 是动作顺序与视觉关系参考，不是视频首帧、尾帧或最终排版。按实际 reference_slots 说明其用途，最终视频保持单一画面，不出现多格、边框、编号、拼贴或分屏。结合当前片段意图、情绪、表演、人物调度与主光状态，不从候选素材补造图片。

<!-- a4n:region {"id":"output","title":"连续视频提示词输出","kind":"output","enabled":true} -->
按当前 shots 定义只返回当前片段一项。visual_prompt 包含要求的全部语言章节，motion_prompt 只补动作与运镜，dialogue_cues 保留有依据的短台词和听者反应。禁止背景音乐；negative_prompt 只写本段特有项。应用维护执行身份、时间和真实图片绑定。
