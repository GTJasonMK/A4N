---
name: character_analysis
---
<!-- a4n:definition {"schema_version":1,"task":"character_analysis","stage":"interpretation","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
分析 {{ character_name }} 的行为、动机、声音与变化，角色定位为 {{ character_role | default(value="主要角色") }}。让结论能够解释其在具体情境下的选择。

<!-- a4n:region {"id":"method","title":"人物分析方法","kind":"method","enabled":true} -->
从实际行为和对白归纳稳定倾向，再检查相反证据、情境压力和人物矛盾。连接欲望、恐惧与决策代价；说明当前成长阶段由哪些事件支持。将可观察特征、解释性判断和后续创作建议分开，证据不足时保留不确定性。对白风格分析措辞、句式、对象差异和潜台词，不仅罗列性格形容词。

<!-- a4n:region {"id":"reference","title":"本次角色资料","kind":"reference","enabled":true} -->
{% if character_description %}角色描述：{{ character_description }}{% endif %}
{% if character_appearances %}出场与行为：{{ character_appearances }}{% endif %}
{% if story_context %}故事背景：{{ story_context }}{% endif %}

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前任务要求组织性格、行为模式、成长弧、对白风格及可开发方向。每个主要判断给出材料中的行为依据，不虚构经历、对白或已经发生的未来转变。
