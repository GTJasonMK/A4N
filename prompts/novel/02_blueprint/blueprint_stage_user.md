---
name: blueprint_stage_user
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"stage_input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"method","title":"本阶段创作重点","kind":"method","enabled":true} -->
{% if stage_key == "story_core" %}
建立故事定位、主要行动线和吸引读者继续阅读的冲突。梗概交代推动故事的关键选择与代价，保留继续创作空间。
{% elif stage_key == "world" %}
以故事核心为依据设计世界。规则须能限制行动，技术或力量须有来源、代价和边界，地点与组织须承担冲突或线索作用。历史与文化应解释当下局面。
{% elif stage_key == "characters" %}
设计在当前世界中有独立欲望和立场的人物。把动机、创伤、秘密、声音与行动选择连接起来，成长弧有明确的变化条件，避免同质化配角。
{% elif stage_key == "relationships" %}
只使用前序阶段已建立的人物组织关系。区分当前联系、公开利益、隐藏真相、转折条件与预期走向，确保双方动机成立。
{% endif %}

<!-- a4n:region {"id":"reference","title":"阶段资料与输出定义","kind":"reference","enabled":true} -->
{{ payload | safe }}
