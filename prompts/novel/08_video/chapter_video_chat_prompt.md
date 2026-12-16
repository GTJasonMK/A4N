---
name: chapter_video_chat_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"chat_video_prompt","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"可复制视频提示词目标","kind":"goal","enabled":true} -->
为当前片段生成可以直接复制到外部 Chat 视频模型的完整自然语言提示词，明确主体、参考图用途、动作、风格和连续性。

<!-- a4n:region {"id":"method","title":"镜头与表演方法","kind":"method","enabled":true} -->
以一个清晰导演目标组织本段，按目标语言的镜头编号写出景别、机位、动作方向、姿态、视线、手部、道具和反应。时长仅判断动作容量，不写精确秒表。开头承接实际可见起点，经过动作桥或关系转折，最后停在可续接状态。保留原文短台词及语言，明确听者位置与具体反应，不把对白改成字幕任务。
保留风格模板的中文名称和关键英文专名，把光线、色彩、材质、镜头与停顿服务于同一情绪弧。压缩冗长前情，将篇幅用于当前可拍的表演，不预告未来片段。

<!-- a4n:region {"id":"reference","title":"图片与当前状态","kind":"reference","enabled":true} -->
按 constraints 给出的实际上传顺序说明图片用途，没有图片时使用文字起点或上一段尾态，不编造编号。material_coverage 只表示需要一致的对象，不是绑定结果。input_frame_usage 决定实际首尾来源；不要在自然语言正文写字段名、内部编号、上传状态或接口流程。

<!-- a4n:region {"id":"output","title":"可复制提示词输出","kind":"output","enabled":true} -->
按当前 shots 定义恰好返回一个 chat_prompt 及允许的附属内容，遵守语言、章节顺序和密度。限制项明确不要配背景音乐，并避免字幕、水印、变形、空间跳变及过快镜头。应用补齐结构化身份与审计数据，不输出 API 参数或其他片段。
