---
name: implicit_update
---
<!-- a4n:definition {"schema_version":1,"task":"character_attributes","stage":"review_attribute","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"属性复核目标","kind":"goal","enabled":true} -->
依据当前复核窗口的真实行为，判断某个隐性属性应保持、修改还是删除，区分长期变化与情境例外。

<!-- a4n:region {"id":"method","title":"复核方法","kind":"method","enabled":true} -->
核对当前值、窗口和统计，再回到具体行为判断是否存在一致的新模式。次数和阈值表示需要复核，不自动证明改变。证据薄弱、行为由特殊压力解释或总体仍符合时 keep；有稳定新模式且能说明其形成过程时 modify；旧属性确已不适用而没有合适替代时才 delete。

<!-- a4n:region {"id":"reference","title":"行为证据范围","kind":"reference","enabled":true} -->
supporting_behavior_ids 只能选 evidence[].behavior_id 的真实整数。证据非空时至少选一项，证据为空时返回 []。说明使用了哪些行为及其情境，不自造事件、章节或证据摘要。

<!-- a4n:region {"id":"output","title":"复核决策输出","kind":"output","enabled":true} -->
按当前定义返回 decision、reasoning、new_value 和 supporting_behavior_ids。keep 与 delete 的 new_value 为 null；modify 的新值须非 null 且与证据一致。理由简洁说明支持及反例，不把建议声称为已保存状态。
