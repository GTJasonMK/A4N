---
name: scene_occurrence_extraction
---
<!-- a4n:definition {"schema_version":1,"task":"scene_profiles","stage":"occurrences","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"scene_profile_sync_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
记录本章各场景实际出场的顺序、发生的行动及进入和结束状态，覆盖全部输入场景。

<!-- a4n:region {"id":"method","title":"出场整理方法","kind":"method","enabled":true} -->
沿正文顺序为每次场景出场建立 occurrence_ref；同一地点返回后再次出场可以另记一项。简洁说明事件、人物和物体的作用、光线天气与氛围。区分进入状态和离开状态，缺少明确离开动作时不推测目的地。timeline_position 使用正文中的时间描述或 null，序号由应用按数组位置维护。

<!-- a4n:region {"id":"reference","title":"覆盖与引用","kind":"reference","enabled":true} -->
scene_ref 只取自 scenes，每个输入 scene_ref 至少对应一条出场记录。人物和物体 ID 分别选自 available_characters 与 available_object_profiles。source_anchor_ids 原样选择本次正文 ⟦id⟧ 的十进制正整数，不新增身份或锚点。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前 occurrences 定义返回结果，明确包含 entry_state 和 exit_state 两个对象；未知状态为 {}，不能省略或用 null 替代。保留非空来源及引用对象的具体 role；无人物、物体或事件的数组为 []。不输出其他阶段内容。
