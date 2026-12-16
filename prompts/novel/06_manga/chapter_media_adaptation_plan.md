---
name: chapter_media_adaptation_plan
---
<!-- a4n:definition {"schema_version":1,"task":"media_adaptation","stage":"chapter_plan","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"媒介改编目标","kind":"goal","enabled":true} -->
把当前原作章节组织为 target 指定的 manga 或 galgame 叙事计划，明确取舍理由、单元目标、阻力与节拍结果。

<!-- a4n:region {"id":"method","title":"改编方法","kind":"method","enabled":true} -->
先识别必须保留的因果、人物选择和情绪转折，再按目标媒介重组行动、对白、反应、揭示与转场。单元围绕戏剧问题组织，不按每个段落或摄影镜头机械拆分。source、adapted 和 added 分开标记，新增内容明确为改编决定，不冒充原文。
漫画根据必须节拍和阅读节奏确定 1 到 100 的最终 page_count；它是后续页纲的固定数量。Galgame 聚焦人物目标、对话和玩家可参与的矛盾，分支留给后续阶段。

<!-- a4n:region {"id":"reference","title":"原作与冻结参考","kind":"reference","enabled":true} -->
原文依据为当前 chapter.content 的实际短标签。manga_preprocessing 提供已整理事实，不替代改编取舍。video_reference 可以启发取舍和对白意图，不将摄影时长、机位或声音变为其他媒介硬约束，也不借用其他原作版本的来源。沿用稳定人物称呼，旁白声音不作为参与者。

<!-- a4n:region {"id":"output","title":"改编计划输出","kind":"output","enabled":true} -->
使用当前 adaptation_plan_v1 定义，target 与任务一致。更新 previous_plan 时保留同一单元和节拍的 ID，重排不改身份。source/adapted 需要真实来源，added 的来源数组为空，单元来源覆盖其节拍来源。仅 manga 包含 page_count；不得新生成 historical 类型。只返回完整 JSON。
