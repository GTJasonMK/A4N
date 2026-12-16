---
name: manga_prompt_optimization_user
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"prompt_refine_input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"task","title":"当前提示词调优要求","kind":"task","enabled":true} -->
依据用户要求优化当前整页提示词，保留已确认的剧情、画格、文字及参考绑定。

<!-- a4n:region {"id":"reference","title":"当前实际输入","kind":"reference","enabled":true} -->
输入：
{{ payload | safe }}
