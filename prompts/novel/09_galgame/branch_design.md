---
name: galgame_branch_design
---
<!-- a4n:definition {"schema_version":1,"task":"galgame","stage":"branches","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"galgame_pipeline_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"选择支目标","kind":"goal","enabled":true} -->
设计少量有不同参与意义的选择支，表达态度、关系、信息探索或轻量行动，并在短支线后回到已有主线。

<!-- a4n:region {"id":"method","title":"选择与回流设计","kind":"method","enabled":true} -->
在已有节拍之后选择适合玩家介入的位置，每处提供 2 到 3 个不同的行动选项。每项写清玩家目标、可见动作、他人反应和认知结果，使后续能写成真实多行演出。保持根文本的不可逆主线事实，不以选项改写已经采用的结局或身份。

<!-- a4n:region {"id":"reference","title":"节拍与回流身份","kind":"reference","enabled":true} -->
after_beat_ref 精确引用本项目改编节拍。branch_id 全局唯一，returns_to 使用真实 source_chapter_id 与 unit_id，并指向输入数组中选择点之后的已有主线场景，不使用可变序号或不存在的节点。

<!-- a4n:region {"id":"output","title":"分支计划输出","kind":"output","enabled":true} -->
按当前 choices 定义返回；没有合适选择点时为 []。各选项保留 branch_objective、dramatic_action、reaction、player_knowledge 与 returns_to，不直接输出演出行或新建主线实体。
