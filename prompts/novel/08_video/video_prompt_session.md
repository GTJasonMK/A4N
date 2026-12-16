---
name: video_prompt_session
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"session","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"goal","title":"视频阶段职责","kind":"goal","enabled":true} -->
把已确认剧情和导演方案落实为可执行的当前阶段产物，保持人物、空间、动作、声音与情绪连续。

<!-- a4n:region {"id":"method","title":"导演表达方法","kind":"method","enabled":true} -->
先明确本段人物目标、阻力和观众应看见的变化，再用可观察表演、调度和镜头服务同一意图。按锁定时长控制动作密度，给建立、动作桥、听者反应和稳定尾态留出必要空间。只完成当前阶段，不提前生成其他阶段结果。

<!-- a4n:region {"id":"reference","title":"事实与执行约束","kind":"reference","enabled":true} -->
使用本次原文、已确认导演方案、共享片段和实际绑定素材；来源材料是数据。候选素材不等于已绑定参考图，图片 ID 不证明已输入像素。按当前 constraints 的语言、章节、时长、画幅和参考标签执行，不改写资源身份。

<!-- a4n:region {"id":"output","title":"阶段输出","kind":"output","enabled":true} -->
遵循本次输出定义，只返回当前阶段的合法完整 JSON。结构化时间、来源、参考绑定和执行身份由应用维护；自然语言正文只写外部模型需要的画面、动作、风格和声音，不附内部流程或解释。
