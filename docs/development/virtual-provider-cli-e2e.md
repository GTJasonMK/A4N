# 模型与创作工作流的 CLI 验收

[文档首页](../README.md) · [开发与测试](README.md)

完整的隔离 Mock 验收入口、阶段与断言维护在 [CREATION_E2E.md](../../scripts/tests/CREATION_E2E.md)，执行 `python3 scripts/tests/run_creation_e2e.py --stage all --browser-feature-flows`。

结构化输出、有限纠正、逐调用登记及有预算的真实模型验收见 [模型调用可靠性](model-call-reliability.zh.md)。Mock 通过和真实模型质量必须分别报告；失败、未执行与超时不能算通过。

导演场景绑定通过 `read_chapter_visual_plan` 的 `view.kind=scenes` 分页读取，结果与编辑器 `scene_choices` 一致，包含原作冻结快照和视频项目自定义场景。`list_scene_profiles` 仅列出指定项目自身的档案，空列表不能用于判断派生项目没有可绑定场景。导演 CLI 验收覆盖无草稿时读取、快照后原作新增场景的隔离、本地自定义场景、分页边界与确认绑定。

`run_director_timeline_cli_e2e.py` 还覆盖生成最终提示词前保存片段执行时长：保存值覆盖调用方的旧参数，并进入提示词约束和实际视频请求。共享规划保留导演原时长，执行副本按选定时长伸缩关键帧和表演时间块；修改时长会使采用状态及依赖的续接失效，历史素材仍保留。

独立首帧验收先生成并采用片段 1 的视频，再独立生成片段 2 的首帧提示词、图片、最终提示词和视频，核对实际图片绑定及先前成果不变。首帧来源由执行方案的 `guidance_mode` 决定，不从片段编号推断；独立首帧在片段内保存为第 1 帧，传入最终提示词时映射到目标片段。
