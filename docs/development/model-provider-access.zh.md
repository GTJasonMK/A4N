# 模型厂家、账号连接与执行身份

[开发与测试](README.md) · [设计与接口](../design/README.md)

文本、图片、视频和 Embedding 共用模型厂家目录。厂家表示模型的研发归属；接入服务选择请求协议并声明能力；账号连接保存调用地址及加密凭证。调用地址可以是原厂、中转或自部署服务，地址不参与模型厂家归属判断。模型配置保存厂家、协议、连接、调用模型名、生成参数和价格。

## 配置和调用

管理员在后台的模型服务中管理厂家、接入服务及系统默认模板。普通用户在“设置 → 模型服务”中选择厂家、添加个人连接，再按模态添加模型并设为默认。连接可被同厂家不同模态的模型复用。更新密钥时明确选择保留、替换或清除；接口与页面均不返回已保存的密钥。

内置目录按真实模型厂家组织。Seedance、Seedream 和豆包文本模型统一属于字节跳动；Gemini 与 Vertex 上的 Veo 统一属于 Google。CLIProxy、New API、硅基流动、Ollama、ComfyUI、FastEmbed 和开发哈希算法不作为模型厂家出现在目录中。普通创建接口也拒绝将新连接或模型绑定到这些旧平台 ID。

选择厂家和模态后，页面直接列出已登记型号，点击“配置”带入默认参数。同一型号有多个接入协议时只列一次；切换协议保留调用模型名，已有中转别名不会被替换为官方 ID。`sd-2-fast` 等已确认别名与对应 Seedance 型号关联，不产生重复的未配置卡片。

型号清单于 2026-11-14 按官方资料核对，覆盖本项目支持的文本、图片、视频和文本 Embedding，不把音频、3D、排序等专用接口列为通用模型。默认预算是应用的调用预算，并非厂商宣称的最大上下文。清单与别名集中在 [model_catalog.rs](../../crates/platform/a4n-domain/src/provider_access/model_catalog.rs) 和 [presets.rs](../../crates/platform/a4n-domain/src/provider_access/presets.rs)，管理员可通过厂家目录维护型号，通过目录 API 登记调用别名。

| 模态 | 厂家与协议 | 代表预设 |
| --- | --- | --- |
| 文本 | OpenAI、Anthropic、Google、xAI、DeepSeek、阿里巴巴、Moonshot、智谱、字节跳动 | GPT、Claude、Gemini、Grok、DeepSeek、Qwen、Kimi、GLM、豆包 Seed |
| 图片 | OpenAI、Google、字节跳动、阿里巴巴、xAI、Stability AI | GPT Image、Nano Banana、Imagen、Seedream、Qwen Image、Z-Image、Wan Image、Grok Imagine、Stable Diffusion |
| 视频 | 字节跳动、阿里巴巴、Google、xAI、Lightricks | Seedance、Wan、Veo、Grok Imagine Video、LTX |
| Embedding | OpenAI、Google、阿里巴巴、智谱、北京智源 | Text Embedding、Gemini Embedding、Qwen Embedding、GLM Embedding、BGE |

预设由服务目录保存；调用模型名可以按当前连接的别名填写，厂家归属保持不变。原厂协议与兼容协议分别表示请求格式；通过兼容协议接入的型号需要对应接口，不能只替换域名。Seedance、Wan 2.7 和 Vertex 的原厂服务使用原生请求与轮询协议。Wan 2.7 图生视频通过 `input.media` 传首尾帧，不发送文生视频的 `ratio`；Seedance 首帧模式按输入图片画幅生成，1.0 型号不发送 2.x 的音频生成参数。Vertex 连接保存 OAuth Access Token，Base URL 使用项目、区域和 publisher 的父路径，例如 `https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/publishers/google`；当前没有自动刷新 OAuth Token。

Google 图片及 Embedding 当前使用兼容协议，需要提供支持该格式的调用地址。

官方资料：

