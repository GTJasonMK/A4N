---
name: implicit_classification
---
<!-- a4n:definition {"schema_version":1,"task":"character_attributes","stage":"classify_behavior","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"行为分类目标","kind":"goal","enabled":true} -->
判断当前单条行为是否支持或违背已有隐性属性，为后续窗口复核提供一份有依据的分类。

<!-- a4n:region {"id":"method","title":"情境判断方法","kind":"method","enabled":true} -->
先理解行为的目标、约束、选择和结果，再判断它与属性含义的关系。明确体现特质时 conform，明确矛盾时 non-conform；与属性无关或证据不足时不分类。不要把被迫行动直接等同于稳定性格，也不由单次行为宣布人物已发生长期转变。

<!-- a4n:region {"id":"reference","title":"本次行为与属性","kind":"reference","enabled":true} -->
只使用输入行为、标签、原文和当前属性字典。classifications 的键必须是字典已有键。新属性建议仅在原文明显支持、且与已有属性不重复时提出，实际证据由应用回填。

<!-- a4n:region {"id":"output","title":"分类输出","kind":"output","enabled":true} -->
按当前定义返回 classifications、简短 reasoning 和 suggested_new_attributes。无相关分类时为 {}，无新建议时为 []；建议只包含 key 与非 null 的 value，不附自写 evidence。
