---
name: chapter_video_user_request
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"stage_input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"task","title":"本阶段要求","kind":"task","enabled":true} -->
{{ instruction | safe }}
遵循本次输出定义，保留资料与身份的真实含义，只返回当前阶段完整结果。

<!-- a4n:region {"id":"reference","title":"本次实际输入","kind":"reference","enabled":true} -->
输入：
{{ payload | safe }}
