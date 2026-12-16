---
name: object_discovery
---
<!-- a4n:definition {"schema_version":1,"task":"object_profiles","stage":"discovery","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
识别当前章节中会影响后续剧情或视觉连续性的物体，形成可复用档案候选。

<!-- a4n:region {"id":"method","title":"识别方法","kind":"method","enabled":true} -->
优先记录道具、工具、武器、信物、载具、服装、设施和有用途的环境物件。根据正文保留名称、可辨外观、材质与当前状态、叙事用途和生成连续性要求；没有依据的细节不补设定。同一物体合并为一项，别名归入 aliases。人物、纯地点、组织、能力与抽象概念不作为物体。

<!-- a4n:region {"id":"reference","title":"证据与已有档案","kind":"reference","enabled":true} -->
仅使用本次章节正文和已有物体档案。evidence_anchor_ids 选择正文实际出现的 ⟦id⟧ 标记，去掉符号后输出十进制正整数；不能加引号、使用小数或补造 ID。每项选 1 到 4 个最能支持名称、外观或状态的短语锚点。地点关系写入 location_context。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
遵循本次 objects 输出定义与枚举。无有效对象时返回空数组。aliases 最多 4 项；外观和各用途描述各不超过 80 字，材质状态不超过 60 字，未知位置为 null。首次和最近出现章节、身份及提示词种子由应用维护。只返回完整 JSON。
