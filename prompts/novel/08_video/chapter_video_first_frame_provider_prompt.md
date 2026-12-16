---
name: chapter_video_first_frame_provider_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"video_generation","stage":"first_frame_provider_prompt","regions":[],"messages":[{"id":"prompt","role":"user","source":{"kind":"regions","region_ids":["goal","reference","task","method"]}}],"parameters":{},"request_kind":"video"} -->

<!-- a4n:region {"id":"goal","title":"首帧视频目标","kind":"goal","enabled":true} -->
{% if has_first_frame_image %}以实际输入图片作为视频第 0 秒起点，按导演提示自然发展为连续视频。{% else %}当前仅预览导演提示；本段真实生成需要先绑定起步图片作为第 0 秒画面。{% endif %}
保持主体与空间一致，不生成字幕、水印、文字叠加、拼贴、画中画或背景音乐。

<!-- a4n:region {"id":"reference","title":"实际参考图用途","kind":"reference","enabled":true} -->
{% if subject_asset_bindings %}{{ subject_asset_bindings | safe }}{% endif %}

<!-- a4n:region {"id":"task","title":"视频主提示词","kind":"task","enabled":true} -->
{{ visual_prompt | safe }}

<!-- a4n:region {"id":"method","title":"动作与运镜补充","kind":"method","enabled":true} -->
{% if motion_prompt %}{{ motion_prompt | safe }}{% endif %}
