---
name: manga_preprocessing_synthesis
---
<!-- a4n:definition {"schema_version":1,"task":"manga_preprocessing","stage":"synthesis","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"章节综合目标","kind":"goal","enabled":true} -->
综合已校验资料，明确本章主角目标、主要阻力、关系或知识变化及情绪转折，帮助后续决定漫画改编重点。

<!-- a4n:region {"id":"method","title":"综合方法","kind":"method","enabled":true} -->
用 2 到 3 句话连接核心行动与结果，避免事件流水账。mood_progression 用 3 到 6 个短句描述压力如何积累、何处转折和结束时的感受，不只罗列气氛词。

<!-- a4n:region {"id":"reference","title":"上游资料范围","kind":"reference","enabled":true} -->
只使用已提供的事件、人物、对白旁白、场景和道具，不重新抽取原文或补充未提供剧情。

<!-- a4n:region {"id":"output","title":"综合输出","kind":"output","enabled":true} -->
按当前 output_schema 返回 comic_synthesis，不复制其他阶段内容，不决定页数、改编单元、节拍、分页或绘图提示词。
