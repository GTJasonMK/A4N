# 开发与测试

[文档首页](../README.md) · [贡献指南](../../CONTRIBUTING.md)

通用目录规范、架构边界、工作树隔离、构建命令和提交要求统一维护在[贡献指南](../../CONTRIBUTING.md)。

| 文档 | 什么时候读 |
| --- | --- |
| [Repository Guidelines](repository-guidelines.md) | 英文开发速查，包含目录、命令、测试与提交要求。 |
| [模型调用工程验收](model-testing.md) | 运行 `model-fast`、`model-full`，检查合同、协议、异常、恢复与发布门禁证据。 |
| [小说创作方法评测](novel-evaluation.md) | 原创故事与标准答案、召回/逻辑/续写/修订任务，以及真实方法对照、消融、连续生成和盲评。 |
| [模型厂家与账号连接](model-provider-access.zh.md) | 厂家目录、模型绑定、旧配置迁移、网络策略、凭证备份与主密钥轮换。 |
| [模型调用的合同、纠正与验收](model-call-reliability.zh.md) | 修改结构化输出、有限纠正、调用登记，或执行显式启用的真实模型验收。 |
| [创作工作流的 CLI 验收](virtual-provider-cli-e2e.md) | 选择隔离 Mock 的 CLI 与浏览器端到端验收入口。 |
| [管理员功能测试中心](test-center.md) | 运行测试中心、增加场景或维护功能测试分组。 |
| [数据库连接预算](database-connections.md) | 修改进程连接池、排查连接耗尽，或运行默认 PostgreSQL 容量下的并发回归。 |
| [能力包索引与安装](capability-packages.zh.md) | 生成和签署独立能力归档、发布签名索引、验证安装恢复路径及了解当前限制。 |
| [自定义结构化输出](custom-structured-output.md) | 配置输出 Schema、字段映射、样例验证、结果保存及后续上下文引用。 |

测试矩阵及创作场景的详细维护入口为 [test_matrix.json](../../scripts/tests/test_matrix.json) 和 [CREATION_E2E.md](../../scripts/tests/CREATION_E2E.md)。源码审查和历史测量另见[历史归档](../archive/README.md)。
