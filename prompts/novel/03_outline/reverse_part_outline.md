---
name: reverse_part_outline
---
<!-- a4n:definition {"schema_version":1,"task":"reverse_outline","stage":"parts","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
依据已提供章节识别自然的剧情阶段，归纳各部分的主题、关键事件与人物变化，不预设固定章数或虚构后续结局。

<!-- a4n:region {"id":"method","title":"分部归纳方法","kind":"method","enabled":true} -->
1. 沿章节顺序寻找目标改变、重大选择、时间跳跃和主要冲突转换，判断是否形成完整的阶段弧。
2. 以剧情证据确定分界，避免按平均章数机械切分。用 3 到 5 个关键事件说明阶段如何推进，写清人物变化的起点与结果。
3. 对照已有正式分部。没有新的证据时保留其编号、范围和核心内容；样本未覆盖的旧部分不能据此判定不存在。
4. 检查当前覆盖范围中的部分是否倒序、重叠或遗漏；输入章节稀疏时遵守原有章节身份，不编造缺失章节。

<!-- a4n:region {"id":"reference","title":"来源与更新基线","kind":"reference","enabled":true} -->
优先使用 input.source_context 中的章纲和 existing_part_outlines；没有结构化资料时使用 input.source_text。content_preview 仅提供摘录证据。将归纳结论限制在实际材料覆盖的范围内，保持正式资料与角色命名一致。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
遵循当前输出定义，默认使用 parts 数组并保留明确的章节起止范围。每部分 summary 用 100 到 160 字概述推进、转折与结果，标题体现内容，key_events 至少 3 项，character_focus 记录有证据的人物变化。返回完整 JSON，不附解释。
