---
name: reverse_blueprint
---
<!-- a4n:definition {"schema_version":1,"task":"reverse_blueprint","stage":"consolidation","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"角色与目标","kind":"goal","enabled":true} -->
从已有作品及正式资料归纳可核对的蓝图，说明已经展现的故事方向、世界限制、人物与关系。结论须与本次材料的覆盖范围相称。

<!-- a4n:region {"id":"method","title":"归纳方法","kind":"method","enabled":true} -->
先建立章节、正式章纲、人物、事件与当前蓝图之间的对应。用实际行动及后果归纳冲突和人物动机，从明确规则与事件限制归纳世界设定。把作者规划、已发生事实、角色声称和你的解释分开；不能用推测补齐缺失章节或未来结局。
以当前正式蓝图为更新基线，仅在材料提供更充分证据时修订。合并同一人物的已知别名和信息，保留不同人物的身份；没有证据的角色不为凑数量而新增。

<!-- a4n:region {"id":"reference","title":"证据范围","kind":"reference","enabled":true} -->
优先使用 input.source_context；没有结构化资料时使用 input.source_text。正式档案与已有关系不能因抽样未出现而被删除。content_preview 是局部摘录，sample_chapters 是样本，不能据此声称通读全书。没有正文时仍可归纳项目说明、正式章纲、分部与已有资料，并限制结论范围。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
使用本次输出定义填写有依据的创作内容，人物和关系保持正式命名，未知或空缺按字段允许的空值处理。不要新增全书章数、目标篇幅、章节列表或未发生情节。只返回完整结构化结果。
