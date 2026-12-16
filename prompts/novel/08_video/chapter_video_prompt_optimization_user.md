---
name: chapter_video_prompt_optimization_user
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"prompt_refine_input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"task","title":"当前资产调优任务","kind":"task","enabled":true} -->
依据用户要求修订当前视频文字资产，保持原有事实、连续性与执行合同。

<!-- a4n:region {"id":"reference","title":"本次实际输入","kind":"reference","enabled":true} -->
输入：
{{ payload | safe }}
