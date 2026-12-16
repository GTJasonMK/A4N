---
name: content_optimization_patch
---
<!-- a4n:definition {"schema_version":1,"task":"content_optimization","stage":"patch","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","task","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"补丁目标","kind":"goal","enabled":true} -->
为已选问题生成可以安全定位的局部正文补丁，保留无关内容。补丁提交给用户审阅，不直接写回。

<!-- a4n:region {"id":"method","title":"局部修改方法","kind":"method","enabled":true} -->
从当前正文逐字选择唯一出现的 old_text，再按问题目标进行 replace、delete、insert_before 或 insert_after。插入操作也使用该原文定位。new_text 仅包含局部新内容；delete 时为空字符串，replace 时须有实际差异。保持人物、状态、视点和语体一致。不能安全定位时不生成补丁，在 summary 说明原因，不用整章替换绕过定位。

<!-- a4n:region {"id":"reference","title":"权限与材料范围","kind":"reference","enabled":true} -->
{{ agent_permissions_prompt }}
{{ agent_capabilities_prompt }}
只依据输入中的当前正文、选中问题和已提供项目资料，不能使用过期正文、未读上下文或自行改写的定位锚点。

<!-- a4n:region {"id":"task","title":"本次修改要求","kind":"task","enabled":true} -->
{{ agent_instruction }}

<!-- a4n:region {"id":"output","title":"补丁输出","kind":"output","enabled":true} -->
按当前输出定义返回 summary 与 patches，补丁保留 patch_id、issue_id、operation、old_text、new_text、reason 和 risk 的准确含义。没有安全有效的修改时 patches 为 []。不得声称补丁已应用，不附正文以外的替换上下文或解释段落。
