# A4N 文档

[项目首页](../README.md) · [English README](../README.en.md) · [贡献指南](../CONTRIBUTING.md)

## 按任务查找

| 要做什么 | 阅读入口 |
| --- | --- |
| 从源码运行并完成第一次创作 | [快速开始](public/getting-started.zh.md) |
| 配置模型、CLI、运行地址或备份数据 | [配置与本地数据](public/configuration.zh.md) |
| 了解小说及多媒体创作流程 | [实际页面流程导览](public/workflow-tour.md) |
| 理解每次模型调用的输入、输出和后续用途 | [模型调用链路与输入输出](design/model-call-chain.zh.md) |
| 修改代码、选择测试或检查模型合同 | [开发与测试](development/README.md) |
| 查阅导演编辑、漫画参考图及 Agent RAG 提案 | [设计与接口](design/README.md) |
| 追溯旧版本的审查、修复与测量结果 | [历史归档](archive/README.md) |

English guides: [Run from source](public/getting-started.en.md), [configuration](public/configuration.en.md), [repository guidelines](development/repository-guidelines.md). The [workflow tour](public/workflow-tour.md) and [demo notes](public/demo.md) include English explanations.

## 目录职责

| 目录 | 内容 |
| --- | --- |
| [public/](public/README.md) | 安装、配置、创作流程、事实反馈和演示说明；图片、录像及对应验证记录位于 `public/assets/` 及说明文件旁。 |
| [development/](development/README.md) | 开发速查、模型验收、CLI 端到端验收和管理员测试中心。通用贡献规范统一维护在根目录 `CONTRIBUTING.md`。 |
| [design/](design/README.md) | 功能行为、接口约束、设计依据和明确标注状态的提案。 |
| [archive/](archive/README.md) | 有日期或源码基线的历史审查、修复记录与性能测量。 |

## 维护约定

- 新文档进入对应类别，并补充该目录的 `README.md`；`docs` 根目录只保留本入口。
- 设计提案保留状态，历史记录保留日期、基线和验证边界；旧报告不作为当前功能或测试通过的证明。
- 迁移文档时同步站内链接、根 README、贡献指南及脚本引用；本机草稿放在忽略的 `work/docs/`，原始运行报告、日志和生成媒体留在相应数据目录。
