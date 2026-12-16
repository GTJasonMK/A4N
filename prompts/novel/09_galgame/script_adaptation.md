---
name: galgame_script_adaptation
---
<!-- a4n:definition {"schema_version":1,"task":"galgame","stage":"script_lines","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"galgame_pipeline_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"剧本行目标","kind":"goal","enabled":true} -->
把已采用主线和选择支写成可以直接编辑与演出的视觉小说行，保持关键选择、动作、反应和认知结果。

<!-- a4n:region {"id":"method","title":"行级改编方法","kind":"method","enabled":true} -->
依输入节拍数组顺序安排演出，不按字符串 ID 排序。把可见动作写为舞台提示，把对白与独白交给真实说话者，旁白只补必要信息。单行便于阅读，支线写成有动作、反应和结果的多行场景，不以一条摘要旁白代替。

<!-- a4n:region {"id":"reference","title":"计划与原文引用","kind":"reference","enabled":true} -->
beat_ref 精确引用本项目的 source_chapter_id、unit_id 和 beat_id。source/adapted 保留对应节拍真实短来源标记；added 只落实计划允许的新增内容，来源数组为空。historical 只能沿用已有历史节拍，不能新造。每个 branch_id 与分支计划一一对应。

<!-- a4n:region {"id":"output","title":"剧本行输出","kind":"output","enabled":true} -->
按当前定义始终返回 scene_lines 与 branch_scene_lines，无支线时后者为 []。index 从 1 递增，line_type 使用本次枚举；dialogue/monologue 填写 speaker_name，narration/stage_direction 使用空字符串。保留身份和来源，不输出人物 profile ID、表情、站位、背景或 CG。
