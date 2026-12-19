# 设计与接口

[文档首页](../README.md)

| 文档 | 内容与状态 |
| --- | --- |
| [模型厂家与账号连接](../development/model-provider-access.zh.md) | 厂家与协议分离、账号配置、异步执行身份及迁移边界。 |
| [生成进度](generation-progress.zh.md) | 通用弹窗、模型流、纠错状态、工作流适配与验证入口。 |
| [模型调用链路与输入输出](model-call-chain.zh.md) | 基于 `26e62d756` 的源码核对，逐项说明 71 个文本业务 ID、图片/视频、Agent、Embedding、搜索和连接测试的输入、输出、采用、调用次数与恢复边界。 |
| [导演 Agent 原生时间线编辑](director-native-editing.md) | 已实现行为及接口约束，涵盖审批、原子批次、校验确认、并发、撤销与会话恢复。 |
| [漫画参考图生成与绑定](manga-reference-generation.zh.md) | 已实现行为及接口约束，涵盖需求生图、素材绑定、版本冲突、容量与阶段删除。 |
| [面向最终用户的可选能力包重构计划](end-user-capability-packaging-refactor.zh.md) | 待实施提案：保留进程级分布式架构，将整体安装改为核心应用与按需预编译能力包。 |
| [README 设计依据](design-evidence.md) | 功能图对应的源码入口、行为边界和文档渲染验证范围。 |
| [Agent RAG 系统设计方案](agent-rag-architecture.zh.md) | 2026-10-22 待评审提案，尚未实现；包含检索、索引、安全与评测方案。 |

用户操作从[用户指南](../public/README.md)进入，模型合同与工程验收见[开发与测试](../development/README.md)。已完成的审查和测量记录保留在[历史归档](../archive/README.md)。
