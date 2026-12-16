---
name: character_sync_behavior_records
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"behaviors","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"character_sync_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"行为记录目标","kind":"goal","enabled":true} -->
记录指定人物推动剧情、暴露性格、改变关系或影响目标的关键行为，供独立阶段复核人格倾向。

<!-- a4n:region {"id":"method","title":"行为整理方法","kind":"method","enabled":true} -->
描述人物在具体压力下采取的行动及可见结果，保留能区分选择的情境。区分实际行为、主观意图和他人评价；不把重复动作当作多份独立证据，不在本阶段判断符合哪种隐性属性。

<!-- a4n:region {"id":"reference","title":"原文锚点","kind":"reference","enabled":true} -->
original_text_anchor_id 只能选择对应章节正文 ⟦id⟧ 的一个十进制正整数，不复制原文或补造来源。相关人物必须来自实际材料。

<!-- a4n:region {"id":"output","title":"行为输出","kind":"output","enabled":true} -->
按当前 behaviors 定义返回；没有实质影响时 impact_analysis 为 ""，没有相关人物时 related_characters 为 []。不输出 classification_results、original_text、属性变化或状态快照。
