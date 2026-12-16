---
name: chapter_video_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"boundary_video_prompt","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"当前片段视频目标","kind":"goal","enabled":true} -->
把当前共享片段转成可直接提交给视频模型的完整提示词，清楚表现一个主要导演目标，从实际起点发展到可续接的稳定尾态。

<!-- a4n:region {"id":"method","title":"连续表演与镜头方法","kind":"method","enabled":true} -->
将 video_intent、emotional_arc 和 performance_plan 转成可见行动、表情、视线、手部、人物距离与停顿。动作写清起点、方向、身体变化和结果；对白保留原文短句及其语言，交代说话者、听者位置和具体反应，不新增台词或要求字幕。
按提供的目标语言与章节顺序组织完整 visual_prompt，镜头分镜用镜头编号表达动作和摄影过程，时长用于判断容量而不写成精确秒表。每段保持一个主要运镜意图，必要时留出建立、动作桥、反应和余韵。motion_prompt 只补动作与运镜，不重复主提示词的分镜、连续性尾态或避免项。

<!-- a4n:region {"id":"reference","title":"首尾状态与真实参考","kind":"reference","enabled":true} -->
input_frames 提供本段实际可用起止画面，按 input_frame_usage 使用；previous_completed_shot 只提供已完成前段尾态，不假设未来片段。reference_slots 是唯一图片标签依据，material_coverage 是文字一致性需求。风格模板、角色身份、道具、空间主轴和主光方向保持明确，素材和来源 ID 不进入自然语言正文。

<!-- a4n:region {"id":"output","title":"最终视频提示词输出","kind":"output","enabled":true} -->
按当前 shots 定义只返回一个片段。主提示词、补充动作、特有负面项和 dialogue_cues 遵循本次 asset_contract 的章节、语言和密度；没有特有负面项时为空串，没有对白时为空数组。应用补齐编号、时长、画幅、绑定和审计字段。正文只表达画面、动作、声音和限制，遵循不要配背景音乐的要求，不附内部流程或解释。
