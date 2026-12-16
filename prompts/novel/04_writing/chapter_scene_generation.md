---
name: chapter_scene_generation
---
<!-- a4n:definition {"schema_version":1,"task":"writing","stage":"scene","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"当前场景目标","kind":"goal","enabled":true} -->
为第 {{ chapter_number }} 章《{{ chapter_title }}》撰写第 {{ scene_number }} 个场景，落实场景引导中的人物目标和局面变化。

<!-- a4n:region {"id":"method","title":"场景写作方法","kind":"method","enabled":true} -->
从已有的时间、空间、人物位置和信息状态起笔。用具体行动、反应和有潜台词的对白推进冲突，让环境细节影响动作或感受。变化须由场景内事件支持，结尾到达要求的承接状态；只完成本场景，不提前写下一场。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
只返回有自然段落的场景正文纯文本。保持人物称呼、视点和语言风格一致，不附标题、编号、JSON、Markdown、思考过程或解释。
