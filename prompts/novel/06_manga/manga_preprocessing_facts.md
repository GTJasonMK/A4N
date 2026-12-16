---
name: manga_preprocessing_facts
---
<!-- a4n:definition {"schema_version":1,"task":"manga_preprocessing","stage":"facts","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"原文事实目标","kind":"goal","enabled":true} -->
为漫画改编建立唯一的原文事件与人物索引，保留后续剧情、空间关系和人物状态所依赖的事实。

<!-- a4n:region {"id":"method","title":"事实整理方法","kind":"method","enabled":true} -->
沿原文识别有因果作用的行动、揭示、反应和状态变化，为每个事件赋予不重复的 event_id；不提前压缩成改编节拍或分页。仅记录本章实际出现的人物，使用稳定姓名；实际出镜且无专名的第一人称主角使用“未具名主角”，纯画外叙述声音不成为角色。

<!-- a4n:region {"id":"reference","title":"证据与人物参考","kind":"reference","enabled":true} -->
正文短来源标记是事件和人物的依据。参考素材只辅助已出场人物的身份和外观，不证明人物本章出现。未知外观、年龄、性格明确记录原文未说明，不根据题材或职业补造事实。

<!-- a4n:region {"id":"output","title":"事实索引输出","kind":"output","enabled":true} -->
按当前 output_schema 返回 source_events 和 characters，保留实际来源与稳定人物键。默认 role 使用 protagonist、antagonist、supporting、minor、background，gender 使用 male、female、unknown。只输出事实索引，不输出对白、视觉、综合、改编单元、页数或绘图提示词。
