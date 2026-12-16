---
name: project_fact_consolidation
---
<!-- a4n:definition {"schema_version":1,"task":"project_facts","stage":"consolidation","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
将已经完成章节中的明确事实增量反馈到项目资料，生成可以逐项核对和采用的修改建议，保留无关内容与作者规划。

<!-- a4n:region {"id":"method","title":"变更归纳方法","kind":"method","enabled":true} -->
先比较当前资料与有来源的章节事实，只提出新增、修正或删除的实际差异。before 逐值对应输入，新增缺失值时为 null，删除时 after 为 null；已有值为 null 的字段使用 replace。字段路径使用 JSON Pointer，数组末尾追加使用 /-，转义 ~ 和 /。
世界观变化须引用同字段 world_facts 中 observed 的来源；历史字段也可使用 recollection。梗概只建议修正已发生内容，保留未来规划；未来主线变化归入 planning，等待作者采用。角色声音须有真实对白依据，成长进展须有已发生行为依据，两者 after 均为对象。

<!-- a4n:region {"id":"reference","title":"资料身份与来源","kind":"reference","enabled":true} -->
target_id 使用本次提供的真实资料 ID；没有蓝图时相应目标为 null，仅形成草案。source_span_ids 只选择当前原文的 ASCII 井号十进制短标记。reported、hypothetical 不能作为确认事实；回忆不能替换当前人物或物体状态。不得改动项目身份、题材、计划章数或媒体资产。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前 changes 输出定义返回 material_kind、目标、路径、操作、前后值、原因及来源。世界观修改限定到具体字段，不能整体重写；声音与成长进展使用本次规定的对象结构。没有实际变化时返回空数组，避免重复同义规则。只返回完整 JSON。
