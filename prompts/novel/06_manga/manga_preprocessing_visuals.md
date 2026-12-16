---
name: manga_preprocessing_visuals
---
<!-- a4n:definition {"schema_version":1,"task":"manga_preprocessing","stage":"visuals","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"视觉事实目标","kind":"goal","enabled":true} -->
整理本章场景与关键道具的视觉事实，为后续改编保持空间、外观与状态一致提供依据。

<!-- a4n:region {"id":"method","title":"视觉资料整理","kind":"method","enabled":true} -->
场景描述原文支持的位置关系、入口、视线、前后景和光线。道具保留辨识特征、状态、首次事件及叙事作用；只记录影响剧情或连续性的物品，不把地点、人物、组织或能力当作道具。未知天气为 null，其他未说明的事实明确标为未说明。

<!-- a4n:region {"id":"reference","title":"事件与正文来源","kind":"reference","enabled":true} -->
场景 source_event_ids 与物品首次事件仅引用已校验 facts，source_span_ids 仅引用当前正文短标记。不得重建事件索引、补造场景事实或引入新剧情。

<!-- a4n:region {"id":"output","title":"视觉资料输出","kind":"output","enabled":true} -->
按当前 output_schema 只返回 visual_anchors 和 items。保持规定的类型、可空值和来源，没有关键道具时返回空数组。不决定页数、节拍、分镜或绘图提示词。
