---
name: manga_page_adaptation_plan
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"page_adaptation","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"单页改编目标","kind":"goal","enabled":true} -->
为当前页确定视觉表达意图、必须保持的连续性和细节取舍，为后续分镜提供依据。

<!-- a4n:region {"id":"method","title":"视觉取舍方法","kind":"method","enabled":true} -->
先说明读者应感受到或理解什么，再选择可以表达该变化的视觉关系。保留 required 节拍及其因果结果，将可省略细节与实际改变剧情区分清楚。连续性要求明确本页与相邻页的人物位置、动作、视线及道具状态。

<!-- a4n:region {"id":"reference","title":"页面合同","kind":"reference","enabled":true} -->
以已确定 page_content 和分配节拍为准，相邻页摘要只用于衔接。beat_refs 必须且只能覆盖本页分配集合，不能引入其他页面节拍或重新决定页数。

<!-- a4n:region {"id":"output","title":"视觉取舍输出","kind":"output","enabled":true} -->
按当前定义返回 visual_intent、continuity_requirements、retained_details、omitted_details 和 beat_refs。不提前设计画格数量、景别、构图、文字层或图像提示词。
