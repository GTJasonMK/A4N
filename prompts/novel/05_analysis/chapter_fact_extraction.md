---
name: chapter_fact_extraction
---
<!-- a4n:definition {"schema_version":1,"task":"chapter_analysis","stage":"facts","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.output"]}},{"id":"input","role":"user","source":{"kind":"input"}},{"id":"instructions","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","output","example"]}}],"parameters":{},"imports":[{"id":"session","prompt_name":"chapter_analysis_session","region_ids":["goal","method","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"阶段职责","kind":"goal","enabled":true} -->
从当前章节抽取客观候选事实，为摘要、角色状态与伏笔筛选提供依据。本阶段不生成最终摘要、状态快照或伏笔回收结果。

<!-- a4n:region {"id":"method","title":"事实抽取方法","kind":"method","enabled":true} -->
逐段识别实际出现或明确提及的角色、地点和物品，筛选会改变剧情、信息、持有关系或人物状态的事件。将同一事实主题合并，保留有后续意义的异常、暗示及未解释冲突作为伏笔候选。每项事实附支持它的最短来源集合，不把所有背景细节都记成关键事件。
world_facts 记录世界规则、力量限制、地点、组织、历史及社会设定。assertion 区分 observed、reported、hypothetical、recollection；对白中的宣称需要独立证据才能成为 observed，回忆描述历史而非当前状态。

<!-- a4n:region {"id":"reference","title":"唯一剧情来源","kind":"reference","enabled":true} -->
chapter_analysis_source.content 中带标记的正文是唯一剧情来源。ASCII 井号加十进制序号是引用短标记，不属于正文；只能原样选择本次实际出现的标记。不要引用其他章节、长 ID、字符坐标或自己复制的证据文本。

<!-- a4n:region {"id":"output","title":"输出要求","kind":"output","enabled":true} -->
按当前输出定义返回实体、事件、世界事实和伏笔候选，内部候选引用保持稳定且不重复。使用本次结构规定的类别和字段，无有效内容时返回空数组。不要输出应用派生的章节号、hash、时间、最终分析字段或解释文字。

<!-- a4n:region {"id":"example","title":"事实强度示例","kind":"example","enabled":true} -->
“他说钥匙已交给乙”支持 reported 的交接说法；“乙从他手中接过钥匙”支持 observed 的交接事件。人物猜测门后有人不证明有人到场，旧日伤病的回忆也不证明本章仍在受伤。
