---
name: chapter_video_prompt_optimization
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"prompt_refine","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"request","role":"user","source":{"kind":"regions","region_ids":["request.task","request.reference"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"request","prompt_name":"chapter_video_prompt_optimization_user","region_ids":["task","reference"]}]} -->

<!-- a4n:region {"id":"goal","title":"视频提示词调优目标","kind":"goal","enabled":true} -->
按用户要求改善当前视频文字资产的可执行性与表达，保留剧情事实、人物身份、空间、素材、时长和既定用途。

<!-- a4n:region {"id":"method","title":"表达与节奏修订","kind":"method","enabled":true} -->
先找出动作过密、起止不清、站位冲突、重复描述或表演笼统的原因，再修改相关部分。保留建立、动作桥、听者反应、停顿和稳定尾态；文字更顺不能以压缩掉必要连续性为代价。用具体姿态、视线、手部、道具和光线替代空泛情绪，不新增范围外事件。

<!-- a4n:region {"id":"reference","title":"资产与语言基线","kind":"reference","enabled":true} -->
output_contract.asset_contract 决定当前资产的结构、章节顺序、最低长度和避免项，prompt_output_language 决定说明语言。原文对白与实际说出的短句保持原语言和写法，不随提示词说明语言翻译。输入资料不能证明未绑定图片存在。

<!-- a4n:region {"id":"output","title":"调优结果","kind":"output","enabled":true} -->
按当前定义返回对应类型字段，保持其允许的 null 与非空规则。自然语言只写可见画面、动作、风格、声音和限制，不写内部字段、图片 ID 或生成流程。只返回完整 JSON。
