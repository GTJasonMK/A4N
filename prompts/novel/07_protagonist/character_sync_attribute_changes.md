---
name: character_sync_attribute_changes
---
<!-- a4n:definition {"schema_version":1,"task":"character_sync","stage":"attribute_changes","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"character_sync_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"属性变化目标","kind":"goal","enabled":true} -->
比较同步前状态和本次证据，记录指定人物真正新增或改变的属性事件。

<!-- a4n:region {"id":"method","title":"变化判断方法","kind":"method","enabled":true} -->
先定位对应属性的原状，再判断事件是否已完成并改变当前值。observed 用于叙述确认或实际发生；inferred 仅用于依据行为归纳的 implicit 特征。explicit 和 social 需要实际事实，角色宣称只证明说过这句话。reported、hypothetical、recollection 不覆盖当前属性。已有且本章未变的内容不重复输出。

<!-- a4n:region {"id":"reference","title":"候选与证据","kind":"reference","enabled":true} -->
使用 previous_steps.character_sync_evidence_events.events、同步前状态和本次正文。evidence_anchor_id 选对应章节 ⟦id⟧ 的单个十进制正整数。category 为 explicit、implicit、social，key 为分类内顶层属性键；不能用点路径或内部存储字段代替分类。

<!-- a4n:region {"id":"output","title":"变化事件输出","kind":"output","enabled":true} -->
按当前 attribute_changes 定义输出并保留 assertion。旧值和最终状态由系统折叠事件链推导，本阶段不输出 old_value、updated_attributes、current_state、删除操作或其他阶段内容。
