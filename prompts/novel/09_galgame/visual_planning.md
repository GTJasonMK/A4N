---
name: galgame_visual_planning
---
<!-- a4n:definition {"schema_version":1,"task":"galgame","stage":"visual_requirements","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"galgame_pipeline_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"视觉资产规划目标","kind":"goal","enabled":true} -->
为每个场景形成背景需求，并挑选少量值得独立呈现的事件 CG，让素材服务演出和关键变化。

<!-- a4n:region {"id":"method","title":"背景与 CG 选择","kind":"method","enabled":true} -->
背景交代稳定空间、时间、天气、光线、气氛与关键可见物，预留角色演出区域。CG 优先选择剧情高潮、关系变化、动作转折或视觉记忆点，不为普通对白逐行制作。需求说明画面作用，不写摄影器材参数或最终生图接口文字。

<!-- a4n:region {"id":"reference","title":"场景、行与来源","kind":"reference","enabled":true} -->
每个场景对应一个背景条目，事件 CG 的 line_index 必须实际存在。只保留相应场景或行已有的来源；source/adapted 至少一项，added 使用空数组，historical 沿用原有引用状态，不补造来源。

<!-- a4n:region {"id":"output","title":"视觉需求输出","kind":"output","enabled":true} -->
按当前定义始终返回 backgrounds 和 event_cgs，没有合适 CG 时后者为 []。importance 使用 normal、high、critical；最终图像 prompt 留给专用模板渲染，不在本阶段生成。
