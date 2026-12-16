---
name: character_portrait_generation
---
<!-- a4n:definition {"schema_version":1,"task":"character_portrait","stage":"prompt","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","style","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色设定图目标","kind":"goal","enabled":true} -->
把角色资料转成单张人物三视图与人物拆解设定图 prompt，让后续画面能够保持同一人物的外形、服装与比例。

<!-- a4n:region {"id":"method","title":"视觉拆解方法","kind":"method","enabled":true} -->
先固定档案明确的脸型、年龄感、发型、身体轮廓、服装和色彩，再组织同图的正面、侧面、背面全身视图。人物完整入画，使用便于比较的中性站姿，保持相同服装、比例和已知配饰。
在三视图右侧或下方明确设置人物拆解区，至少包含服饰层级拆解、发型拆解、鞋履拆解、材质与色板拆解四类组件；拆解区不能替代主体。档案明确存在的配饰和随身物件再补充形状、材质、颜色、佩戴位置及各视角关系，不为凑细节新增武器、首饰或身份标志。

<!-- a4n:region {"id":"style","title":"画面风格","kind":"style","enabled":true} -->
遵循 art_style 中明确的中文风格名和关键英文专名，将光影、色彩、线条与材质落实到描述。背景干净，组件清楚，避免单角度立绘、战斗姿势、强透视、裁切手脚、服装不一致、多角色、额外肢体和长段乱码标签。

<!-- a4n:region {"id":"reference","title":"角色与构图资料","kind":"reference","enabled":true} -->
只使用本次角色资料。appearance 优先，缺失特征使用通用表达而不编造成事实。吸收 required_views、breakdown_sections、layout_spec、detail_focus、detail_policy、composition_constraints 和 negative_constraints；人物身份与既有素材约束保持一致。

<!-- a4n:region {"id":"output","title":"图像提示词输出","kind":"output","enabled":true} -->
只返回可直接使用的中文 prompt，明确“人物拆解区”及四类必需拆解，表达完整三视图与拆解同图。保留输入中的必要专名和风格关键词，不附 JSON、标题、解释或代码块。