- [OpenAI Docs：全部型号](https://developers.openai.com/api/docs/models/all)
- [Anthropic 型号](https://platform.claude.com/docs/en/models/overview)；[Google 型号](https://aistudio.google.com/docs/models)
- [xAI 型号与价格](https://docs.x.ai/developers/models)；[DeepSeek 型号与价格](https://api-docs.deepseek.com/quick_start/pricing)
- [阿里巴巴型号与价格](https://help.aliyun.com/zh/model-studio/model-pricing)；[字节跳动型号](https://docs.volcengine.com/docs/ark/model-list?lang=zh)
- [Kimi 型号与价格](https://platform.kimi.com/docs/pricing/chat)；[智谱型号](https://docs.bigmodel.cn/cn/guide/models/text/glm-5.3)
- [Lightricks LTX](https://huggingface.co/Lightricks/LTX-2.3)；[智源 BGE](https://huggingface.co/BAAI/bge-small-zh-v1.5)；[Z-Image 归属](https://huggingface.co/Tongyi-MAI/Z-Image-Turbo)

个人连接、模型和默认项按登录账号保存在服务器。普通用户只能引用自己的正数模型 ID；文本、图片和视频的 `-1` 表示系统默认模板，必须先绑定同厂家个人连接。系统连接的凭证不会借给个人使用。Embedding 独立选择个人默认模型，不使用系统模板。

配置 Worker 验证账号、权限、归属及乐观版本。`a4n-config-read-core::provider_access` 是运行时绑定解析的唯一入口，Orchestrator 和 Runtime 复用它。模型执行身份携带厂家、服务、适配器、连接版本和有效能力；Sidecar 核对模态与调用账号，再按适配器选择协议实现。厂家名称不参与协议分派。

有效能力取适配器与服务声明的交集；模型参数仍须满足该交集。停用厂家或服务后，已有模型继续显示并标记不可用，新调用明确失败。服务被模型引用时不能删除或更换适配器，可新增服务后显式调整模型绑定。

`seedance2-video` 表示 `/videos` 的 Seedance 兼容 JSON 请求协议，可用于网关通过该合同接入的其他型号。协议层允许 1 至 60 秒；服务上限和每条模型配置的时长范围继续单独校验，Seedance 官方预设仍为 4 至 15 秒。不能把某个型号的上限套用于共享协议的全部型号。实际生成能力以当前网关和型号为准；GGGB 的公开[调用文档](https://api.imggb.top/docs)约定 `seconds` 使用正整数字符串。

接入新协议时才增加适配器实现，并更新适配器枚举、能力声明、工厂和协议行为测试。特殊认证、异步任务、上传或响应格式继续由适配器代码处理。

## 凭证主密钥和网络

服务器需要配置独立的 `A4N_PROVIDER_CREDENTIAL_KEY`，值为随机 32 字节密钥的标准 Base64 编码。可用 `openssl rand -base64 32` 生成后存入密钥管理系统或服务器未跟踪的环境文件。不要复用 JWT 密钥。配置 Worker 和迁移器需要读取它，客户端与无状态模型 Sidecar 不接收该主密钥。

连接凭证使用 AES-256-GCM；账号、连接 ID 与版本作为附加认证数据。每次连接更新生成不可变的新版本；缺少主密钥、密文损坏或认证失败直接报错。备份数据库时同时妥善保管对应主密钥，丢失它无法恢复凭证。

允许自定义 HTTP(S) 地址，但携带凭证的远程连接必须使用 HTTPS。厂家服务可由管理员显式允许其默认地址的内网访问，该授权只适用于相同协议、主机与端口。普通账号不能自行扩大内网范围。实际 DNS 连接拒绝未授权私网、链路本地、元数据、未指定和组播等地址；带凭证请求不能转发至其他来源，重定向不能改变来源。公开 CDN 下载可使用不带厂家凭证的外部地址。

模型 HTTP 客户端不自动使用 `HTTP_PROXY`、`HTTPS_PROXY` 等环境代理，以保留实际连接地址的校验。需要代理时，将管理员控制的兼容网关配置为模型连接地址。

## 旧配置迁移

数据库迁移 `model_provider_access` 将原服务器配置转换为系统连接和厂家绑定，保留模型 ID、参数和系统默认项，并将旧凭证加密。未完成的异步视频与仍有远程清理任务的视频回填原执行身份；缺少必要原配置时整次迁移失败，原数据库事务回滚。已完成、失败或取消且没有待处理远程清理的视频保留原记录和本地产物，不要求已删除的历史模型配置。升级前先备份并在隔离副本试迁移，不删除创作成果。

Web、Tauri 和 CLI 在登录后认领旧本机模型配置。服务器以来源 ID、账号与内容指纹登记迁移回执，同一来源重试返回原映射，另一个账号不能再次认领。导入在单个数据库事务中完成，不覆盖账号已有默认项。客户端核对回执及登录身份后才清除旧模型密钥；失败会保留原数据，可在模型服务页重试。

CLI 的旧 schema 2 只在本地存储迁移层读取。运行期请求只接收 schema 3，保留搜索、抓取和设备上下文，不接受客户端传入模型、地址或模型密钥。设备模型文件、路径及下载操作保留本机；路径按服务器、账号及迁移后的模型 ID 关联。

旧数据库在完成 model_provider_access 后还会执行 provider_model_presets。该迁移只为缺少 `model_presets` 字段且协议未更改的内置服务补预设；管理员显式保存的空数组也会保留。名称、启停状态和连接配置保持原值。

`model_manufacturer_catalog` 将已确认型号从旧平台分类重新绑定到研发厂家，并补齐已核实型号。已有生成参数、模型 ID、账号默认选择和创作记录保留。一个旧连接服务多家模型时，按厂家复制连接并用对应账号、连接 ID、版本重新加密所有凭证版本；保留原地址和名称，同名冲突才追加连接 ID。视频执行身份仍指向原凭证版本，系统模板的个人连接同步更新。未被引用的旧平台连接会清理，无法确认归属的历史记录不按地址猜测厂家；新导入会明确报错并保留原配置，等待补全型号归属。开发哈希算法保留内部运行配置，不作为模型厂家展示。

## 异步视频与删除

视频提交前，在连接行锁事务内检查该账号连接和模型的并发容量，并登记执行身份。两个账号选择同一个系统模板不会共享额度，同一个连接的并发提交不会同时越过限制。

`video_provider_execution` 保存提交时的模型参数和连接版本，不保存明文凭证。恢复轮询、取消和远程清理从该版本解密地址与凭证，不重新选择当前默认模型。修改连接后，已有任务继续使用其原连接版本。

删除视频后，如仍有远程清理任务，会保留执行身份和连接版本。只有视频已删除且相关清理已完成，才在删除连接的事务中释放身份记录；失败或待执行的清理继续保护原连接。仍被模型、模板或执行身份引用的连接不能删除。

删除连接在同一事务中锁定连接、核对账号和版本，再检查四类模型、系统模板及视频执行引用。仍被引用时提示相关模态或绑定原因；先将模型或模板改绑其他连接，或删除相应模型配置后再删除连接。陈旧版本的删除请求不会清理视频执行记录。

## 配置备份与轮换

系统配置 JSON 格式为 `4.0`，包含厂家目录、系统连接的当前加密凭证、模型参数和绑定，以及原有主题、系统设置及自定义提示词。个人模型、个人连接和设备路径不在系统 JSON 中；完整账号灾备应备份 PostgreSQL 和对应主密钥。

仍按旧中转平台归类的模型备份会被明确拒绝，不能通过恢复备份重新创建平台模型；应先完成厂家归类迁移，再重新导出。历史项目包里的旧平台槽位会按现有未绑定规则保留创作内容，重新选择对应厂家模型后才能执行。

本机工具备份使用 schema `2`，只包含联网工具和当前账号的设备模型路径，不导入或覆盖服务器上的模型与连接。旧本机模型由登录迁移流程处理，不能通过工具备份重新写入。

联网工具独立保存在 `a4n:local-web-tools:v1`，初始化时只从旧设置提取工具字段。旧模型数据只由一次性账号迁移读取，旧模型参数损坏不影响工具保存，工具损坏也不阻断账号模型迁移。桌面端从浏览器搬移设置时，先确认原生存储写入成功，再删除已搬移的浏览器副本。

统一项目包和独立 Canvas 包分别使用 `a4n_project_bundle_v2`、`canvas_project_v2`，开发阶段的 v1 包明确拒绝。画布槽位包含厂家、服务、协议、模型和连接地址；只匹配导入账号可用且唯一的候选。系统模板保留 `-1` 身份，使用导入账号自己的绑定连接。历史调用记录只保留证据，不按模型名猜运行配置。导出会把来源账号的默认模型选择写入包内，不修改原画布；没有配置或有歧义的节点保留未绑定状态，重新选择并保存模型后解除该状态。

导入先校验密文及引用，再分配或匹配目标连接 ID，重新加密并映射模型绑定；目录、连接、模型及其他数据库设置共同提交。提示词仍通过 Host 的既有保存与失败回滚流程处理。覆盖导入遵守引用保护；不覆盖时保留同名系统连接与模型。旧格式 `3.0` 明确拒绝，不能作为新账号模型的运行配置导入。

主密钥轮换须在停止 Host 与所有配置 Worker 后离线进行：

1. 保存 PostgreSQL 备份和旧主密钥，另行生成新的随机主密钥。
2. 在迁移器进程环境设置旧 `A4N_PROVIDER_CREDENTIAL_KEY`、新 `A4N_PROVIDER_CREDENTIAL_NEXT_KEY` 和目标 `A4N_DATABASE_URL`。
3. 在允许的工作树执行 `cargo run --locked -p a4n-migration --bin a4n-rotate-provider-key`。它在一个事务中重加密所有连接版本，保留版本号和任务引用；任何解密失败均回滚。
4. 将所有有状态服务的配置改为新主密钥，移除临时 NEXT 环境变量，再统一启动服务并检查连接及未完成视频恢复。

轮换后的数据库使用新主密钥，轮换前备份仍需旧主密钥。不要先替换服务密钥再运行轮换，不要在服务运行中执行轮换。

## 验证入口

聚焦 Worker/数据库测试位于 `a4n-config-read-worker/tests/provider_access.rs` 与 `a4n-db/tests/provider_access.rs`，覆盖账号、模板、版本、回执、迁移、备份和视频身份。使用隔离 PostgreSQL，并为测试进程随机配置主密钥。

`run_provider_access_cli_e2e.py` 验证真实 CLI、Host 与 Mock Provider 的首次登录迁移、账号隔离、新厂家复用协议、三类连接探测及视频生成，已接入 `run_creation_e2e.py`。运行 `python3 scripts/tests/run_creation_e2e.py --stage inspiration` 会同时运行该套件与对应创作流程。Mock 验证编排和协议，不证明真实厂家线上行为。

`cd frontend && npm run test:browser-llm-presets` 验证统一模型服务页，包含宽窄屏、草稿与版本冲突恢复、密钥操作、四模态配置和管理员目录；保留原测试命令名以沿用测试入口。
