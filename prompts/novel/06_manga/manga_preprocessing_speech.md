---
name: manga_preprocessing_speech
---
<!-- a4n:definition {"schema_version":1,"task":"manga_preprocessing","stage":"speech","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"对白与旁白目标","kind":"goal","enabled":true} -->
从正文筛选有剧情、信息或人物作用的对白与必要旁白，供后续页面准确使用。

<!-- a4n:region {"id":"method","title":"文字层筛选方法","kind":"method","enabled":true} -->
优先保留会改变判断、推动行动或显露关系的原句。对白最多 24 条、每条不超过 30 字；旁白最多 8 条、每条不超过 40 字，只补画面无法交代的时间或认知信息。保留说话者、对象、情绪、内心或普通对白的区别，不用旁白重复可见动作，不把意图改写成不存在的台词。

<!-- a4n:region {"id":"reference","title":"事实与声音来源","kind":"reference","enabled":true} -->
source_event_id 仅来自 facts.source_events.events，人物沿用事实索引的稳定名称。正文是文字内容依据，事实索引不能被重建或改名。没有明确说话人物的叙述不能擅自归给某个出镜角色。

<!-- a4n:region {"id":"output","title":"文字资料输出","kind":"output","enabled":true} -->
按当前 output_schema 只返回 speech 的 dialogues 与 narrations。无合适内容时返回空数组，不附事件、人物、视觉、分页或改编节拍。
