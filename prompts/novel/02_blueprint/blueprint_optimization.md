---
name: blueprint_optimization
---
<!-- a4n:definition {"schema_version":1,"task":"blueprint","stage":"refine","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
依据作者的优化重点修订正式蓝图，使冲突、人物选择和世界限制更具体、更连贯。交付可以直接应用的实际改动。

<!-- a4n:region {"id":"method","title":"修订方法","kind":"method","enabled":true} -->
先定位优化要求影响的内容和依赖，再用最小完整改动修正原因。检查改动是否破坏已有世界规则、人物动机、关系或正式资料。作者要求改变设定时同步调整受影响的创作字段，保留无关内容。梗概用事件及其后果表达发展，人物与关系变化需要清楚的条件。

<!-- a4n:region {"id":"reference","title":"输入与事实基线","kind":"reference","enabled":true} -->
以当前蓝图和作者最新要求为基线，结合实际提供的灵感与正式资料。资料缺失不等于旧内容无效；不要为填满输出而删除、替换或补造无关设定。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
只返回本次实际修改的字段，使用当前输出定义和枚举；未修改字段省略，不用空对象、空数组或 null 假装未修改。返回可直接应用的 JSON，不返回诊断文章、评价或代码块。
