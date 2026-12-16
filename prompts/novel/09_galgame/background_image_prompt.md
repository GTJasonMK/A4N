---
name: galgame_background_image_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"galgame_assets","stage":"background_prompt","regions":[],"messages":[{"id":"prompt","role":"user","source":{"kind":"regions","region_ids":["goal","reference","style"]}}],"parameters":{},"request_kind":"image"} -->

<!-- a4n:region {"id":"goal","title":"背景图目标","kind":"goal","enabled":true} -->
制作可用于视觉小说对话场景的 16:9 横向背景图。以环境为主，预留角色立绘区域，不生成清晰主角立绘、UI、文字、字幕、水印或对白框。

<!-- a4n:region {"id":"reference","title":"当前场景资料","kind":"reference","enabled":true} -->
场景：{{ scene.title }}。
{% if scene.location %}地点：{{ scene.location }}。{% endif %}
{% if scene.time_of_day %}时间：{{ scene.time_of_day }}。{% endif %}
{% if scene.background_note %}背景要求：{{ scene.background_note }}。{% endif %}

<!-- a4n:region {"id":"style","title":"构图与风格","kind":"style","enabled":true} -->
以稳定透视、清楚空间层次和一致主光建立场景。重要入口、固定物和可用演出区域可辨，环境细节不抢占角色位置。保持视觉小说美术质感，不增加资料没有依据的品牌、现代设备、标识或新剧情。
