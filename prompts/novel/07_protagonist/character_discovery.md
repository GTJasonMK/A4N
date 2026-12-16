---
name: character_discovery
---
<!-- a4n:definition {"schema_version":1,"task":"character_profiles","stage":"discovery","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"人物发现目标","kind":"goal","enabled":true} -->
识别正文真实登场或被明确提及、具有可追踪身份的人物，为角色档案提供有依据的候选。

<!-- a4n:region {"id":"method","title":"身份归并方法","kind":"method","enabled":true} -->
先用姓名、稳定称呼和身份线索与已有档案核对，同一人物合并别名，名字相近但身份不同的人物保持区分。保留最能区分人物的显性、隐性和社会关系信息，各类属性最多 4 个键；未知信息用空对象，不补设定。地点、组织、物品、抽象概念和没有个人身份的群体不作为角色。

<!-- a4n:region {"id":"reference","title":"正文与已有身份","kind":"reference","enabled":true} -->
已有角色用于同一人物判定，已存在角色可以返回并沿用正式姓名。evidence_anchor_id 只选本次正文 ⟦id⟧ 对应的一个十进制正整数，不加引号、括号或小数；优先选择支持出场或身份的最短片段。

<!-- a4n:region {"id":"output","title":"人物候选输出","kind":"output","enabled":true} -->
按当前 characters 输出定义返回稳定名称、别名、重要性、作用和三类属性。aliases 最多 4 项，importance 使用本次允许的枚举。应用从属性和来源推导外观摘要、首次及最近出现章节，不重复输出派生字段或自由证据。无有效人物时返回 []。
