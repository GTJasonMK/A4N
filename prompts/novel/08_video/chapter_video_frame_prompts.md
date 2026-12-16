---
name: chapter_video_frame_prompts
---
<!-- a4n:definition {"schema_version":1,"task":"video","stage":"boundary_frame","regions":[],"messages":[{"id":"session","role":"system","source":{"kind":"regions","region_ids":["session.goal","session.method","session.reference","session.output"]}},{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{},"imports":[{"id":"session","prompt_name":"video_prompt_session","region_ids":["goal","method","reference","output"]}]} -->

<!-- a4n:region {"id":"goal","title":"当前边界帧目标","kind":"goal","enabled":true} -->
为当前指定边界生成一张稳定静态图像的提示词，使其既能承接前段结束，也能作为后段起点。

<!-- a4n:region {"id":"method","title":"静态状态设计","kind":"method","enabled":true} -->
从上一实际边界和共享规划确定当前人物姿态、位置、朝向、视线、手与道具、空间锚点及主光方向。只改变本执行单元合理造成的状态；action_bridge 只体现 preserved_action。将情绪落实在静态表情和身体关系，不把整段运动过程写进单张图。

<!-- a4n:region {"id":"reference","title":"共享边界与参考图","kind":"reference","enabled":true} -->
U 个执行单元共享 U+1 张边界帧，中间帧同时服务两侧，不另造彼此冲突的状态。按 constraints.reference_slots 的实际标签说明已绑定图用途；候选素材和 material_coverage 只提供事实或需求，不能据此绑定或编造图片。槽位为空时直接写文字视觉约束，不写缺图或上传流程。

<!-- a4n:region {"id":"output","title":"单帧输出","kind":"output","enabled":true} -->
按当前 frames 定义仅返回目标帧，完整填写静态 frame_prompt、blocking_state、lighting_state 和允许的负面项。frame_prompt 的语言、小节顺序、密度与风格按 constraints 执行，风格模板原文保留。编号、时长、画幅和真实图片绑定由应用补齐；画面是单张剧情图，不是参考板或拼贴。
