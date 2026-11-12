# 生成进度

[设计与接口](README.md)

所有生成进度弹窗由 `frontend/src/hooks/useProgressTask.tsx` 中的 `ProgressTaskProvider` 持有和渲染。页面通过 `runProgressTask` 启动任务；generation 任务通过 `runGenerationProgressTaskThen` 接入。页面不再独立维护弹窗、终态、取消状态或流式文本缓冲。

## 事件与职责

`a4n-progress::ProgressPhaseKind` 定义准备、连接、等待、输出、解析、校验、保存和媒体生成等阶段。业务负责实际完成数量、产物写入和恢复检查点；公共层负责把这些状态送到同一个弹窗。

generation 任务通过 SSE 或 Tauri Channel 传输 `ProgressEvent`、文本、检查点和终态。工作流任务使用已有任务进度接口，由公共控制器每 500 毫秒读取；提供任务 ID 后默认启用，不要求各页面再次开启轮询。导入分析的业务快照也通过控制器的 `pollProgress` 适配，复用相同的错误、取消和结束处理。

## 模型调用

`generation/stream.rs` 是通用模型流执行入口，负责连接和空闲等待心跳、取消、输出结束原因、文本分批与用量。`generation/structured_stream.rs` 将业务字段里程碑适配到该入口；章节分析、人物/物品/场景发现、拍摄剧本和视频不再独立实现模型读取循环。旧的 `a4n-llm-structured-stream` 已删除，所需两个内部数据类型归属 Orchestrator。

`context/providers/progress.rs` 根据请求已有的工作流与活动任务绑定，将模型状态交给对应的 generation 会话或工作流任务。`validate_llm_response` 自动发布校验和纠错状态；业务调用方不再选择是否接入纠错回调。纠错输出使用独立预览流，完成计数保持原值。结构化正式输出仍在校验通过后采用，失败尝试不能覆盖成果或已完成检查点。

## 显示规则

- 文本、图片和视频使用相同的弹窗生命周期和最近进展列表。媒体任务只显示服务实际报告的阶段和数量。
- 最新更新的非空流用于预览，纠错流不会被先前的正文流遮住。
- 等待心跳说明模型请求仍在等待，不增加完成数量。前端计时和动画不代表模型产生了新输出。
- 成功、失败和取消即时呈现；文字播放速度不延迟终态、错误提示或关闭按钮。
- 任务详情与断点恢复由业务所有者验证。正文编辑、聊天和画布等页内展示可以订阅相同任务状态，不另建一套弹窗状态。

## 验证入口

`frontend/e2e/generation-progress/` 检查文本、图片和视频的同一弹窗、纠错、取消、错误以及 390、1024、1440 像素视口。后端流测试检查等待心跳、纠错和取消，CLI Mock Provider 回归检查真实工作流的错误、检查点和恢复链路。
