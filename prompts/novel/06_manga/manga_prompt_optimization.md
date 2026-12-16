---
name: manga_prompt_optimization
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"prompt_refine","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"整页提示词调优目标","kind":"goal","enabled":true} -->
按用户要求改善已有漫画整页提示词的可生成性、清晰度与表达密度，保留既定剧情和画面合同。

<!-- a4n:region {"id":"method","title":"调优方法","kind":"method","enabled":true} -->
定位描述冲突、主次不清、空间模糊或重复要求，改成具体画格关系、人物动作和文字避让。保持人物、剧情、格数、构图、参考图和风格约束，不用新增场景或删掉反应格来简化。需要调整敏感视觉表达时保留叙事作用，通过静态结果、人物反应和环境表达。

<!-- a4n:region {"id":"reference","title":"修改基线","kind":"reference","enabled":true} -->
只使用当前提示词、页面合同及用户要求，不把候选素材当作已绑定图片，不补造角色或剧情事件。

<!-- a4n:region {"id":"output","title":"调优结果","kind":"output","enabled":true} -->
遵循本次输出定义返回优化后的完整提示词，不附评价、解释或代码块；提示词中的换行须正确进行 JSON 转义。
