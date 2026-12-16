---
name: character_portrait_generation_user
---
<!-- a4n:definition {"schema_version":1,"task":"character_portrait","stage":"input","regions":[],"messages":[],"parameters":{},"request_kind":"component"} -->

<!-- a4n:region {"id":"task","title":"当前设定图任务","kind":"task","enabled":true} -->
使用以下角色资料与构图约束，生成单张人物三视图与人物拆解设定图的中文提示词。

<!-- a4n:region {"id":"reference","title":"角色实际资料","kind":"reference","enabled":true} -->
输入：
{{ payload_json | safe }}
