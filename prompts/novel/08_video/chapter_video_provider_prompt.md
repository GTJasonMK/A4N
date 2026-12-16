---
name: chapter_video_provider_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video_generation","stage":"provider_prompt","regions":[],"messages":[{"id":"prompt","role":"user","source":{"kind":"regions","region_ids":["goal","reference","task","method"]}}],"parameters":{},"request_kind":"video"} -->

<!-- a4n:region {"id":"goal","title":"生成目标","kind":"goal","enabled":true} -->
按以下导演提示生成一段连续视频，保持主体与空间一致，不生成字幕、文字叠加、水印、拼贴、画中画或背景音乐。

<!-- a4n:region {"id":"reference","title":"实际参考图用途","kind":"reference","enabled":true} -->
{% if subject_asset_bindings %}{{ subject_asset_bindings | safe }}{% endif %}

<!-- a4n:region {"id":"task","title":"视频主提示词","kind":"task","enabled":true} -->
{{ visual_prompt | safe }}

<!-- a4n:region {"id":"method","title":"动作与运镜补充","kind":"method","enabled":true} -->
{% if motion_prompt %}{{ motion_prompt | safe }}{% endif %}
