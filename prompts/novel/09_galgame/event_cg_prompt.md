---
name: galgame_event_cg_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"galgame_assets","stage":"event_cg_prompt","regions":[],"messages":[{"id":"prompt","role":"user","source":{"kind":"regions","region_ids":["goal","reference","style"]}}],"parameters":{},"request_kind":"image"} -->

<!-- a4n:region {"id":"goal","title":"事件插图目标","kind":"goal","enabled":true} -->
制作 16:9 横向视觉小说事件 CG，清晰呈现本次关键剧情瞬间，不含 UI、文字、字幕、水印或对白框。

<!-- a4n:region {"id":"reference","title":"当前事件与人物状态","kind":"reference","enabled":true} -->
场景：{{ scene.title }}。
{% if scene.location %}地点：{{ scene.location }}。{% endif %}
{% if scene.time_of_day %}时间：{{ scene.time_of_day }}。{% endif %}
事件：{{ line.text }}。
画面重点：{{ cg_note }}。
{% if cg_importance %}重要程度：{{ cg_importance }}。{% endif %}
{% if line.expression %}人物表情：{{ line.expression }}。{% endif %}
{% if line.pose %}人物姿势：{{ line.pose }}。{% endif %}
{% if line.position %}人物站位：{{ line.position }}。{% endif %}

<!-- a4n:region {"id":"style","title":"画面表达","kind":"style","enabled":true} -->
围绕核心动作、表情、人物距离和关键道具确定视觉焦点，用景别、光线和空间关系表达情绪。人物身份、服装、世界设定和场景连续，不增添未提供的新人物、剧情、品牌、文字标识或道具。
