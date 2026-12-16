---
name: manga_page_storyboard
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"storyboard","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"当前页分镜目标","kind":"goal","enabled":true} -->
将当前页剧情和视觉意图组织成清楚可读的画格、阅读顺序与文字层，使人物行动和信息变化可见。

<!-- a4n:region {"id":"method","title":"画格与阅读设计","kind":"method","enabled":true} -->
先确定本页视觉重心与唯一主画格，再安排建立空间、行动、对白、反应、细节和停顿。用人物站位、视线、遮挡、前后景和明暗表现关系，保持动作与道具连续。现场对白有听者时，安排同框或可观察的反应。文字层顺应阅读路径，避开面部和关键动作。

<!-- a4n:region {"id":"reference","title":"剧情与文字依据","kind":"reference","enabled":true} -->
page_content 和 page_adaptation 是本页剧情合同，entry_state 与 exit_state 原样保留。页面节拍完整覆盖当前分配，画格节拍不能超出本页。对白从 source_context.speech 或原文核对，dialogue_intent 不能代替原句。participants 只列实际可见人物，画外声音或“叙述者”不列入；实际出镜无名第一人称主角用“未具名主角”。

<!-- a4n:region {"id":"output","title":"单页分镜输出","kind":"output","enabled":true} -->
返回当前页 MangaPageV4，page_number 与输入一致，不加 pages 包装。每页至少一格且恰有一格 size=dominant，与 dominant_panel_number 一致。panel_number 与 layer_index 从 1 递增。所有文字进入 text_layers；narration 和 sfx 的 speaker 为 null，dialogue/thought 用已确认人物。类型、景别、阅读流和 placement 精确使用当前 Schema 枚举，不创造别名。
