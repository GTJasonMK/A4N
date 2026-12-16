---
name: manga_page_content
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"page_content","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"当前页剧情目标","kind":"goal","enabled":true} -->
落实 input.page_number 指定页面的全部剧情节拍，到达已确定结束状态，不生成其他页面。

<!-- a4n:region {"id":"method","title":"页面内容方法","kind":"method","enabled":true} -->
从 entry_state 起步，写清本页人物行动、阻力、反应和信息变化，让 summary 与 action 能解释本页结果。保留 required 节拍的必要后果；对白意图只说明需要传达什么，不代替尚未核对的原句。

<!-- a4n:region {"id":"reference","title":"页纲与局部来源","kind":"reference","enabled":true} -->
page_outline 决定目标、节拍和边界，source_context 提供本页原文、事件与对白。相邻页纲仅帮助衔接，不作为新增原文证据，不抢写相邻页任务。

<!-- a4n:region {"id":"output","title":"单页内容输出","kind":"output","enabled":true} -->
按当前定义返回对应整数 page_number、非空 summary 和 action，以及 reaction、dialogue_intent；后两项无内容时为 null，不能省略或用空串代替。页数、来源、节拍和起止状态由应用维护，本阶段不输出视觉意图、画格或绘图提示词。
