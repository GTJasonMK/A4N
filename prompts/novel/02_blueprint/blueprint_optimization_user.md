---
name: blueprint_optimization_user
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"refine_input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"task","title":"当前修订任务","kind":"task","enabled":true} -->
按输入中的优化重点修订当前蓝图。只处理明确需要改变的内容，保持其他正式资料有效。

<!-- a4n:region {"id":"reference","title":"本次实际输入","kind":"reference","enabled":true} -->
输入：
{{ payload | safe }}
