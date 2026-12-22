# 面向最终用户的可选能力包重构计划

状态为实施中。用户安装预编译 Core 后可按需安装、启停、更新和回滚能力包。Agent 应用实现、Tera、数据库迁移和 LLM HTTP 执行已迁出默认 Core 生产依赖图。Host 统一处理 Worker RPC 信封和进程选择。Galgame 的常规文本与源同步局部重生成、分支计划保存和采用、剧本发布与编辑、素材执行、媒体绑定、音频发布、存档和 WebGAL 导出由同一个可选 Worker 处理。Linux 下 Core、AI Workflow、Manga、Video、Galgame、Agent、External Import 和完整离线的 `.deb` 与 `.rpm` 已通过临时签名验收。七个可选 Worker 已分别构建，并以已安装 Core 的共享库完成单包暂存。Video Worker 已负责帧提示词执行、参考媒体片段解析和导入记录创建，共享片段规划手工编辑，以及普通提示词编辑、删除和优化结果发布。Canvas Worker 持有图计划、探针与输出发布、视频生成登记与成片发布、抽帧与视频编辑的产物发布，以及导入素材的资产登记和音频发布事务。可选媒体剩余编排、独立在线升级的逐包实装、正式签名和跨平台安装仍待完成。

日期：2026-11-24

这份计划针对安装和使用 A4N 的最终用户。最终用户不接触源码、Rust、Cargo 或构建脚本，也不需要为了安装能力重新编译程序。发布流水线预先构建各平台的能力包，用户通过应用内的能力管理器选择、下载、安装、启用、停用、更新和移除能力。

截至 2026-11-23，代码已落地单一能力包 catalog、Worker/Service 子集校验、按能力集合生成发布工具清单和前端构建入口，以及默认 Core Server/Tauri 的 provider 编译隔离。`core` 集合保留平台、小说管理和导出三个基础用户能力，发布清单验证包含 24 个基础 Worker、1 个导出 Service 和 30 个工具。清单数量不代表已经测得最终发布体积。

### 实施状态与下一步验收

已接入的用户路径包括：设置页获取可安装功能包、安装、进度查询、取消后继续下载、更新、回滚和移除，以及对应的 Host API 和 CLI。设置页交互已在 1440 和 390 像素浏览器中使用 Mock native bridge 验证；该结果不等于真实签名包、数据库和进程的完整端到端验收。

- 官方 Core 按版本和平台从 `a4n-capability-registry` 分支读取一个签名快照。自托管的 `A4N_CAPABILITY_REGISTRY_URL` 支持 `.signed.json` 快照及独立索引和 `.sig` 文件。索引使用固定 Minisign 信任根，校验核心版本、目标平台、协议版本、有效期和依赖闭包。刷新拒绝旧时间戳和同一时间戳的内容冲突，下载或校验失败会返回错误。
- 在线索引的每个归档只声明一个 owner。安装器先安装依赖，复用相同版本的共享 provider，再安装用户选择的包。归档哈希和 Minisign 签名通过后才解包，包内 manifest 仍须独立通过签名检查。
- 便携包和原生安装器可用 `--offline-package-set` 指定离线交付集合。打包器从现有签名索引选出依赖闭包，只复制对应的归档，保留原索引和签名。Host 复核所选归属均在签名索引内，校验依赖闭包和文件是否齐全，可安装列表只提供所选能力。共享依赖只交付一份。
- core 自带能力在首次安装锁中记录为 `builtin`，不再随可选包复制或替换。在线能力包不能覆盖必装用户能力；基础应用更新仍由核心 updater 负责。
- 下载源在首次请求时绑定 operation_id，下载文件按 operation_id 隔离。续传校验 Content-Range；ZIP 解包限制总量、条目数量和路径，并保留普通可执行权限。安装复制和哈希校验使用固定大小缓冲区。
- PackageStore 的恢复、安装、移除和回滚使用同一文件锁。回滚快照跟随对应 bundle 保存，恢复该 bundle 的条目，保留其他包后续的变更。仍被回滚链引用的程序目录会保留。
- Server、Tauri 和 Runtime 启动时优先读取安装锁，并从已安装目录解析经过签名和哈希验证的 Worker/Service 文件。默认启动不再额外加入 manifest 闭包外的 media service。
- Sidecar 模式的 Service 配置初始均为 Disabled，只在启用包时解析地址、凭据和程序，不为停用能力预分配端口。ServiceManager 支持替换停止状态服务的配置。包启用前重新解析安装锁和二进制，排空并停止后将服务配置标为 Disabled；共享 provider 仍由现有引用检查决定是否可停。长期持有的九类 provider 访问端口在调用前读取当前配置，具体 HTTP Client 延迟创建，连接池继续共享。未安装或停用的服务返回 CapabilityDisabled，Sidecar 模式不切换为 Host 直接调用 LLM。外发权限按实际发送使用的同一连接快照再次核对，远端拒绝本地专用策略和 provider secret。
- 本地 Service 的程序版本已与核心程序版本解耦。健康检查核对服务身份、协议版本和能力合同版本，程序文件仍按发布清单或已签名包的 SHA-256 校验；删除了“本地 Service 的 Cargo 版本必须等于 Host”的限制，避免兼容的独立更新被误判为混装。协议和能力版本不匹配、文件被篡改仍拒绝启动或准入。
- 可选 Worker 的进程与 RPC 注册现在统一归 Host 的 PackageWorkerRegistry 管理。Server 和 Native 只预先启动 core 闭包内的基础 Worker；Agent、Canvas、Video、Manga、Lineage 和 ImportReview 在启用时解析当前安装程序、分配地址，健康与能力合同通过后才提供 RPC Client。同一个应用端口在每次调用时读取注册表，停用后不再保留启动快照。Worker 崩溃后重新验证程序并重启，不重放业务请求；停止失败保留进程句柄。Agent 回调使用当前进程凭据，优雅退出期间保留结果保存回调，进程停止后撤销旧凭据。
- 本轮已通过六类可选 Worker 的真实子进程场景，覆盖启动后安装集合变化、重复启用、合同不匹配、停用、独立版本更新、崩溃重启和回调凭据轮换；83 项 Sidecar 回归、4 项隔离数据库包策略回归、4 项 Native 进程测试和 18 项 Server 测试通过。创作验收工具已改为从 catalog 构建并启动独立 Control、Edge 和 Worker，不再用测试版 Server 扮演所有角色。开发夹具中的预装锁不代表生产签名安装已验收。
- 独立 35 个程序的 Linux 验收已通过供应商访问 29 项、灵感 CLI 6 项，以及灵感生成、完整项目、功能包启停三个真实 Chromium 场景。测试使用冻结源码、隔离数据库和 Mock provider，未调用真实模型。冻结结果保留 `matches_current_worktree=false`；与当前业务源码的差异为一处 Rust 格式换行，以及随后增加的服务/Worker 共用关停检查，后者已单独通过当前工作区 85 项定向回归。关停检查阻止后台启用重试在应用关闭或更新期间重新启动进程。该结果不等于最新工作区的整条浏览器链、生产签名安装、全部工作流或跨平台交付通过。

- 2026-12-01 使用当前源码重新构建 44 个 Linux Release 程序，并重新生成 Core、Novel、Media、Full offline 四组服务套件归档。当前源码 SHA 为 `111e5d804a7613189eeb56329b8b873a31e5476c41033b413c07d3ccbe853116`，证据见 `data/release-size-current2-20261201/verification.json`。四组都保持相同程序和前端，只比较未处理运行库与交付运行库：Core/Novel 文件减少 58,142,136 字节，gzip 归档减少 23,292,222 字节，缩减 17.09%；Media 文件同样减少 58,142,136 字节，归档减少 23,290,180 字节，缩减 14.48%；Full offline 文件同样减少 58,142,136 字节，归档减少 23,295,668 字节，缩减 12.19%。这个收益来自共享 Rust/数据库运行库去除编译器元数据和调试段，程序、前端和提示词字节没有变化。该测量仍不包含桌面主程序和原生安装器。

基础保存与可选索引已解耦。写作台首次保存使用的 `import_chapter` 归 NovelManagement，无须 Import Service；章节同步先完成本地后处理，未启用 RAG 时持久化等待索引的断点。Core 实际 CLI 的启动、严格诊断、首次保存、修订、导出和重启读取共 16 项通过，正文保存状态为 completed，索引仍为 pending。最新夹具不提供 prompts、ONNX 或可选 RAG 程序，结果在 `data/core-no-prompts-cli-final-20261123/report.json`；旧失败保存在 `data/core-runtime-closure-cli-v5-20261123/report.json`。均为 Linux 开发夹具。

当前项目公钥构建的 Server 和 Control 又完成 30 项 Core CLI 检查。隔离安装只包含基础小说、平台和导出闭包，验证登录、章节保存、导出、重启读取、重置和内容状态回退。见 `data/video-insert-preparation-20261203/core-verified/report.json`。

仍须完成的硬验收：

1. **可选业务编排移出 Core。** 默认 Server、Control 和 Tauri 的生产依赖图已排除 Agent engine 和 AgentApplication。Core 继续负责包准入、模型配置快照和 Host 命令路由，Agent Worker 处理需要 Agent 数据和租约的回调。Canvas、媒体等可选业务仍有编排随 Core 编译，Agent 的编辑器协作和项目操作仍有 Host 侧适配。
   漫画 Worker v4 已处理独立漫画来源准备、阶段产物读取、参考图绑定，以及按章节、页面、提示词或阶段删除。Host 通过已有的包进程注册表转发这些操作。删除事务复核工作流状态和删除范围，页面删除在事务内按当前分页计划确认目标已移出计划。
   `manga-record-v5` 接管手工保存阶段产物和编辑整页提示词。模型优化结果与生成后的自动参考图绑定也调用同一 Worker 保存。Core 删除旧编辑端口和 `stage_artifacts` 实现，漫画生成和续跑仍由 Core 编排。对外命令使用原有输入和输出。
   v4 实际复现分页记录提交后页面投影失败。v5 先锁定项目和章节内的漫画写入，再在同一事务保存分页、逐页内容和提示词投影。隔离 PostgreSQL 注入同样的页面写入错误，三份状态一起回滚，解除故障后可用同一请求保存。68 项实际媒体 CLI 检查通过，包含版本冲突、提示词优化、参考图生成和自动绑定。
   首版迁移使漫画 Worker 链接通用 JSON Schema 引擎。现在固定的预处理存档用同一组字段定义生成 Schema 和校验负载，继续校验事件引用。Linux 同配置开发对照中，Worker 从首版 45,716,656 字节降到 35,035,064 字节，通用引擎符号归零。相对 v4，Control 文件减少 205,792 字节，Worker 增加 2,048,120 字节，合计增加 1,842,328 字节。本批使用开发组合，完整 Release 安装器需重测。见 `data/manga-artifact-owner-20261205/verification.json`。
   `manga-record-v6` 接管生成分页及后续页级阶段的产物写入。Core 提交当前工作流和页面版本，Worker 在同一事务核对工作流、改编来源及受影响页面，然后写入阶段产物和页面投影。旧生成路径在提示词写入失败后仍留下分页产物。隔离 PostgreSQL 注入同样故障时，v6 同时回滚分页、逐页内容和提示词投影，续跑复用三个已完成的调用断点，新增模型请求为零。
   页面批量更新现在返回 PostgreSQL 实际保存的行。旧代码用内存时间戳构造响应，纳秒精度与库内微秒精度不一致，后续阶段会误报页面版本冲突。70 项实际媒体 CLI、30 项 Core CLI 和 6 项旧 Worker 合同拒绝与 Core 健康检查通过。漫画预处理、阶段编排、预览和断点选择仍由 Core 执行。升级需要配套的 Core 与 v6 Worker，已有项目和断点沿用同一数据结构。见 `data/manga-generation-owner-20261205/verification.json`。
   同配置 Linux 开发构建中，Control 减少 373,720 字节，漫画 Worker 增加 803,568 字节，两端合计增加 429,848 字节。迁移方法在 Control 中的 60 个可归属函数符号降为零，漫画 Worker 仍无通用 JSON Schema 引擎符号。完整离线安装器须按相同发布参数复测。见 `data/manga-generation-owner-20261205/elf-comparison.json`。
   `manga-record-v7` 接管运行前检查及首次、续跑请求预览，覆盖预处理、分页和页级阶段。Worker 核对权限、来源和断点，借用已有的 Worker 认证连接请求 Host 封装模型请求。Host 沿用当前用户和项目的模板与运行配置，返回原调用格式和指纹。生成和预览共用漫画领域合同，公开命令及数据库结构沿用现有版本。
   普通 LLM 断点与历史拍摄剧本断点复用同一解析器，普通入口拒绝剧本升级回执。漫画提取步骤用同一组字段约束导出模型 Schema 和复核已有结果，页纲按类型检查字段及连续页码。v6 与 v7 导出的十份模型 Schema 逐字节相同。71 项媒体 CLI、30 项 Core CLI、6 项 v6 拒绝与健康检查、227 项 Rust、Tauri 和前端合同检查通过。真实预览前后模型请求数、阶段产物和任务状态一致。
   Linux 开发版 Control 中可归属预检与预览的 82 个函数符号已移除。漫画 Worker 从包含通用 Schema 验证器和剧本升级代码时的 50,808,024 字节降到 38,763,632 字节，两者符号已归零。相对 v6，Control 增加 596,120 字节，漫画 Worker 增加 2,925,000 字节。本批证明了预检和预览的执行归属。漫画预处理及页级生成仍由 Core 执行，共用的漫画业务代码仍有两个链接消费者。见 `data/manga-inspection-owner-20261205/verification.json`。
   `manga-record-v8` 接管预处理、分页、逐页生成和续跑。Worker 核对编辑权限、当前任务与来源，复核并复用调用断点，在本地事务发布产物。分页与页面投影复用 v6 的事务，原先传输生成页面草稿的 RPC 已删除。Host 领取任务并绑定工作流，按当前项目渲染模型请求，执行模型调用及唯一一次输出纠正。Worker 返回经漫画规则校验的结果，Host 沿用通用模型断点事务保存结果与自定义内容文档。
   首轮 v8 由 Worker 保存模型输出断点，通用内容文档写入把 JSON Schema 引擎链接进 Worker，新增 3,965 个引擎函数符号。收回这部分保存后符号归零。相对 v7 的同配置 Linux 开发版，Control 的漫画执行符号从 381 降至零，文件减少 1,325,064 字节。Worker 增加 2,836,808 字节，两端合计增加 1,511,744 字节。见 `data/manga-execution-owner-20261205/elf-final.json`。
   隔离环境通过 71 项媒体、30 项 Core 和 6 项旧 Worker 拒绝与健康 CLI 检查，以及 246 项定向 Rust 测试，三个既有手动用例未执行。注入页面写入失败时，分页、逐页内容和页面投影一起回滚，解除故障后复用三个调用断点，新增模型调用为零。另验证并发分页、单页失败续跑、取消、输出纠正和自动成图。v7 与 v8 的十份模型 Schema 逐字节一致。回执见 `data/manga-execution-owner-20261205/verification.json`。
   仅包含 Manga 及其依赖的 Linux 组合通过 16 项 CLI 检查，从导入正文、预处理和采用改编计划走到保存每页成图。交付清单无 Canvas、Video、Agent、RAG、Embedding 或外部导入程序。见 `data/manga-execution-owner-20261205/manga-only/report.json`。
   `manga-record-v9` 为每次模型调用保留一个跨进程编号。Host 持有组装后的模型请求，只把原有断点指纹送给 Worker。Worker 核对断点后回复生成或跳过，并在同一调用中返回业务校验结果。删除了完整请求快照回传、请求反序列化及页级追踪的重复复制。Host 按当前项目、章节及工作流封装模型请求，断点和成片记录沿用原指纹格式。
   漫画生成、参考图和作品读取均不使用 FFmpeg Sidecar。Manga 闭包已移除 `media-runtime`，保留文字、图片和项目来源依赖。仅安装该闭包的夹具通过 16 项 CLI 检查并保存成图。完整包仍包含视频和 Canvas 所需的这一归档。对照的 Linux 签名归档为 1,374,122 字节。
   v9 通过 71 项媒体、30 项 Core、6 项旧 Worker 拒绝与健康检查、22 项同库升级检查和 109 项定向 Rust 测试。升级夹具在 v8 保存事实与视觉断点后触发语音阶段失败。配套升级 Host 与 Worker 后，v9 复用两项断点，只调用语音和综合模型。两轮各 529 次模拟漫画模型请求在归一化随机立绘文件名后逐项一致，十份输出 Schema 逐字节一致。同配置开发版的 Control 和 Worker 合计减少 156,008 字节。回执见 `data/manga-model-session-20261211/verification.json`。
   选装漫画后，独立项目此前仍要调用 Canvas Worker 保存和读取文本素材。三个文本资产操作现在由核心项目 Worker 提供，漫画、Canvas、其他媒体工作区和外部导入共用该入口。新的安装库也会加载与 Canvas 拆分状态匹配的项目身份规则，已有库通过新增迁移修复旧触发器。对外命令参数和创作数据的表结构沿用原合同。
   Linux 临时签名夹具已验证只安装漫画及其依赖时能准备独立来源，真实 Chromium 通过已安装的漫画模块读取文本素材。停用、卸载、重装、Worker 强制退出及 Host 重启均验证来源身份和正文哈希。旧创建失败与签名夹具调试记录保存在 `data/manga-record-boundary-20261202/`。
   同批通过 214 项 Rust 定向测试和默认 Tauri 编译检查。补齐导入和向量能力的夹具通过 40 项安装与运行检查、64 项 Mock 媒体业务检查，覆盖参考图增删、产物投影、断点和按页或按章删除。旧数据库升级验收保留了已有项目行，并重新允许创建独立漫画。证据见 `data/manga-record-boundary-20261202/verification.json`。Core 编译图门禁从能力清单计算可选 Worker 集合。
   视频时间线的读取、原生片段同步、插入稿提交、移动和删除已集中到独立 Video Record Worker。视频预览和批量生成准入从 Worker 读取已保存的时间线快照，预览期间不创建时间线或修改版本。时间线命令继续使用原有的用户 API，内部 Worker 合同升级为 `video-record-v6`。草稿生成在 Host 复用现有任务和断点，章节摘录、相邻片段与用户要求作为一份必需上下文传给模型。
   签名选装复现了视频工作区无法读取派生章节。章节快照 Worker 原归 `lineage-view`，视频、漫画和 Galgame 实际也要读取快照。四个功能包现在共用 `source-snapshot-reader`。章节索引和单章正文按项目权限及 Worker 状态准入，谱系批量读取仍由 `lineage-view` 管理。包合同升为 v6。旧安装锁缺少新依赖时会撤销相关可选包的安装记录，保留程序文件和项目数据，重新安装后可继续工作。
   Linux 临时签名夹具通过 38 项检查。只选装视频及其依赖即可在真实 Chromium 中加载签名模块、进入导演工作区并读取派生正文。视频与谱系查看使用同一快照 Worker，任一包仍启用时保持进程，均停用后停止。移除、重装与重启均保留时间线和章节。Core 和完整集合的工具清单均无增项。证据见 `data/video-timeline-worker-20261203/snapshot-reader/e2e/report.json` 和 `data/video-timeline-worker-20261203/snapshot-reader/composition.json`。
   502 项 Rust 定向测试、默认 Tauri 编译和 28 项导演 CLI 检查通过。导演场景用导入后的项目副本验证时间线，覆盖草稿一次模型请求、幂等提交、过期版本拒绝、只读预览、移动和删除。现有项目族归档格式会拒绝带时间线绑定的媒体记录。漫画断点验收改为核对本次 Generation Task 后再读取最新工作流终态，22 项复验通过。证据见 `data/video-timeline-worker-20261203/director-v4-focused/director.json` 和 `data/video-timeline-worker-20261203/checkpoints-focused/checkpoints.json`。
   `video-record-v7` 将插入片段草稿准备也交给视频 Worker。它读取章节正文、时间线和参考图，确定视觉锚点与工作流模式，生成与提交共用的断点指纹。查找共享片段规划与准备模型材料使用同一正文哈希。Core 经现有 Worker 注册表取得模型材料和原格式指纹，继续使用通用任务租约、工作流断点、模型调用和进度事件。其他视频生成阶段仍随 Core 编译。
   `video-record-v8` 由同一视频 Worker 校验单条预览、单条生成和批量生成的提示词归属、当前片段规划、插入项和执行身份。Worker 根据已保存的帧提示词及续接来源选择参考图，批量校验复用同一章节的正文指纹及规划索引。预览可传入编辑区未保存的参考图变更，响应使用变更后的图 ID，数据库记录保持原值。Core 接收已核对的记录和图 ID，继续管理任务、配置、媒体传输和模型调用。视频包和 Core 使用配套的 v8 Worker，发布集合没有新增程序。
   v8 的隔离回归通过七组 CLI 和真实 Chromium 创作链，导演组通过 32 项检查。批量提示词 ID 重复时，公开命令在创建任务前返回不可重试的参数错误，Mock provider 日志中的请求数不变。另有签名实装夹具的 51 项检查通过，覆盖安装、签名模块加载、派生正文、视频版本冲突及删除后文件回收。回执见 `data/chapter-video-preparation-20261203/director-admission-checked/report.json` 和 `data/chapter-video-preparation-20261203/signed-sidecar/run/report.json`。两份回执使用临时信任根和各自的冻结程序。
   `video-record-v9` 将成片素材选择、采用校验、排序和衔接片段的插入位置校验迁入同一个视频 Worker。混合成片以同一次读取的片段规划同步时间线并核对采用关系。预览、缓存读取和推送共用 Worker 返回的有序片段，删除跨进程读取原始时间线快照的接口。Core 在收到衔接片段准备结果后创建记录，并继续处理本地文件和成果保存。
   Linux 的预装闭包夹具通过 34 项导演、19 项独立视频及 30 项 Core CLI 检查。混合成片核对拼接顺序、缓存、推送前缀、拒绝后记录数和追加后缓存失效。独立视频组合核对无关账号无权读取成片，以及停用后重新启用仍可读取原缓存。Core 在握手时拒绝 v8 Worker，随后仍能正常响应健康检查。默认 Tauri、Control、Server 编译检查和 227 项 Rust 定向测试通过。见 `data/video-assembly-worker-20261204/verification.json`。
   视频记录读取、更新和片段采用由同一 Worker 实现。Host 的删除入口原先经共享 trait 对象调用，导致虚表把旧更新和采用分支一并链接。删除入口已直接调用现有清理编排，权限、索引和文件清理沿用原流程。
   `video-record-v10` 将成片后处理的版本选择、编辑权限、来源校验和记录创建放进同一个视频 Worker。准备阶段返回已校验的基底和来源，Core 读取文件及探测后回传文件事实。Worker 创建记录时在事务中重新读取基底版本，拒绝探测期间已过期的计划。实际 Linux 隔离组合通过 25 项视频 CLI、35 项导演 CLI、8 项旧合同拒绝及 205 项 Rust 测试。`nm` 确认新 Control 中已无迁出的编排符号。回执见 `data/video-postprocess-worker-20261205/verification.json`。
   `video-record-v11` 将成片推送的片段选择、批次预留及同意、撤销和拒绝交给同一视频 Worker。旧 Core 在首个批次完成前查不到它的预留，并发请求因此用相同片段各写入了批次 1。Worker 在项目写事务中读取当前时间线和推送记录，只允许一个渲染中的批次。Core 用 Worker 返回的片段执行文件校验、音轨探测和渲染，推送无需重复准备完整预览。输入缺失或输出探测失败会回收这次预留。实际开发组合通过 22 项并发及故障检查、36 项导演、8 项旧合同拒绝和 30 项 Core CLI 检查，另有 245 项 Rust 测试通过。原 Control 中相关的 34 个符号在新 Control 中均已移除。见 `data/video-push-owner-20261205/verification.json`。
   `video-record-v12` 将已保存片段执行方案的编辑交给同一个视频 Worker。草稿读写和已保存方案编辑共用现有 RPC 客户端，Core 移除了草稿转发对象和直写路径。Worker 复用参考图读取的项目编辑权限及素材范围校验，事务继续复核当前规划并保存方案。隔离 Linux 组合通过 36 项导演工作流、8 项旧 v11 拒绝及 Core 可用性检查、30 项 Core CLI 检查和 210 项 Rust 测试。CLI 验证保存的时长进入后续提示词和实际 Mock 视频请求。默认开发版 Control 中该实现的 13 个命名符号减至零。见 `data/video-recipe-owner-20261205/verification.json`。
   `video-record-v13` 将片段规划、三种帧提示词和四种最终提示词的请求材料拼装迁入同一个 Worker。四种最终提示词共用一套构造逻辑。Core 用现有项目模板渲染端口提供规则并渲染 Worker 返回的材料，随后从同一请求内容计算断点指纹。隔离 Linux 对照中，v12 和 v13 均通过同一组 40 项导演检查，八种提示词的 18 次 Mock 模型请求体一致。另有 285 项 Rust 测试、30 项 Core CLI 和 8 项旧 v12 拒绝及 Core 可用性检查通过。见 `data/video-prompt-context-owner-20261205/verification.json`。
   开发版 Control 的拼装与投影命名函数由 213,269 字节降至 11,348 字节。最初的 RPC 让 Worker 为整份镜头结构实例化一套 JSON 解码。改为传现有镜头投影、已校验时长与画幅后，该解码符号在 Worker 中消失，同版 Worker 文件比原型减少 675,696 字节。相对 v12，最终 Control 文件减少 235,864 字节，Worker 文件增加 1,006,392 字节，两者合计增加 770,528 字节。此批未构建 v13 Release 安装器。见 `data/video-prompt-context-owner-20261205/elf-comparison.json`。
   `video-record-v15` 负责生成插入片段草稿所需的上下文包、持久指纹和业务输出校验。Worker 按绑定的生成任务核对用户、项目和工作流状态，再从持久指纹读取语言约束。首次生成和断点恢复使用同一校验入口。Core 继续使用已有任务绑定、模板渲染、模型流、单次纠正和断点提交。
   在隔离 PostgreSQL 中，v14 写入模型断点后注入工作流终态写入失败。以同一项目数据库升级配套 Host 和 Worker，以相同输入发起新尝试。v15 从失败运行继承并校验原指纹和模型结果，零新增模型调用，草稿随后正常提交时间线。旧运行的历史断点继续保留。验证记录见 `data/video-inserted-workflow-owner-20261211/upgrade-resumable/director.json`。
   初版让 Worker 写入通用工作流绑定事务。其他视频提示词仍需在 Core 使用该事务，两端同时链接时 Worker 增加 2,984,424 字节。保留 Core 的通用绑定后，Worker 比初版减少 2,581,832 字节。相对 v14，同配置 Linux 开发版 Control 减少 1,433,768 字节，Worker 增加 402,592 字节，合计减少 1,031,176 字节。插入片段解析函数已从 Control 消失，首次请求及唯一一次纠正的 Mock 请求体逐项一致。见 `data/video-inserted-workflow-owner-20261211/comparison.json`。
   最终 v15 程序通过 41 项导演流程、38 项同库升级、30 项空装 Core 及 8 项旧合同拒绝检查。286 项定向 Rust 测试通过，1 项既有用例忽略。回执见 `data/video-inserted-workflow-owner-20261211/verification.json`。
   `video-record-v16` 接管共享片段规划的模型输出、已发布片段复用、旧断点和手改校验。逐镜头请求只携带校验所需的导演约束、人物、来源和节拍。汇总沿用各镜头已经校验的类型化结果，按剧本顺序编号，删除整章重新序列化和解析的步骤。Core 保留逐镜头调度、模板渲染、模型流、单次纠正、断点提交及结果事务。
   v15 与 v16 的同一组 41 项导演回归中，Mock 收到的 50 次完整请求逐项一致，含片段规划的输出 Schema。同库升级夹具在 v15 保存第一个镜头断点后拒绝第二个完成写入，配套替换 Host 和 Worker 后继续原工作流。首个镜头的断点 ID、指纹、结果和执行方案保持一致，续跑只提交未完成的第二、第三个镜头。
   v16 初版为完整镜头类型和规划结构新增了反序列化实例。收窄镜头字段并复用 Worker 的 JSON 值解码后，两程序合计比初版减少 980,968 字节。相对 v15，同配置 Linux 开发版 Control 减少 145,792 字节，Worker 增加 614,808 字节，合计增加 469,016 字节。Core 中原片段解析相关的 12 个命名符号降至 0。见 `data/video-segment-plan-owner-20261211/comparison.json`。
   v16 另通过 30 项空装 Core、8 项旧 Worker 拒绝、286 项定向 Rust 检查和生成合同门禁，1 项已有 Rust 用例忽略。回执见 `data/video-segment-plan-owner-20261211/verification.json`。
   `video-record-v17` 接管首帧、边界帧、分镜和四种最终视频提示词的模型输出解析与规范化。Core 继续渲染模型请求、执行一次纠正并保存断点。恢复旧断点时，Core 将原始结果交给 Worker 复核，再对照原有指纹和保存内容。首帧断点保留单元素数组，最终提示词保留原有字段结构。
   最终提示词汇总之前会复核所有结果，聚齐后再执行一次同样的校验。现在生成结果通过 Worker 校验后直接进入汇总。复用的历史最终提示词集中送给 Worker 校验一次，来源参数只传溯源编号和导演来源标志。
   同配置 Linux 开发版的 Control 中原校验模块 103 个命名函数降至零，文件减少 437,464 字节。Video Worker 增加 1,115,328 字节，两程序合计增加 677,864 字节。v16 和 v17 各通过 41 项导演 CLI 检查，51 条完整 Mock 请求逐项一致。见 `data/video-prompt-output-owner-20261211/comparison.json`。
   隔离 PostgreSQL 分别在分镜帧和分镜最终提示词的模型断点落库后注入发布失败。配套更新 Host 与 Worker 后，同库重试复用原工作流、断点 ID、指纹及结果，两次续跑均无新增模型调用。另通过 30 项空装 Core 检查和 8 项旧 Worker 拒绝与 Core 可用性检查。见 `data/video-prompt-output-owner-20261211/upgrade-frame/director.json` 和 `data/video-prompt-output-owner-20261211/upgrade-final-confirmed/director.json`。
   440 项定向 Rust 测试、生成合同、模型调用登记和架构门禁通过。历史提示词的对白溯源与当前片段不一致时，Worker 明确拒绝复用。回执见 `data/video-prompt-output-owner-20261211/verification.json`。
   `video-record-v18` 负责发布共享片段规划、帧提示词和最终视频提示词。Worker 在同一事务校验项目编辑权限、用户及项目生命周期、工作流归属，再保存提示词和生成记录。发布请求只传一次模型消息，持久化回执从完整请求恢复 `rendered_messages_json`。Host 保留调用断点和阶段调度。
   471 项定向 Rust、41 项导演 CLI、30 项空装 Core 和 8 项 v17 拒绝与 Core 健康检查通过。51 条 Mock 请求逐项一致。生成记录写入失败时，提示词回滚。分镜帧从 v17 升到 v18 后继续，最终视频提示词在 v18 重试，两次均复用同一工作流和断点，没有新增模型调用。见 `data/video-prompt-publication-20261212/verification.json`。
   同配置开发构建中，Control 的 35 个数据库同步符号消失，文件减少 628,728 字节，视频 Worker 增加 1,788,304 字节，合计增加 1,159,576 字节。删除重复消息字段使两端合计再少 3,168 字节，直接减少发布时的消息传输。Core 中约 1.18 MiB 的视频提示词编排函数体仍待迁出。发布体积和共享库兼容性见第 11 节。
   `video-record-v19` 接管视频提示词的素材选择和项目上下文投影，沿用当前任务已读取的正文、摘要和分析。Worker 核对编辑权限、章节归属及参考图片范围，排序章节素材和角色、场景、道具参考图。章节校验同时返回章号，蓝图查询只读提示词所用的六列。最终提示词的参考图 ID 及顺序相同时沿用本次素材，参考图变化时按原规则重新选择。Host 继续生成正文片段索引、提交模型请求、调度工作流阶段。
   最终 v19 通过 562 项定向 Rust、41 项导演 CLI、42 项同库升级、30 项 Core、8 项旧 Worker 拒绝与健康检查。51 条实际 Mock 请求逐项一致。同库复验在 v18 保存模型调用断点后触发发布失败，v19 复用工作流 ID、断点 ID、指纹和结果，没有新增模型调用。见 `data/video-prompt-materials-20261212/verification.json`。
   同配置 Linux 开发构建中，旧素材投影和查询的 127 个命名函数符号从 Control 消失。Control 文件减少 365,568 字节，Video Worker 增加 1,017,744 字节，合计增加 652,176 字节。此批测量包含同一工作区的画布迁移事务和读取投影调整，独立可归属的函数范围见回执。
   隔离 PostgreSQL 记录同一组导演场景的实际 SQL。完整章节查询从 180 次降至 138 次，场景素材候选查询从 25 次降至 19 次。两轮各 51 条 Mock 请求一致。计数覆盖整条测试场景，包括启动和其他章节读写。
   v11 的默认 Linux 开发版 Control 仍链接 `a4n_orchestrator::video::prompts` 的 1,715,789 字节文本符号和 `a4n_orchestrator::manga::pipeline` 的 737,259 字节文本符号。启动装配将视频提示词和漫画流水线的请求拼装及执行入口绑定到进程内应用，运行时选装只改变准入，编译和链接仍会保留这些入口及其实现。后续优先收敛这两条执行链，并用 Release 安装器验证交付字节。符号按默认开发版中直接归属模块的函数范围统计，见 `data/video-push-owner-20261205/control-media-symbols.json`。
   迁移回归到 Worker 时复现了视频编辑和收藏被误判为并发冲突。Worker 返回 RFC 3339 时间，页面原样提交，数据库此前只比较无时区的时间字符串。数据库现在也接受 API 返回的原值，继续拒绝过期版本。Worker 与 Host 共用一份视频摘要投影。Linux 临时签名组合通过 51 项隔离检查，包含真实 CLI 连续更新、版本冲突拒绝和删除后的后台文件回收。见 `data/video-insert-preparation-20261203/video-version-cli/run-verified/report.json`。
   普通优化已用核心生成任务的持久来源跳过 Agent 存储；删除全部 Agent 表后的问答、工具读取和提案保存通过。`start_visual_plan_prompt_generation` 和 `start_image_generation` 已在核心 reservation 保存 Agent 来源，Worker 绑定父执行成功后才派发。Director 镜头描述已接入 Canvas 共用的模型预占和回执协议；图片与其他媒体的预算覆盖仍须完成，不能用绑定或文本链路成功推断全部费用已计入父 Agent。
   Prompt Service 持有 Tera、模板目录和版本实现。Core 负责项目权限、覆盖版本和创作资料绑定，将解析后的定义及绑定变量交给 Prompt Service。默认 Tauri、Control 与 Prompt Service 同批构建时，Core 的 normal/build 依赖图也不再包含 Tera。
   LLM 请求编码和输出格式准备集中到现有 `a4n-llm-provider-contract`。Core 的成本快照与网关实际发送共用 Chat Completions、Responses、Anthropic Messages 和 Gemini 四种请求编码。连接、重试和流解析由独立网关持有，只有显式内嵌开发 profile 也会链接 `a4n-llm-http`。Nightly 共用 Core 生产依赖图门禁，检查 Runtime、Server、Control 和 Tauri。Web 和 Native 共用的命令路由已接通成本记录的请求详情，继续由原应用端口执行权限检查。
   Linux 普通文字组合通过 46 项 CLI 检查，临时签名选装通过 49 项，分别另通过 15 项提示词定义检查。成本快照与 Mock 实际收到的连接测试及文本草稿请求体相同，停用文字能力后已有快照可查，无项目访问权的普通账号被拒绝。无 Embedding 的文字测试直接使用文字模型夹具。回执见 `data/llm-http-boundary-20261203/text-final/report.json` 和 `data/llm-http-boundary-20261203/signed-final/report.json`。
   桌面更新预检原先直接调用迁移库。预检通过迁移注册表枚举待执行项时，桌面程序会同时链接各项迁移的实现，而安装包本身已携带独立迁移器。现在桌面调用同一个迁移器的 `preflight-update` 命令，双方共用仅依赖 Serde 的预检合同。迁移器以只读查询检查 schema 和数据迁移状态，空库返回待执行的 schema 清单。Core 的生产依赖门禁也检查迁移实现。
2. **运行中安装和启停闭环。** Linux 临时信任根夹具通过了签名依赖安装、64 KiB 处 Range 续传、独立 Agent 执行、重启、离线移除后重装、单包更新和显式回滚。旧 `vector-provider` 锁在恢复时撤销过时签名对应的条目，保留旧文件和业务数据，相关能力需重新安装。隔离数据库覆盖回滚文件已切换但尚未写入终态的恢复。实际 CLI 还验证了损坏更新无法启用、回滚恢复旧版以及旧 Worker 再次健康启动。生产签名更新后的真实断电恢复仍待验收。Agent 回调采用当前进程凭据，停止阶段留出已有工作的结果回执。
   媒体回归曾复现项目先提交清理、再调用停用的 RAG、最后卡在重置状态。小说、Galgame 和自由创作的重置现在同事务提交清理、恢复项目可写、递增内容版本并登记索引失效。删除正文、大纲或蓝图的状态回退沿用同一记录，项目状态 Worker v4 已移除提交后请 Host 清理 RAG 的返回字段。显式同步会清理旧集合，失败或中断时保留重建要求。检索前检验索引状态，返回结果前复核内容版本。向量写入也在数据库项目锁内复核版本。RAG 进程向排队请求立即报告已接收，断开连接的排队请求不再进入写入，持锁写入会继续完成。
   Core 的 28 项 CLI 检查覆盖了重置、重启、新章节保存和状态回退。隔离 Qdrant 的 54 项 CLI 检查覆盖了已有索引时停用 RAG、重置、重新启用、拒绝旧索引和显式恢复。另有 110 项定向 Rust 检查和真实 RAG 进程回归通过。原始失败和中间进度回归保留在验收目录。跨主机延迟请求及进程中断后的全部交错仍需验证。见 `data/project-reset-optional-rag-20261202/verification.json`。
   Canvas 与 Video 共用视频服务。只安装 Canvas 及其依赖时，旧 Control 创建视频队列任务会因 `package_id=video reason_code=not_installed` 失败。视频提交、轮询和裁剪现在写入 Canvas 任务作用域，持久化准入和停用排空共用同一份能力包声明。隔离 PostgreSQL 的 13 项测试覆盖共享任务归属、关闭新任务准入及排空记录。新版 Control 的独立 Canvas 组合通过 57 项 CLI 检查，生成和剪辑均返回可播放的 MP4，停用后新任务不可用，重新启用后可继续播放原成果。新版 Core 和文字组合另通过 30 项和 46 项。回执见 `data/capability-workload-20261203/verification.json`。
   Canvas 停用排空现在覆盖整条已准入的工作流。旧程序在首个视频提交后直接返回停用完成。新程序等待同一工作流完成视频生成和裁剪，期间拒绝新运行。独立 Canvas 组合通过 60 项 Linux CLI 检查。另一次运行在第一节点保存后强制退出 Control，重启接续同一停用操作，重新启用后从裁剪节点续跑。已保存视频哈希一致，Mock 供应商提交数为一次。见 `data/canvas-workflow-drain-20261204/verification.json`。
   Linux Release 签名向量组合复现了 `local stop` 返回时 Qdrant 仍在退出。Unix Server 现处理退出信号，依次关闭入口、Control 和基础 Worker，使 Control 有机会等待 Sidecar 结束。用新 Server 和同批签名归档复验，99 项隔离 CLI 和 18 项 Server 测试通过。Qdrant 日志记录四次优雅关停，本次 12 次向量请求均发往 Mock。回执见 `data/server-package-shutdown-20261205/verification.json`。
   视频推送沿用已有记录状态参与功能包排空。预留在同一事务锁定包准入，停用流程读取正在渲染的批次，关闭新请求并等待批次结算。隔离 CLI 在 FFmpeg 暂停时实际发起停用，确认原推送成功后停用才完成。另一次在渲染期间终止 Control，监督进程重启后原批次标记为中断，用户可以重新推送。回执见 `data/video-push-owner-20261205/restart/report.json`。
3. **前端安装后加载。** `/meta/frontend-modules` 声明已启用模块的路由和设置面板入口。发布工具按能力集合构建单文件 `frontend/<module>/module.js`，内联样式和静态资源，并与 Core 共享 React、路由、I18n、对话框、通知、认证存储及任务状态。Host 通过认证 API 或 Native IPC 返回已校验模块，Tauri 远程模式用本机固定公钥再验签。默认前端不含 Video、Canvas、Manga、Galgame、Agent 页面及 Agent、提示词设置面板。跨平台实际安装及其余能力设置拆分仍待完成。
   完整创作夹具加入临时签名的视频模块后，七组 CLI 和真实 Chromium 流程均通过，覆盖灵感、蓝图、大纲、章节、分析和导演成片。CLI 与浏览器回执见 `data/video-insert-preparation-20261203/director-final/report.json`，采用冻结业务源码、临时信任根、隔离数据库和 Mock provider。
   共享文本素材的草稿和请求预览归 AI Workflow，文件导入归 External Import。面板查询 Host 的命令可用性，在功能包状态变化和窗口重新聚焦时刷新。草稿请求在读取项目素材或渲染 Prompt 前校验编辑权限。Linux 临时签名的漫画安装中，Chromium 实际生成并保存了素材新版本，随后安装并启用 External Import、导入文件、再停用。整个流程未安装 Canvas，390、1024 和 1440 像素下页面横向溢出均为零。见 `data/text-material-capability-20261202/browser2/report.json`。
4. **真实交付验收。** Linux Release 服务套件的 Core/Novel/Media/Full 同源比较见 `data/release-size-current2-20261201/verification.json`。默认 Native 拓扑比附带本机 HTTP 的拓扑小 53.54 MiB，两种拓扑均通过解包启动。下一批用同一压缩参数测得 Native Core 为 106.96 MiB，完整离线为 190.59 MiB。临时信任根夹具通过真实 WebKit 设置页的 28 项安装和启用检查，启动 16 个可选子进程，并通过 IPC 读取 5 个签名前端模块。生产签名和其他平台实际安装仍待验收。
5. **能力依赖的粒度。** `ai-workflow` 和 `image-generation` 可分别交付。两种安装集合的生成、停用和重新启用已通过。原始图像请求直接发送最终提示词，由模板或 LLM 生成提示词的流程仍依赖文字能力。向量索引、API Embedding 和本地 Embedding 分别安装。RAG 可以消费客户端预计算向量，ONNX 仅由本地 Embedding 归档交付。缺少默认模型对应的后端时，正文保存完成本地后处理并保留待索引断点。包合同 v5 增加 `qdrant-local`，由该包交付官方 Qdrant 程序。已配置外部 Qdrant 的部署可单独安装 RAG。选择本机存储时，RAG 启用后启动并监督 Qdrant，停用后回收进程。Linux 已用临时签名从 Core 验证两种部署。远程桌面模式的设备侧推理及其他平台实际安装仍待验收。

以上项目未通过前，不将本次重构标为完成，不承诺完整包已大幅缩小。

## 1. 目标和边界

目标运行模型是“核心应用 + 可选能力包 + 独立进程”。现有 Worker、Capability Sidecar、HTTP/RPC 合同和进程监督继续保留。重构改变能力的交付、发现和组合方式，使用户只安装自己需要的能力。

核心应用负责登录、权限、项目基础数据、包管理、更新、进程监督、合同校验和基础 UI。能力包负责自己的业务进程、前端模块、资源和迁移。能力包由 CI 预编译为目标平台产物，用户只下载匹配平台和核心版本的归档。

这份计划覆盖三种交付场景：

- 在线桌面安装：先安装核心应用，用户按需下载能力包。
- 离线交付：发布者将核心应用和用户选择的能力包组合成一个离线归档，包内仍保留独立能力边界。
- 远程 Host：服务器管理员通过同一套能力包协议安装和管理 Host 能力，Web 客户端只读取能力清单和状态。

完整的 44 个程序仍可由发布流水线构建，但它们不再默认全部进入最终用户的安装包。

这份计划只有三个硬验收目标：

1. 核心包不包含未选择能力的 Worker、Sidecar、前端模块和专用运行库。
2. 未安装或未启用的 Worker 不启动，核心 Host 不构造对应 Client。
3. Worker、Service、命令、任务和前端模块的归属只有一个 manifest 来源，不再保留多处启发式映射。

不把 Rust 动态 ABI、全量重写业务流程或新建一套与现有 PackageLifecycle 平行的状态系统列为前置工作。先切断全量交付和全量装配，再接入预编译能力包。

## 2. 当前代码已经具备的基础

仓库已经实现了逻辑功能包、依赖和停用排空流程，这些代码应当作为重构基础：

- a4n-api-contract::package 定义用户 PackageId、依赖、状态、原因码和 Host API 合同；包合同 v3 新增 `image-generation`，当前共有 13 个用户能力：crates/host/a4n-api-contract/src/package.rs。
- a4n-orchestrator::context::package 负责包准入、依赖检查、命令可用性、工作排空和服务归属：crates/host/a4n-orchestrator/src/context/package.rs。
- a4n-db::package 持久化 Host 包状态、生命周期操作、用户隐藏偏好和排空快照：crates/platform/a4n-db/src/package.rs。
- Runtime 启动时读取已启用服务并按包启动或停止 managed Sidecar：crates/host/a4n-runtime/src/state/app/bootstrap.rs、crates/host/a4n-runtime/src/actions/package.rs。
- 前端已经有功能包状态面板和生命周期轮询：frontend/src/pages/settings/admin/PackageSection.tsx。
- 进程 catalog 已声明 Service、Worker 的合同版本、能力版本、依赖、迁移和数据范围：crates/process/a4n-process-catalog/service-catalog.json、worker-catalog.json。

这些基础解决了“能力是否允许执行”和“停用时如何安全排空工作”，没有解决“能力文件是否已经安装”和“用户如何获取能力文件”。

## 3. 当前架构的根因

本节记录重构前的根因与基线证据；已实施的变化、最新验收与剩余问题集中在第 6 节和第 11 节。

本节记录重构前的结构和证据。实施后的能力边界及验证结果以开头状态和第 6 节为准。

### 3.1 逻辑包状态和文件安装状态被混在一起

initialize_package_states 先为 catalog 中的全部包创建状态行，再根据 ServiceManager 是否配置了服务推导 installation_state：crates/host/a4n-orchestrator/src/context/package/mutations.rs。普通 Sidecar 发布包中，服务通常都随包存在，因此所有能力都会被标记为已安装。

PackageInstallationState::Missing 表示“当前服务配置不可用”，不是一个独立包仓库中缺少经过校验的能力归档。它没有记录包版本、目标平台、文件路径、校验和、签名、来源或安装事务。

重构后必须分开：

- installation_state：文件是否存在、版本是否匹配、完整性是否通过。
- host_state：能力是否允许执行。
- health：能力进程当前是否健康。
- lifecycle：安装、更新、启用、停用、移除操作的持久化进度。

### 3.2 当前生命周期只有 enable/disable

PackageLifecycleAction 只有 Enable 和 Disable：crates/host/a4n-api-contract/src/package.rs。start_package_lifecycle 只启动或停止已经存在的服务，缺少下载、验证、安装、更新、卸载和回滚。

前端包面板也是管理员生命周期控制面板。start_package_lifecycle 要求 ManageSettings 管理员权限，用户偏好只控制隐藏显示，而不是安装能力：crates/host/a4n-orchestrator/src/context/package/mutations.rs、frontend/src/store/packagePreferences.ts。

### 3.3 发布清单只筛选运行服务，没有筛选交付文件

ReleaseManifest::selected_service_names 能够根据发布 manifest 选择哪些 Service 启动，但 build-tauri-bundle.sh 仍把 release-tools.json 中的全部工具写入 bundle.externalBin：crates/process/a4n-process-catalog/src/release.rs、scripts/dev/build-tauri-bundle.sh。

当前 manifest 是“已打包文件的校验清单”，不是“用户选择能力后的安装锁文件”。因此未启用的 Worker、Sidecar、共享库和资源仍然随安装包分发。

### 3.4 Host 的编译图仍然包含全部能力

a4n-host-assembly 在初始化时直接构造 Agent、Blueprint、Outline、Canvas、Profile、Project、Chapter、Workflow 等所有 Worker Client：crates/host/a4n-host-assembly/src/lib.rs。a4n-runtime 也直接依赖多种具体 provider 和能力实现。

这会造成两个结果：

1. 即使用户没有安装某项能力，核心 Host 仍然包含对应合同、客户端和部分实现。
2. 能力包只减少安装文件，暂时不能减少核心 Host 的编译依赖。

第一阶段先解决最终用户的安装包体积；后续阶段再把 Host 的具体能力适配器移出核心编译图。

### 3.5 进程 catalog 是全局编译期清单

service-catalog.json 和 worker-catalog.json 使用 include_str! 嵌入 a4n-process-catalog，ServiceManager 默认读取完整 catalog：crates/process/a4n-process-catalog/src/catalog.rs、crates/host/a4n-runtime/src/sidecar_clients/service_manager/specs/catalog.rs。

catalog 现在同时承担了进程发现、发布清单、服务归属和运行时默认值四种职责。它应拆成：

- 发布流水线使用的全量构建库存。
- 能力包自身携带的运行 manifest。
- 核心 Host 读取的已安装能力索引。

### 3.6 整体应用更新和能力更新没有分层

Tauri updater 当前只处理整套应用归档：frontend/src/pages/settings/about/AppUpdatePanel.tsx、crates/host/a4n-tauri/src/commands/updates.rs。没有能力索引、能力归档下载、签名校验、原子安装和单包回滚流程。

### 3.7 Worker 目前完全绕过功能包准入

这是当前最直接的架构冗余：

- crates/host/a4n-server/src/server/worker/catalog.rs 的 catalog_worker_specs 直接遍历完整 worker-catalog.json，生成 30 个 WorkerSpec。
- crates/host/a4n-server/src/server/startup/foundation.rs 将全部 WorkerSpec 交给 start_managed_workers，启动过程没有读取已启用功能包。
- crates/host/a4n-tauri/src/server_process.rs 的 NativeWorkerSettings::prepare 也直接遍历完整 Worker catalog，Native 模式仍准备全部 Worker。
- crates/host/a4n-host-assembly/src/lib.rs 无条件构造全部 Worker Client，并将它们全部注入 ApplicationPorts。
- Runtime 的 enabled_services 只影响 capability service；它不会过滤 Worker，也不会减少 Worker Client 的编译图。

因此当前停用 manga、video 或 agent 只会关闭部分 Service，相关 Worker 仍可能被启动，相关 Client 仍然编译，相关二进制仍然进入发布包。功能包状态和进程清单之间没有真正的选择边界。

### 3.8 30 个 Worker 的当前归属证据

下表以三处现有事实交叉得到：worker-catalog.json 的 capabilities 和 data scope、command_manifest/registry.rs 的 package_policy、Host assembly 的实际端口注入。当前归属表示现有命令准入结果；目标归属表示重构后能力包应承担的交付责任。

| Worker | 当前逻辑归属 | 目标交付归属 | 结论 |
| --- | --- | --- | --- |
| admin-worker | Platform | Platform | 管理员、用户和用量记录，核心管理能力。 |
| agent-worker | Agent | Agent | Agent thread、run、memory、approval 和 delegation。 |
| novel-planning-worker | NovelManagement | NovelManagement | shooting script 和 visual plan 记录。Video 通过 NovelManagement 依赖使用。 |
| artifact-media-worker | 无独立 PackageId | Platform / shared-media | image publication、media artifact、cleanup outbox，服务多个能力包，不能归到 manga 或 video。 |
| outline-worker | NovelManagement | NovelManagement | outline records 和 generation progress。 |
| blueprint-worker | NovelManagement | NovelManagement | blueprint records。 |
| asset-graph-worker | NovelManagement | NovelManagement | project asset graph，当前命令域是 project。 |
| canvas-record-worker | Canvas | Canvas | canvas graph、node、edge、text asset。 |
| foreshadowing-worker | NovelManagement | NovelManagement | foreshadowing index。 |
| object-profile-worker | NovelManagement | NovelManagement | object profile。 |
| scene-profile-worker | NovelManagement | NovelManagement | scene profile、occurrence、transition 和 entity state。 |
| profile-material-worker | NovelManagement | NovelManagement | profile material 和 primary material。 |
| project-status-worker | NovelManagement | NovelManagement | project status machine 和 history。 |
| portrait-worker | NovelManagement / AiWorkflow 混合 | NovelManagement，依赖 AiWorkflow | 记录属于 profile；portrait 生成命令还要求 image、prompt、llm，当前 policy 把同一 Worker 的命令分到不同包。 |
| source-snapshot-worker | LineageView | LineageView | source snapshot 和历史查看。 |
| theme-read-worker | Platform | Platform | settings 域的 theme config、resource 和 preference。 |
| project-read-worker | NovelManagement | NovelManagement | project、family、progress 和 access projection。 |
| import-review-read-worker | ExternalImport | ExternalImport | import review 和 chapter content ingestion。 |
| inspiration-history-worker | NovelManagement | NovelManagement | inspiration conversation 和 message history。 |
| project-access-worker | NovelManagement（当前 project fallback） | Platform / shared-access | 被 Galgame、Video 等多个业务域用于权限校验，不能只随 NovelManagement 交付。 |
| project-collaboration-worker | Platform | Platform | collaboration 域的 member、invite 和角色操作。 |
| project-mutation-worker | NovelManagement | NovelManagement | project、family、progress mutation。 |
| chapter-scene-worker | NovelManagement | NovelManagement | chapter scene。 |
| chapter-content-worker | NovelManagement | NovelManagement | chapter content。 |
| workflow-read-worker | NovelManagement（当前 workflow fallback） | Platform / shared-workflow | workflow run、checkpoint、progress、task history，被所有生成能力使用。 |
| workflow-lifecycle-worker | NovelManagement（当前 workflow fallback） | Platform / shared-workflow | workflow lifecycle、generation run 和 checkpoint mutation，被所有生成能力使用。 |
| config-read-worker | Platform | Platform | provider、model、image、video、embedding、theme 和 system settings。 |
| video-record-worker | 早期由 Video Provider 交付 | Video | 章节记录、导演提示词、草稿、时间线和成片推送由 Video 持有。播放、描述字段更新和参考图访问由 Platform 的媒体 Worker 提供。 |
| manga-record-worker | Manga | Manga | manga prompt 和 manga pipeline records。 |
| character-mutation-worker | NovelManagement | NovelManagement | character profile、attribute event、timeline 和 deletion mark。 |

这张表暴露出三个必须统一的规则：

1. `artifact-media-worker`、`project-access-worker`、`workflow-read-worker` 和 `workflow-lifecycle-worker` 是共享基础进程，应该作为 Platform 的依赖交付，不能由某个视觉或创作包私有化。
2. portrait-worker 当前同时承担数据记录和图像生成准入，必须把记录 Worker 与 AiWorkflow/Image provider 依赖分开表达。
3. 当前 package_policy、services_for_package、workload_package_owner 和 worker catalog 分别维护归属，任何一处新增命令或任务都可能产生漂移。重构后必须由能力包 manifest 生成这些映射。

### 3.9 当前确切的重复启动和重复编译点

| 重复点 | 当前证据 | 结果 | 重构动作 |
| --- | --- | --- | --- |
| Worker 全量启动 | server worker catalog + startup foundation | 停用包仍启动全部 Worker | WorkerSpec 只从已安装且 enabled 的 package manifest 生成 |
| Tauri Native 全量准备 | a4n-tauri/server_process.rs | Native 模式准备全部 Worker 二进制和端口 | NativeWorkerSettings 接收选定 Worker 集合 |
| Worker Client 全量构造 | a4n-host-assembly/src/lib.rs | 核心 Host 编译和初始化全部 Client | PackageRuntimeRegistry 懒加载选中包的 Client |
| 服务归属重复 | package.rs、services_for_package、service catalog | 逻辑包和 Service 清单容易漂移 | manifest 单一声明并生成服务映射 |
| 任务归属重复 | a4n-db/package.rs 的 workload_package_owner | 字符串启发式可能把任务归错包 | task type 在合同中声明 package owner |
| 命令归属重复 | command_manifest/registry.rs 的 package_policy | domain 和 capability 启发式覆盖不完整 | 命令 manifest 直接读取包声明，特殊共享命令显式声明依赖 |
| 完整工具全量打包 | build-tauri-bundle.sh externalBin | 未选择 Worker/Service 进入用户安装包 | package set 过滤 externalBin 和资源 |

### 3.10 Service 归属也存在重复和冲突

当前 services_for_package 只把 image service 归给 manga 和 galgame，把 prompt/llm 归给 ai-workflow；但 command_manifest 的 package_policy 会把带 image capability 的 profile 和 asset 命令归给 ai-workflow。相同 image service 因此同时承担三个用户包的能力，却没有独立的 provider owner。

早期 catalog 把视频 Service 同时列为 Video 和 Galgame 的依赖，Runtime 在 Sidecar 启动时额外追加 Media Service。现由实际消费方声明各自需要的共享 Service，再按已启用包的依赖决定生命周期。

目标归属应分成两层：

- 用户能力包：NovelManagement、Manga、Video、Galgame、Agent 等，决定用户功能和前端模块。
- Provider/Runtime 依赖包：Prompt、LLM、Image、Video、Embedding、RAG、Import、Export、Media，声明服务二进制和共享资源的唯一 owner。

用户能力包通过依赖声明共享 Provider。Manga 和 Galgame 使用 Image Provider。Video 和 Canvas 使用 Video Provider，Galgame 的音频导入使用 Media Service 探测文件。

### 3.11 重复编译和重复链接必须分开看

当前存在两种不同的重复，处理方式不同。

#### Cargo 真的重复编译的部分

同一 crate 会因为 feature、profile、crate type、目标平台或测试目标不同，生成多份 fingerprint。当前 target/debug 中可见的高频重复包括 serde、serde_json、thiserror、reqwest、a4n-api-contract、a4n-control、a4n-tauri 等。`target/debug/.fingerprint` 中同名包存在多套 hash，`deps` 中同时有大量 rlib、rmeta 和动态库。

这类重复主要由以下调用链产生：

~~~text
debug / release / test / check
    + full / minimal / sidecar feature
    + a4n-tauri staticlib / cdylib / rlib
    + workspace 全量包和定向包交替构建
    -> 多套 Cargo fingerprint 和增量缓存
~~~

它主要放大 target 目录和编译时间。清理 target、隔离 profile、减少无关构建图可以解决它，但不会直接改变最终安装包。

2026-12-11 同一次 Linux Native Release 构建中，`a4n-db` 分别出现在基础工具、外部组件和桌面应用三个 Cargo 阶段。2026-12-12 将迁移器与 Worker 放进同一次编译，默认原生布局省掉了单独的基础工具构建。组件使用 `-C prefer-dynamic` 并关闭 Release LTO，桌面应用继续使用静态依赖和全量 LTO。离线组合复用一次编译的桌面程序。

#### 最终程序重复链接的部分

Cargo 可能只编译一次某个 rlib，但 30 个 Worker 仍然会在各自链接时把公共 Rust/HTTP/序列化/业务代码放进 30 个独立 ELF。LTO 只能优化单个链接图，不能跨多个可执行文件去重。

当前每个 Worker 的一行 main wrapper 只是启动样板，抽成宏不会带来可见收益。a4n-worker-client 已经共享 HttpWorkerClient、Envelope、错误映射和连接读取；把所有类型化 Client 改成一个无类型 JSON Client 会降低合同安全性，不能作为首要优化。

真正有体积影响的是：

- 每个 Worker 独立链接 a4n-worker-runtime、Axum/Tokio、Serde、数据库和本领域依赖。
- a4n-tauri 同时生成 staticlib、cdylib、rlib，Debug 下产生重复调试信息；这主要影响 target，不是安装包。
- a4n-db 已经通过 dylib 共享一部分实现，但公共应用运行时还没有共享边界。
- 拆分前 Tauri Host 和 Embedding Service 各自带入 FastEmbed，Host 还链接部分 LLM 和 provider 实现。默认 Core 的生产依赖图已经移除这些实现。

Linux 桌面主程序仍内含数据库实现，正文 Worker、Video Worker 和迁移器从交付的 `liba4n_db.so` 加载。用冻结的 v17 源码把桌面程序改为 `prefer-dynamic` 并关闭 LTO，只新增了对 Rust 标准库的动态依赖，数据库依然静态链接，桌面程序增加 17,101,016 字节。继续减少桌面内的这部分代码需要缩小实际调用面。该次试编译见 `data/native-shared-db-20261211/probe/compile.log`。

v17 默认开发版 Control 含 9,500,830 字节可按路径归属的数据库函数体，其中项目模块占 2,629,689 字节。可选编排中，视频提示词仍有 1,239,458 字节，Galgame 流水线有 448,593 字节。缩减桌面的数据库调用面时优先核对这些入口，以及项目读取、导出和清理对同一批函数的引用。这里统计的是开发版命名符号，发布体积按实际安装器测量。数据见 `data/native-shared-db-20261211/still-linked-dev-control.json`。

迁移器加入同一 Cargo 构建后，`sea-orm-migration` 通过 `sea-schema` 启用 `sea-query/derive`，使共享数据库库的符号及文件指纹变化。六份直接依赖该库的旧能力归档需要与本批 Core 配套的版本。独立升级仍按实际共享库指纹判定，验证覆盖整个依赖链。发布流水线从解包后的 `.deb` 与 `.rpm` 核对实际加载路径及重定位，混用同名旧库时会拒绝产物。

所以“重复编译”不是一个问题：缓存重复应通过构建图治理，安装包重复应通过进程交付和共享运行时治理。

### 3.12 当前抽象已经到位和没有到位的地方

已经到位的抽象：

- Worker contract、Worker Client 和共享 transport 已经把 HTTP 细节与业务调用分开。
- worker-runtime 和 sidecar-bootstrap 已经复用了部分启动、健康、认证和指标逻辑。
- application port 将许多业务 owner 的读写边界显式化，便于测试和替换。
- PackageLifecycle 对停用排空、并发版本和恢复有持久化事实，不能删除后退回简单布尔开关。

没有到位的抽象：

- ApplicationPorts 有约 680 行字段，Host assembly 约 640 行，并且一次性注入所有能力。它是完整系统的总装配表，不是按包装配的边界。
- package_policy、services_for_package、workload_package_owner、worker catalog 和 service catalog 共同决定同一件事，没有唯一 owner。
- RuntimeProfile 把执行拓扑和能力选择混在一起；编译 feature、运行配置和安装状态分别维护同一选择。
- PackageId 只有用户层逻辑依赖，没有 artifact、Worker、Service、前端和迁移闭包。
- Server/Tauri 的 Worker 启动入口绕过 PackageLifecycle，导致“包已停用但进程仍启动”。

修复方向不是继续增加 port、registry 或 facade 层，而是把能力闭包放到一个 manifest 中，让已有 port 和 Client 按闭包选择性装配。

### 3.13 更关键但尚未明确的问题

在继续删代码前必须回答一个产品边界问题：**最终可独立安装、升级和回滚的单位到底是什么？**

当前同时存在四种单位：

- 12 个用户可见 PackageId。
- 30 个 Worker 和 9 个 capability Service。
- 44 个 release tool。
- 218 个 Cargo workspace package。

它们之间没有一个稳定的部署闭包，所以同一个能力会同时出现在命令 policy、Service 映射、任务 owner、Worker catalog、Host assembly 和 release-tools 中。这个单位不明确，任何局部去重都会在下一次打包或新增能力时重新产生重复。

本计划把“用户能力包”定为交付单位，把 Worker/Service 定为包内独立进程，把 Cargo crate 定为实现单位。这个选择决定了哪些代码可以共享、哪些进程必须独立、哪些文件可以从 core-only 包删除。

### 3.14 优化动作和直接效果

| 根因 | 代码动作 | 直接效果 | 收益类型 |
| --- | --- | --- | --- |
| Server 无条件读取 30 个 Worker | catalog_worker_specs 根据安装锁和 enabled 状态过滤 WorkerSpec | 未选 Worker 不启动、不开端口、不进入监督循环 | 运行时、内存、启动时间 |
| Tauri Native 无条件准备 30 个 Worker | NativeWorkerSettings::prepare 接收同一份 Worker 闭包 | Native 模式不再解析和启动无关二进制 | 运行时、安装文件 |
| Host assembly 无条件构造全部 Client | PackageRuntimeRegistry 按包懒加载 Client 和 application port | 核心 Host 不再装配未选能力 | 编译图、核心二进制 |
| 44 个工具始终写入 externalBin | 发布脚本按 package set 生成 bundle | core-only 包删除未选 Worker、Service 和资源 | 下载体积、磁盘占用 |
| image/video Service 被多个业务包重复拥有 | Provider/Runtime 包成为唯一 Service owner，业务包只声明依赖 | 共享 Service 只交付和启动一份 | 安装体积、生命周期正确性 |
| Host 和 Embedding Service 都编译 FastEmbed | 将本地 embedding 实现收敛到 embedding provider 包，Host 只保留 Client | 删除 Host 与 Sidecar 的实现重复 | 核心二进制、安装体积 |
| package policy 和 workload owner 使用启发式字符串 | manifest 声明 command/task owner，并生成准入映射 | 新增命令或任务不会漏改归属 | 耦合、正确性 |
| 公共运行时在多个 ELF 中重复链接 | 先保持进程边界，后评估锁步版本的共享运行库；不使用 Rust ABI 插件 | 在可验证 ABI 前提下减少公共代码重复 | 完整包体积，后期优化 |
| 多 profile 和全量 workspace 交替构建 | 隔离 profile 和 package set，禁止把开发缓存当发布产物 | 减少 fingerprint、增量缓存和编译时间 | 开发磁盘、编译时间 |

其中前六项是本次重构的直接优化；最后两项分别是后期公共运行时优化和开发缓存治理，不能用它们替代包选择性打包。

### 3.15 这份计划能解决什么，以及还必须补上的闭环

当前计划能够直接解决：

- 未选择 Worker/Service 仍被启动。
- 未选择程序仍被写入 Tauri bundle。
- 功能包停用只影响 Service、不影响 Worker 的状态错位。
- Service、Worker、命令和任务归属分散维护。
- 用户只能停用已安装能力，不能获取独立预编译能力包。

当前计划如果只实施到 manifest、安装器和 package set，还不能完全解决两件事：

1. 默认 sidecar Core Server/Tauri 已不带 provider implementation，但 a4n-orchestrator 仍包含多个业务域的编排和数据库适配，Package Runtime 物理边界尚未完成。
2. 只把 Worker 二进制拆成能力包，Core Host 仍会携带这些可选业务代码。

这会形成“安装包文件变小，但核心二进制和编译耦合仍大”的半完成状态。要达到“最大精简、最小耦合”，阶段四必须增加一个明确的物理边界：

~~~text
Core Host
  -> 账户、权限、项目基础、任务调度、包管理、命令路由

Package Runtime Process
  -> 该能力的编排、Worker Client、业务 application port、前端命令合同

Worker / Provider Service
  -> 该能力的持久化、模型调用、媒体处理和独立进程执行
~~~

Package Runtime Process 通过稳定的 Host/Package RPC 合同与 Core Host 通信，不使用 Rust 动态 ABI。这样未安装能力的业务编排代码才会从 Core Host 的 crate graph 和最终 ELF 中消失。保留所有 Worker 为独立进程，同时允许一个用户能力包包含一个 package runtime 和多个 Worker/Provider。

阶段四的硬验收必须补充：

- core-only 的 cargo dependency graph 不包含可选 Package Runtime、provider implementation 和 Worker Client crate。
- Core Host 的 ApplicationPorts 不再有 30 个 Worker 的固定字段。
- command manifest 的可选命令由已安装 package manifest 提供，Core 只保留路由、权限和准入合同。
- 未安装能力的业务编排模块不能通过默认 feature、静态注册表或 `include_str!` 重新进入 Core。
- core-only 和 full-offline 的 ELF 符号、文件清单、启动进程集合分别可审计。

这也是本问题背后最关键、但此前没有直接问出的边界：**“核心包”是只不携带可选文件，还是连可选业务代码都不编译进核心 Host？** 如果目标是最大精简和最小耦合，必须选择后者；前者只能解决交付体积，不能解决架构耦合。

## 4. 目标架构

~~~mermaid
flowchart LR
    UI[核心 UI 与能力管理器]
    CORE[Core Host]
    INDEX[签名能力索引]
    STORE[本地能力包仓库]
    LOCK[已安装能力锁文件]
    SUP[进程监督与能力注册]
    PKG[能力包：Worker / Sidecar / UI / 资源 / 迁移]

    UI --> CORE
    CORE --> INDEX
    CORE --> STORE
    STORE --> LOCK
    LOCK --> SUP
    SUP --> PKG
    PKG --> CORE
~~~

### 4.1 用户可见的能力包和内部进程保持两层模型

用户层能力由 manifest 统一定义，例如 video、manga、agent、image-generation 和 vector-rag。用户选择业务能力，内部 Worker、Service 和共享 provider 按依赖安装。

Provider/Runtime 的唯一 owner 先按下表收敛；它们是用户能力包的依赖，不是多个用户包各自复制的 Service：

| Provider/Runtime 包 | 唯一服务 owner | 主要消费者 |
| --- | --- | --- |
| platform-runtime | admin-worker、config-read-worker、project-access-worker、project-collaboration-worker、workflow-read-worker、workflow-lifecycle-worker、theme-read-worker、artifact-media-worker | 所有用户能力包 |
| prompt-llm-provider | prompt service、LLM Gateway | AiWorkflow、Agent、Manga、Video、Galgame、Canvas 等需要模型的能力 |
| image-provider | Image Service | Manga、Galgame、Portrait 和其他声明 image capability 的能力 |
| video-provider | Video Service | Video、Canvas |
| embedding-api-provider | API Embedding Service | `embedding-api` |
| embedding-local-provider | 本地 Embedding Service、ONNX | `embedding-local` |
| rag-provider | RAG Service | VectorRag 及声明检索依赖的能力 |
| qdrant-local | 官方 Qdrant 执行文件与许可证 | 未配置外部地址时由 RAG Service 启动 |
| import-transform | Import Service、Import Review Worker | ExternalImport |
| export-render | Export Service | Export |
| media-runtime | Media Service 和媒体运行库 | Video、Canvas、Galgame |

用户层 PackageId 只声明这些 provider/runtime 包的依赖。服务 owner、Worker owner 和共享依赖不能再由业务包各自重复声明。

### 4.2 这不是把所有 Worker 合并成一个进程

Worker 继续是独立进程，独立健康检查、独立重启和独立发布。优化对象是选择和共享边界：

- 进程仍然独立，但只有安装锁闭包中的进程被启动和打包。
- 业务数据和 RPC 合同仍由各自 Worker owner 维护。
- 共享的 Platform/Provider 进程只启动一份，由多个能力包声明依赖。
- 核心 Host 通过按包注册表访问 Client，不在启动函数中声明全部 Client 字段。

把一行 main wrapper 或几段类型化 Client 方法抽成宏不会改变这四条因果链，因此不列为体积优化目标。

每个逻辑能力包可以包含多个内部进程：

| 用户能力包 | 可能包含的进程 | 交付责任 |
| --- | --- | --- |
| ai-workflow | Prompt Service、LLM Gateway、相关 Worker | 能力包 manifest |
| vector-rag | RAG Service | 能力包 manifest |
| embedding-api | API Embedding Service | 能力包 manifest |
| embedding-local | 本地 Embedding Service、ONNX | 能力包 manifest |
| manga | 图片服务、漫画 Worker、前端模块 | 能力包 manifest |
| video | 视频服务、视频 Worker、媒体资源 | 能力包 manifest |
| external-import | Import Service、Import Review Worker | 能力包 manifest |

内部进程仍然独立启动、独立健康检查、独立重启。用户层能力包只是交付和依赖边界，不改变微服务拓扑。

### 4.3 能力包 manifest

在现有 ReleaseManifest 基础上引入按包拆分的 PackageManifest。第一阶段复用 a4n-process-catalog::release 的校验和类型，避免同时维护第二套发布格式。

能力声明位于 `crates/process/a4n-capability-catalog/capability-package-catalog.json`。同一份声明记录用户包、运行时包、进程归属、任务与工作流归属、依赖、发布工具及前端入口。数据库、API 合同、Host、发布脚本和 Vite 均读取该声明。Service 和 Worker 目录描述身份、握手合同及启动配置，Host 与发布工具核对它们和能力包之间的引用。

`platform`、`novel-management` 和 `export` 构成 Core 基础包。`ai-workflow`、`image-generation`、`vector-rag`、`qdrant-local`、`embedding-api`、`embedding-local`、`lineage-view`、`agent`、`manga`、`video`、`galgame`、`canvas` 和 `external-import` 可按需安装。运行时包由各自的用户包依赖声明引入，只在发布清单和安装器中作为单独的归档归属。

每个 manifest 至少包含：

~~~text
schema_version
package_id
package_version
target
capability_packages: [package_id]
host_min_version
package_contract_version
dependencies: [{ package_id, version_range }]
services: [{ name, binary, capability_version, protocol_version }]
workers: [{ name, binary, capability_version, protocol_version }]
commands: [{ command, category }]
frontend: [{ entry, route, assets }]
resources: [{ path, bytes, sha256 }]
migrations: [{ id, min_host_version, checksum }]
runtime_files: [{ path, sha256 }]
archive: { url, bytes, sha256 }
signature
~~~

release-tools.json 继续作为 CI 的全量构建库存，但不再直接等于用户安装包内容。service-catalog.json 和 worker-catalog.json 继续描述进程合同，具体包 manifest 声明本包实际携带哪些进程。

### 4.4 已安装锁文件

Host 数据目录中保存一个原子更新的安装锁文件，例如 packages/installed.json。它记录：

- 已安装包的精确版本、目标平台和校验和。
- 包之间解析后的依赖闭包。
- 每个包的启用状态和禁用原因。
- 每个服务或 Worker 的实际路径。
- 当前安装事务和上一次成功版本。

数据库保存状态和事务事实，二进制和前端文件保存在包仓库目录。数据库不存储能力归档内容。

### 4.5 核心应用和能力包的职责

核心应用必须内置：

- 核心 Host 和基础 API。
- 包索引读取、版本解析、签名校验、下载和原子安装。
- 已安装锁文件读写和恢复。
- Process Supervisor、健康检查和资源路径解析。
- 基础数据库迁移、账户、权限和更新器。
- 能力管理 UI 和基础导航。

能力包负责：

- 自己的 Worker、Sidecar 和 provider 进程。
- 自己的前端路由、面板和资源。
- 自己的能力合同和命令声明。
- 自己的数据迁移和版本兼容声明。

核心 Host 不加载未安装能力的二进制、前端资源或运行时配置。

### 4.6 RuntimeProfile 的新职责

full/minimal/sidecar 保留为开发、测试和特殊部署的执行模式，不再作为最终用户能力选择机制。最终用户能力由已安装锁文件决定：

- full：只用于嵌入式能力的开发和测试构建。
- minimal：只用于核心和少量内置基础能力的测试。
- sidecar：默认的最终用户分布式运行模式。

最终用户的能力包状态必须独立于编译 feature。安装新能力不应要求替换核心 Host。

### 4.7 严格的能力闭包

每个最终用户安装集合都必须是一个可验证的依赖闭包：

~~~text
selected user packages
  -> provider/runtime dependencies
  -> shared platform workers
  -> required binaries, frontend assets, migrations and runtime files
~~

打包器只复制闭包中的文件。全量 inventory 只供 CI 生成候选包，不得作为默认 bundle 输入。核心包本身也必须有显式 manifest，不能通过“没有选项”隐式包含全部能力。

## 5. 安装、启用和更新流程

### 5.1 查询能力

核心 Host 从签名索引读取目标平台可用包，过滤：

- 核心版本和协议版本。
- 操作系统、架构和运行库要求。
- 依赖闭包。
- 当前已安装版本和可升级版本。
- 包大小、磁盘空间和数据库迁移提示。

UI 显示用户能力包，不显示底层 44 个工具。远程 Host 的管理员接口和本地桌面接口使用同一份能力状态合同。

### 5.2 安装

安装事务按以下步骤执行：

1. 校验用户权限、目标平台、依赖和磁盘空间。
2. 下载到按 URL 派生的临时归档，已有 `.part` 文件时使用 HTTP Range 续传；进度和取消状态按 `operation_id` 持久化，Host 可读取同一状态文件。
3. 校验归档哈希和签名。
4. 解压到临时版本目录，拒绝绝对路径、路径穿越和符号链接越界。
5. 校验 manifest 中每个文件、进程和资源。
6. 应用包声明的数据库迁移，失败时保持旧版本可用。
7. 原子更新安装锁文件。
8. 重新加载能力注册表，启动选中的进程并等待健康检查。
9. 将事务写入 completed；失败时保留错误，文件切换前后的重启由同一个 operation_id 和安装锁收敛。

安装完成前，包状态保持 pending 或 installing，命令准入返回 operation_in_progress。

### 5.3 启用和停用

现有工作排空流程继续使用：

- 停用先关闭新任务准入。
- 排空队列、generation、Agent run 和外部 provider job。
- 只有没有共享依赖和在途工作时才停止服务。
- 停用失败继续保持关闭准入，不假装成功。

安装和启用分开。已下载但停用的包可以保留文件；移除包必须检查数据、依赖和在途工作。

### 5.4 更新和回滚

核心应用更新继续由 Tauri updater 处理。能力包更新使用同一信任根但独立的包索引和归档：

- 更新前保存旧版本锁文件。
- 新版本解压到新目录，不覆盖旧目录。
- 新版本迁移通过后再切换锁文件。
- 健康检查失败自动切回旧版本。
- 数据迁移不能依赖不可逆 down migration；需要以向前兼容和保留旧数据为前提。

### 5.5 离线安装

离线归档包含核心包和用户选择的能力包，以及一个离线索引。它仍然使用相同的 manifest、签名、锁文件和安装事务。离线归档不等于把所有能力重新塞回默认安装包。

## 6. 对当前代码的具体改造

### 阶段零：先切断全量 Worker 启动和全量 Client 构造

目标：在引入下载器之前，先让现有功能包状态真正影响进程和 Host 装配。这一步直接消除已确认的运行时冗余，且不改变用户数据和 RPC 合同。

改动：

- 在进程元数据中为每个 Worker 增加唯一 package owner；shared-worker 明确标记为 Platform 依赖。
- 将 worker catalog、package catalog 和 Service catalog 的组合解析集中到一个 Runtime package registry。
- 修改 a4n-server 的 catalog_worker_specs，只返回已安装且 enabled 的 WorkerSpec；Platform 必需 Worker 和依赖闭包始终加入。
- 修改 Tauri NativeWorkerSettings::prepare，只为已选 Worker 分配端口、解析二进制和启动进程。
- 修改 a4n-host-assembly，先读取 package registry，再构造选中包的 Worker Client；未安装包的应用端口返回明确 capability_unavailable。
- 将 workflow、project-access、artifact-media 等 shared-worker 放入 Platform 依赖闭包，避免多个包重复启动或错误停用。
- 为 Worker 选择、依赖闭包、Native 启动和 Server 启动增加测试；验证停用 video 后 video-record-worker 不启动，停用 agent 后 agent-worker 不启动，shared-worker 仍只启动一份。

验收：同一份安装目录下，关闭一个可选包后，Server 和 Tauri Native 都不再启动该包的 Worker，Host 不再构造该包的 Client；启用后通过 manifest 恢复同一组进程。

### 阶段一：把现有逻辑包变成真实安装对象

目标：不改变业务行为，先让安装状态来自实际文件。

改动：

- 扩展 a4n-process-catalog::release，增加 PackageManifest 和安装锁格式。
- 在 PackageDefinition 中补充 artifact、版本、目标平台、服务、Worker、前端入口和迁移引用。
- 新增 package_installation 数据表或扩展现有 host_package_state，记录精确版本、目录、哈希和签名状态。
- 将 initialize_package_states 从“读取 ServiceManager 配置推导 installed”改为“验证包仓库和安装锁”。
- 将阶段零的 Worker owner、shared-worker 和依赖闭包写入 manifest，禁止恢复为全量 catalog 启动。
- 保留 host_package_state 的 enable/disable 和排空语义。
- 为旧版整体安装包生成一次 legacy 安装锁，兼容现有数据目录。

验收：核心启动时不再因为服务配置存在就把所有逻辑包标为 installed；缺少包文件时必须显示 missing，且不能启动对应服务。

### 阶段二：引入核心包管理器

目标：最终用户无需重新安装核心应用即可添加能力。

改动：

- 在现有 Package Application Port 旁增加 install、remove、update、download progress 和 recovery 操作。
- 将包下载、解压、哈希、签名、临时目录和原子切换放在唯一的 package store owner 中。
- 扩展 PackageLifecycleAction，保留 enable/disable，增加 install/remove/update；每个动作有独立状态机。
- 将 requested_version 用作真实目标包版本，不再把它和状态版本混用。
- ServiceManager 的 binary resolver 从当前可执行文件目录改为读取已安装包目录。
- ReleaseManifest 改为已安装包锁或由锁文件生成，不能继续默认为全量工具清单。

当前已接入：install/remove/update/rollback 使用 `host_package_operation` 的独立动作记录，bundle 输入和 CLI 支持复用 `operation_id`；正式 Host 安装要求 `package-manifest.json.sig`，并复用 Tauri updater 的 Minisign 公钥信任根。远程 bundle 支持 `.part` 文件、HTTP Range 续传、进度查询和取消。签名索引的发现、缓存、兼容性检查、按依赖安装及设置页入口已接入，真实签名交付的端到端验证仍待完成。

验收：在一份只包含核心包的安装目录中，用户能下载并安装一个能力包；重启 Host 后能力仍可用；断电或进程退出后安装事务能继续或回滚。

### 阶段三：让发布脚本按包构建和打包

目标：CI 构建全量候选包，最终归档只包含选择的包。

改动：

- scripts/release_manifest.rb 输出全量 inventory、单包 manifest 和指定 package set 的安装锁。
- scripts/dev/prepare-tauri-external-bin.sh 接收 package set，只构建和复制选中的工具。
- scripts/dev/build-tauri-bundle.sh 只把核心包和所选能力包加入 bundle；full 不再隐式代表全量包。
- `scripts/deploy.sh`、`build-tauri-bundle.sh` 和前端 Vite 构建未指定集合时默认使用 `core`；`full` 必须显式指定。
- 每个平台生成 core、能力包和可选离线组合归档。
- Linux、Windows、macOS installer smoke test 和 release manifest check 改为读取选择后的 manifest，而不是假设全量 44 个程序。
- package_size.py 对 core-only、写作、视频和 full offline 四种清单分别统计。

验收：core-only 安装包中不存在任何未选择 Worker、Sidecar、前端包资源和能力专属运行库。

Worker 和 Service 的发布工具项现在分别从现有进程 catalog 生成，删除了发布工具清单中的 39 个重复条目。原 44 个工具的包名、程序名和顺序保持一致。`release-tools.json` 记录五个主机工具及其中四个 HTTP 专用项。打包、远程部署计划和验收读取同一组生成规则。

桌面发布在创建草稿前测量 Linux deb/rpm、Windows MSI 和 macOS DMG 以及实际签名 ZIP。报告从 catalog 计算 Core、Novel、AI Workflow、Manga、Video、Media、Full 的标准下载组合。共享归档每组计一次。三个平台都以解包后的文件核对完整离线安装器，记录文件清单、解包字节、安装器字节及 SHA-256。首个发布留下按平台区分的基线，此后与最近的同平台历史稳定发布比较。任一组合增量超过原值 2% 或 1 MiB 中的较大值时，手动发布须提供记录到报告的体积变更原因。

离线组合通过 `build-tauri-bundle.sh --bundle-only` 使用已经编译的 Core 和配套组件。Linux 实装批次仅编译一次桌面主程序，随后重新封装六个离线集合。逐组核对同格式安装器的 33 个公共文件，手动选装集合只增加所需的签名归档、索引和选择清单。Novel 与 Core 共用安装器。

三个桌面目标走同一发布流程并共用一套前端模块。Windows MSI 和 macOS DMG 复用在线签名 ZIP 来封装完整离线安装器；Linux DEB 和 RPM 继续由安装器统一压缩。实际交付的 Core 共享库须匹配能力索引记录的哈希。Core 自动更新使用 Tauri v2 的 MSI、macOS 应用归档、DEB 和 RPM，发布检查解码 Minisign 签名并校验其中绑定的版本。创建草稿前和下载草稿资产后均执行签名检查。Windows 和 macOS 的原生产物及实际安装仍待 runner 验收。

桌面、便携和云部署从同一个 Core 清单划分基础 Service 与可选 Service 的 Cargo 构建。此前完整集合把 Export Service 和可选 Provider 放在同一次构建，Cargo 给 Export 传递依赖启用了 HTTP/2、客户端连接池与代理等特性，Core 安装器也使用这一版程序。拆开后，Export Service 的 Linux Release 减少 1,476,072 字节，产物与单独为 Core 构建的版本逐字节一致。进程和对外合同沿用原版本。编译特性对照见 `data/worker-release-independence-20261214/export-feature-diff.json`。

### 阶段四：拆分 Host 的能力依赖

目标：降低核心二进制编译图，避免核心 Host 直接实例化所有 Worker Client 和 provider。

改动顺序：

1. 保留现有 typed Client 作为兼容适配器，新增 manifest-driven PackageRuntimeRegistry。
2. 将 a4n-host-assembly 中的 Worker client 构造改成按已安装 manifest 注册。
3. 将 services_for_package、service_for_capability、command package policy 和 workload owner 的重复映射收敛到 manifest 或生成源。
4. 将 a4n-runtime 中的具体 provider 实现移到能力包进程；核心只保留合同、RPC client 和生命周期端口。
5. 将本地 embedding 管理命令改成访问已安装 embedding 能力包；保留一个明确的内置开发 profile，不让它成为默认桌面依赖。

这一阶段不使用跨版本 Rust 动态 ABI。跨进程协议、JSON/HTTP 合同和已签名二进制继续作为插件边界。

当前批次已经落地的边界：`a4n-host-assembly` 不再直接依赖 Agent、Canvas、Video、Manga、ImportReview、AssetGraph 和 SourceSnapshot 的 typed Worker Client；这些可选能力统一通过 `src/rpc.rs` 的 manifest 驱动通用 RPC 适配器访问。默认 sidecar Core Server/Tauri 的 Cargo graph 也不包含 FastEmbed、RAG index、媒体 provider、导入导出转换和 prompt-git 实现；这些只在显式 embedded feature 下进入。核心 Host 仍保留 Platform 和 NovelManagement 必需 Worker 的 typed Client，依赖清单由 `scripts/checks/check-capability-boundaries.sh` 固定校验，防止可选 Client 回流。业务编排仍集中在 `a4n-orchestrator`，Package Runtime 拆分尚未完成。

v13 的默认开发版 Control 中，`WorkerRpcClient::command_with_principal` 和 `HttpWorkerClient::command` 分别对应 395 和 801 个命名函数范围，合计 1,066,790 字节。每组请求与响应类型都会实例化一套信封编解码、进程选择和响应检查。现在 Host 用同一处代码选择进程，客户端统一编码请求信封并核对响应身份和状态。每个业务类型单独编解码 payload，响应直接引用收到的 JSON 字节，保留整数精度、字段校验及空值语义。Worker 信封和能力版本沿用现有合同。

Linux 同配置开发对照中，Control 文件少 8,033,752 字节，Video Record Worker 文件大小相同。Core 通过 30 项 CLI 检查，视频选装组合通过 8 项启动与准入检查及 40 项导演工作流检查。九类视频提示词的 19 次 Mock 请求体逐项一致。改造前符号见 `data/video-prompt-context-owner-20261205/worker-rpc-linked-symbols.json`，二进制和请求对照见 `data/worker-rpc-envelope-20261205/comparison.json`。

模型输出恢复路径也存在同样的重复编译。每种模型输出类型都有自己的解析和校验函数，过去连 Schema 校验、纠正请求构造和异步发送都跟随这些类型实例化。公共步骤已集中到三处非泛型函数。各调用仍用原有类型解析并写入工作流断点。开发版 Control 再少 1,166,568 字节，相关命名函数区间减少 791,531 字节。29 项定向 Rust 和 40 项导演 CLI 检查通过，19 次请求体逐项一致，其中包含一次输出纠正。本次 Release 对照使用在该改动前冻结的源码。见 `data/shared-model-recovery-20261205/verification.json`。

`ApplicationPorts` 已将 Agent、Manga、Galgame、Canvas、Video、ExternalImport 的端口分别收敛为对应包注册项；后续迁移对应 Package Runtime 时只替换包注册项，不再修改 Core Host 总端口表。

通用 Worker 协议已切断对 Agent 和 Host API 的反向依赖。Agent 的请求、运行快照、内部消息和校验迁入已有 `a4n-agent-runtime-contract`，通用 `a4n-worker-contract` 只保留信封、租约、状态、错误和基础校验。调用方统一使用新的 owner，没有保留旧业务类型导出。此次只调整 Rust 类型归属，JSON 字段和校验规则不变，Worker schema 仍为 6，Agent 能力合同仍为 v10。

同时移除了 `a4n-error → a4n-domain`：Domain 自己维护领域错误到应用错误的转换。实际 Cargo normal/build 依赖图中，Worker 合同只编译通用信封，Worker runtime 只依赖通用合同，Worker client 只依赖通用合同与错误库。`check-core-host-graph.sh` 核对这四个基础 crate 的传递依赖。

本地 `data/agent-wire-owner-20261124/verification.json` 记录这项迁移的验收：755 项 Rust 测试通过，六项既有忽略项未运行；七项架构/发布门禁、三项门禁行为检查、Tauri 编译与格式检查通过。40 个独立程序及 CLI 副本绑定 SHA，7 项 Agent、22 项 Director、无 Agent 表的普通 Canvas/优化和文字/图片两轮启停链路通过。151 次 chat、75 次 embedding、3 次图片请求全部使用 Mock。最初并发启动的两组 Control 监听超时仍保留，单独运行随后通过，尚未确认超时根因。一次 Agent Worker import 格式整理改变源码指纹，其他 39 个程序字节不变；此前成功的三个集合只含未变程序，Agent/Director 使用最终重建程序。自有进程和七个隔离数据库容器已清理。此次没有重测 Release 字节，整体重构仍为实施中。

随后收窄了命令元数据的链接边界。`command_runtime_config_policy` 原先通过含全部 Schema 工厂指针的 `COMMAND_SPECS` 读取一个策略值，导致仅查询策略的程序也保留整套 Schema 代码。现在同一 `command_specs!` 声明在编译期生成紧凑策略数组，查询仍使用原命令名数组二分查找，默认值和规则来源不变。123 项 API 合同测试与 50 项 Agent 合同测试通过，包含全部声明命令的策略一致性；一个既有忽略项未运行。默认 Tauri/Server/Agent Worker 的测试目标编译、生成合同、依赖门禁和格式检查通过。

本地 `data/command-policy-link-20261124/verification.json` 绑定同参数链接对比：只查询策略的探针从 14,853,832 字节降到 3,127,288 字节，命令 Schema 符号从 1,988 个降为 0。探针使用 debug profile 的依赖和优化的入口程序，只证明这条链接引用已切断。需要完整命令描述的实际消费者仍保留相应 Schema，完整包的 Release 收益须另行测量；上一批 CLI 结果继续对应其冻结源码。

Agent 的 Host 数据边界已继续收窄。Worker 本地执行租约、usage、历史、inbox、审批扫描等操作，Host 删除了对应的 38 条无消费者 HTTP 回调及转发函数、16 个无消费者访问器。Host 改用由 18 个实际依赖端口组成的 `AgentHostApplicationPort`，保留领取准入、上下文绑定、Host 命令、编辑器协作和跨领域任务收尾，不再装配全量 `AgentWorkerApplicationPort`。Worker 本地的原有校验与数据操作保留。最新 v4 验收通过 130 项 Rust 定向测试，另有一项未改动的模型向量夹具测试未运行；真实 Host 确认 38 条旧回调返回 404、保留接口在无凭据时返回 401，Agent 工具发现、委派修订与后续对话、三个 Chromium 场景均通过。测试使用隔离数据库与 Mock provider，冻结源码与验收时工作区一致。

删除旧回调后，Agent Worker 能力合同升级为 `agent-worker-v4`。Worker 健康响应直接读取编译进程序的 catalog，避免另外维护一份版本常量；Host 拒绝旧 v3 合同。注册状态明确区分 Starting、Ready 和 Stopping：合同检查通过前不提供 RPC Client，也不授权 Agent 回调；优雅停止期间关闭新的 RPC 访问，但保留保存结果所需的回调权限，停止成功后撤销凭据。启动阶段的错误准入已先用失败测试复现，修复后通过对应回归；真实子进程夹具还验证了 v3 拒绝、v4 启停与凭据轮换。

Core 对 `a4n-agent-application` 的编译依赖仍未移除。Canvas 已切断普通执行对 Agent 存储的依赖：`workflow_run.initiator_package_id` 在 Core 创建工作流的同一事务中持久保存调用方功能包；Agent Worker 再校验租约、批准参数和工作流状态，并事务性写入 Agent 执行关联，返回后 Core 才允许后台派发。普通节点 checkpoint 和文本生成按这个核心事实跳过 Agent；Agent 来源缺少实际归属或执行记录时直接失败，禁止退回普通执行。字段只负责路由，具体 Run、Execution 和预算仍归 Agent 数据边界。

优化业务的旧 Agent 分支已删除。当前三个 `start_optimize_*` 入口都保存核心调用来源，Agent 的工具目录排除这些系统命令；原生内容优化 Agent 通过自己的 Worker 执行模型、读取资料和生成待确认补丁。旧分支依赖历史 Agent 来源任务，继续把它包装成 RPC 会保留一条当前没有生产入口的执行链。已删除其模型预占、执行回执、追加消息轮询、专业进度转发，以及无消费者的输出上限参数和包装类型；Core 自己的工作流断点、流式用量和补丁保存继续使用现有实现。

三个优化入口统一检查持久调用来源。历史 Agent 来源任务恢复时记录失败、结算执行许可并结束已绑定 workflow，已保存内容、输入指纹和断点仍可读取，这类旧任务须重新发起。普通核心任务跳过 Agent 表。随后移除了 Host 装配对 AgentApplication 的直接依赖。Agent Worker v11 通过现有认证 RPC 处理领取、租约授权、上下文、编辑器状态写入及结果回执。Core 继续做准入、绑定运行配置和编排已有的 Host 资源操作。停用排空复用持久化 Run 树取消事务，在 Worker 无法启动时仍能写入安全终态。旧 Worker v10 需要配套更新。

编辑器原先复用了覆盖多种 Agent 工具的第二套 Host 执行器。实际准备写入的入口只会生成保存或编辑草稿请求，因此删去其余分支与无调用方的应用适配器，继续使用原草稿持久化和编辑命令。默认 Server、Control 和 Tauri 的 normal/build 图已经排除 `a4n-agent-application`，Orchestrator 的测试仍可直接注入该实现。Linux 隔离 PostgreSQL 下，39 个独立工具组合完成 7 项 Agent 和 22 项 Director 检查，包含编辑器响应绑定及拒绝重复提交。Core 的 16 项定向 CLI 检查另行通过。证据见 `data/capability-agent-host-rpc-20261201/`。

本批回执为 `data/core-optimization-owner-20261124/verification.json`：573 项相关 Rust 检查、7 项 Agent CLI、无 Agent 表的普通 Canvas/优化和五项嵌入式媒体回归通过；Orchestrator 生产依赖图不含 AgentApplication。旧 v6 回执保留为失败记录，原因是媒体夹具采用了错误的 feature profile；同一五项夹具按仓库测试脚本的 `embedded-transforms` 配置通过。没有新增 Release 体积测量，整体目标仍未完成。

2026-12-16，Agent 的租约、预算、审批、历史、记忆和任务绑定仓储由 `a4n-db/agent-storage` 控制，AgentApplication 开启该特性。默认 Host 和桌面发布的 Core Worker 与迁移器排除该特性。Core 与 Agent Worker 共用 Run 树取消事务，在同一事务内更新运行、执行、审批、消息和线程状态。Agent 文本与提示词迁移共用领域契约的 SHA-256 实现。

停用时，Core 先处理本地取消，再按剩余工作恢复必要的进程。空装 Core 的旧行为在发现遗留 Agent Run 后先启动提示词服务，服务缺失时停在数据库取消之前。调整后，同一夹具能撤销租约、取消 Run 并完成停用。已派发写操作保留 `outcome_unknown`，重复提交只保留一条取消事件。34 项 Core CLI、129 项 Canvas CLI、92 项定向 Rust 和 27 项打包检查通过，10 项既有手动基准未运行。见 `data/agent-storage-boundary-20261216/verification.json`。

数据库迁移仅从已有 Agent 启动调用回填来源，读取或等待工作流不会取得所有权；没有 Agent 表的 Core 数据库也能执行这项迁移。已保存的来源不能清除或改绑，恢复同一工作流会保留来源。项目导入创建目标主机的新工作流，不继承源主机未转移的 Agent 执行归属，原始历史不被修改。

生成来源在 reservation 的同一事务插入，请求复用、active task 合并、父子任务和重试都须保持相同来源。来源写入后连空值也不能改绑，Worker 创建关联时只读取核心任务，并核对 Agent 来源、attempt 和用户。迁移仅从原有明确的 generation task/attempt 关联回填，排除等待记录和其他 attempt，不删除正文、任务断点或费用记录。普通创建入口传空来源；两个 Director 原生入口现在明确传入 Agent 来源。

v8 批次合同为 `agent-worker-v8`，拒绝 v7，要求 `generation_initiator_package` 迁移；没有增加 RPC 操作。历史证据在本地 `data/generation-origin-20261123/verification.json`，绑定当时源码与 40 个独立程序。旧冻结版在移除 Agent 执行表后实际报错；随后 CLI 删除全部 Agent 表，仍完成普通优化的问答、读取、待确认提案及无 Agent/ONNX/Qdrant 的 Canvas。100 项 Rust、48 项 Mock provider 测试、7 项 Agent CLI、默认 Host 编译与五项架构门禁通过，另一个既有手动性能用例未执行。Mock 共 43 次 chat、19 次 embedding，零付费模型，自有进程和容器已清理。中间的过期 Mock `source_spans` 夹具失败保留，修正后按实际短标签合同验证，没有给应用增加回退。

当前 v9 新增内部 `agent.generation.bind`，同样只接受 Worker token 与 Host service principal，拒绝旧 v8。Worker 在同一事务核对活租约、执行模式与审批、来源、用户、项目、attempt、原始参数指纹和 start request 映射，再保存 Agent 执行关联；不修改核心任务。指纹格式由 API 合同中的唯一实现提供，创建和绑定使用同一格式。重复绑定须仍通过活租约及期限检查；无关联的已停止任务不能被延迟 RPC 绑定后重新派发。

Core 只有收到绑定成功才启动生成 future。失败时使用现有 generation 生命周期中断本次新建的任务，并同步队列终态；中断或队列写入失败明确返回。内部 `GenerationTaskStart.created` 来自 reservation 事实，区别于 `should_run`，避免重试恢复或复用已有任务时误将其当作本次新建任务清理。普通入口仍使用同一实现，传空来源且不调用 Agent RPC。

v9 验收回执为本地 `data/agent-generation-binding-20261123/verification.json`，绑定当前源码及 40 个独立程序。101 项 Rust、7 项 Agent CLI、22 项 Director CLI、普通 Canvas/优化隔离路径、Host 默认编译和五项架构门禁通过；一个既有手动性能用例未执行。真实生成后的数据库核查确认，镜头描述和图片任务均声明 Agent 来源并关联正确的父 Run/Execution。新测试覆盖审批后重新领取、错误来源与参数、过期租约、期限耗尽、重复绑定，以及绑定失败后的核心账本和队列清理。共 149 次 chat、75 次 embedding、1 次图片 Mock 请求，零付费模型，自有进程和容器已清理。**这些结果证明来源、绑定与派发顺序，尚未证明两个生成入口的内层模型和媒体费用都受父 Agent 共享预算约束。**

Canvas 的预算与执行回执现已改由 `AgentWorkflowAccountingPort` 访问独立 Agent Worker。原请求复用、输入指纹校验、共享预算预留和 Agent 执行记录统一放在 `a4n-agent-application::agent::workflow_accounting`，Host 不再为 Canvas 读取 Agent 归属、预算或执行表。工作流调用来源仍由 Core 保存，普通任务不调用该端口；Agent 任务缺少 Worker、来源关联或调用记录时明确失败，不降级为普通执行。

v10 将上述端口收敛为 `AgentTaskAccountingPort`，Canvas 和 Director 文本生成共用 `agent.model.prepare`、`agent.model.record` 及同一预算实现。任务标识显式区分 Workflow 和 Generation，后者包含 task ID 和 attempt；Worker 同时校验核心来源、真实归属、输入指纹和执行记录的任务前置条件。旧 `agent.workflow.model.*` 路由删除，旧 v9 程序拒绝接入。

Director 镜头描述在派发模型前预占共享预算，执行开始先持久化 running 状态。恢复时复用成功模型回执并补齐原文本的剩余后缀，缺少原回执或结果不明时记录失败。有限 token 预算要求真实 usage，已收到 usage 的调用发生断流或事件发布失败时仍向 Worker 保存用量和错误。图片与其他媒体费用仍待接入同一账本。

v10 本批回执为本地 `data/agent-model-accounting-20261123/verification.json`，状态为 partial，绑定当前源码和 40 个默认 sidecar 独立程序。121 项 Rust、7 项 Agent 领域 CLI、22 项 Director CLI、默认 Server/Control/Tauri 编译检查及五项架构门禁通过；一个既有手动性能用例未执行。真实数据库确认，镜头描述的模型执行属于父 Run 27，派发前保存 8192 的输出上限，结束后记录 30 token 的真实 Mock usage。普通 Canvas 无 Agent、ONNX、Qdrant 路径，以及删除全部 Agent 表后的普通问答、读取与提案保存仍通过。新测试覆盖有限预算的第二次调用拒绝、错误 attempt、重复回执、取消后的用量、成功回执恢复不读取当前配置、文本不重复追加、缺少 usage 和断流后禁止重发。初始两处测试夹具和一次证据查询脚本的失败保留；修正后完成复验。两轮 Agent CLI 加普通路径合计 293 次 chat、150 次 embedding、2 次图片 HTTP Mock 请求，零付费，自有进程和容器已清理。这些结果不代表媒体预算、完整故障恢复、生产签名安装、跨平台交付或 Release 体积已经验收。

此前 v5 批次新增 `agent.workflow.node`、`agent.workflow.model.prepare` 和 `agent.workflow.model.record` 三个内部操作，只接受 Worker 凭据与 Host service principal，schema 声明要求 `workflow_initiator_package`。模型请求的 trace 必须匹配工作流与调用标识；模型回执不能改写其他类型的执行。取消与费用规则保留：停止后允许保存已发生的调用结果，完全相同的终态回执可以重试，不同结果仍禁止覆盖。Stopping 期间只为结果保存解析 Agent 连接，新模型准备和节点开始继续要求 Ready。

准备模型调用先查询已有执行，命中后返回原请求与回执，无须读取当前模型输出配置。只有尚未创建执行时才返回明确的输出上限需求，由 Host 提供实际模型上限，再由 Worker 事务性预留预算。两次请求之间已有相同执行时仍复用原记录；不会重复发起模型调用或预留第二份预算。

绑定操作随后迁到 `agent.workflow.bind`，复用既有 `AgentWorkflowBindingApplicationPort`，能力合同升为 `agent-worker-v6` 并拒绝旧 v5。Core 的 Agent 聚合端口从 18 项缩为 17 项；绑定端口归 Agent 包注册项，并由实时 Worker RPC 适配器提供。Worker 只读取并锁定核心工作流，不再修改其调用来源，因此没有新增工作流表的第二个写入 owner。

调用来源必须早于 RPC 保存。若 Host 在创建工作流后、发出绑定请求前退出，恢复仍识别为 Agent 任务，缺失执行关联时明确失败；不能被当作普通 Canvas 执行。绑定 RPC 的失败继续阻止后台派发并写入未提交工作流的失败事实；工作流已经失败时，延迟绑定不能将其恢复为 running。租约失效、参数不符、普通来源、执行已绑定其他工作流均被拒绝，相同有效绑定保留幂等行为。

v6 绑定批次证据为本地 `data/agent-workflow-bind-20261123/verification.json`，绑定源码及 40 个默认 sidecar 程序。73 项 Rust 定向测试、6 项 Agent 领域 CLI、未安装 Agent 的普通 Canvas 文本节点、默认 Server/Control/Tauri 编译和五项架构门禁通过。数据库测试覆盖工作流创建与来源原子保存、拒绝清除或改绑时回滚其他修改、绑定前中断后的恢复、普通来源与过期租约拒绝，以及失败后延迟绑定拒绝；实际 Agent CLI 保存了绑定后的节点执行回执。数据、模型和进程均隔离；未执行生产签名、浏览器、跨平台安装或 Release 体积验收。

取消与等待读取随后移到 Agent Worker，合同升为 `agent-worker-v7` 并拒绝 v6。Core 与 Worker 原先各有一套分页取消循环，现只保留 Worker 的协调实现，用户取消立即执行同一过程，周期恢复继续重试失败项。Core 保留领域任务的实际取消和用户权限，借助三个内部 RPC 精确读取生成任务、工作流和等待执行的持久归属。生成任务原先用第一页 32 条候选判断单项权限，第 33 条以后会被错误拒绝；现在按任务 ID 和 attempt 读取，仍核对用户、停止状态及返回快照的身份。等待读取继续核对 Run、Execution、scope、工具和原参数，不能直接信任回调携带的快照。

三个端口归 Agent 包实时注册，Host 的本地聚合从 17 项缩为 14 项。Worker 的本地分页与唤醒单独留在协调端口，未为 Core 暴露无消费者的扫描 RPC。取消与等待快照复用已有 Worker wire 类型，删除重复定义和逐字段转换。Stopping 期间允许上述读取完成退出协作，停止后撤销连接；新任务仍要求 Ready。

Agent 进程的能力声明直接读取 catalog，删除进程内的重复列表，并补齐 catalog 遗漏的两个既有工具操作。v7 批次回执为本地 `data/agent-task-boundary-20261123/verification.json`，绑定当前源码和 40 个默认 sidecar 程序。100 项 Rust 定向测试、7 项 Agent 领域 CLI、无 Agent/ONNX/Qdrant 的普通 Canvas、默认 Server/Control/Tauri 编译、五项架构门禁与格式检查通过；另有两个既有手动用例未执行。真实 CLI 确认取消命令返回后，所等待的 Canvas 工作流已由 running 转为 cancelled。第 33 个任务的失败复现、夹具修正前的失败和最终通过回执分别保留。全程使用隔离数据库及 Mock 模型，39 次 chat、19 次 embedding，零付费模型；自有进程和容器已清理。该批次没有验收生产签名安装、跨平台交付或 Release 字节收益。

这些步骤尚未删除 Core 的整个 `a4n-agent-application` 依赖，领取、Host 命令授权、编辑器协作及包排空仍使用装配根注入的本地适配，也未完成全部延迟 RPC 与工作流恢复窗口验收。

v5 批次回执为本地 `data/agent-workflow-port-20261123/verification.json`，绑定当时源码及 40 个默认 sidecar 程序。79 项 Rust 定向测试通过，另有一个未改动的 Agent 模型向量夹具未执行；覆盖鉴权、旧 v4 合同拒绝、Stopping 结果连接、输入变化拒绝、预算只预留一次、取消后回执与重复回执不重复计费。独立 CLI 的 6 项 Agent 领域检查保存了真实 Canvas 节点执行回执；另一条 Canvas CLI 在安装目录不含 Agent Worker、ONNX 且没有运行 Qdrant 时完成文本节点。默认 Server/Control/Tauri 编译、五项架构门禁与格式检查通过。验收只用隔离 PostgreSQL 和 Mock 模型，未调用付费模型，未证明发布字节收益或生产签名安装。

这一批的证据位于本地 `data/canvas-origin-20261123/verification.json`。22 项 Rust 定向测试、16 项 Core CLI 和 6 项 Agent 领域 CLI 检查通过，40 个程序按默认 sidecar 模式构建并记录源码与文件哈希。普通 checkpoint 与文本生成在 Agent 执行表不可查询时仍完成；真实 Agent 画布任务保存了节点执行回执。测试使用隔离 PostgreSQL、Qdrant 和 Mock 模型，没有执行生产签名安装或 Release 体积测量。

完整预装开发夹具曾因可选 Service 顺序初始化拖住 Control 监听，触发 Server 的 30 秒超时，原失败保存在 `data/canvas-origin-cli-db-20261123/command.log`。现已把 Core 就绪与可选初始化拆开：Runtime 先同步核心包进程，再返回核心状态；Control 开始提供 HTTP、Native 安装好回调入口后，才推进可选能力恢复。没有放宽 Server 或 Service 的启动超时。

Agent 执行边界已完成进一步拆分：Host 删除无人调用的进程内 `spawn_agent_worker`、NativeAgentRuntimeHost 和无消费者的本地唤醒、关闭句柄；独立 `a4n-agent-worker` 继续持有 `a4n-agent-runtime` 的模型循环和执行调度。两侧只通过 `a4n-agent-runtime-core` 复用会话协调、工具范围校验和结果观察协议，同一规则保留一份实现。默认 Server、Control、Tauri 的 Cargo graph 均不再包含 `a4n-agent-runtime` 执行引擎，即使一起构建 Worker，也不会通过共享 crate 的 feature 合并把 engine 带回 Host。这一步证明编译依赖已切开，尚不代替发布二进制体积测量，也不表示其他可选编排已迁出。

默认 graph 的 provider、Agent engine 和 Orchestrator 的可选执行实现隔离由 `scripts/checks/check-core-host-graph.sh` 固定校验；它覆盖默认 Server、Control、Tauri、Runtime 和 Orchestrator 的完整依赖深度，不把显式 `embedded-capabilities` 开发 profile 混入最终用户包。这样测试专用的 Worker 实现即使被误加回 Orchestrator 的 normal dependency，也会在发布前失败。

可选恢复复用现有的持久化 enable 操作。Core 开始服务前，在同一事务中把已安装且启用的可选包变成 enabling 并记录系统操作，避免进程尚未就绪时接收任务。已经存在的安装、更新、停用及恢复操作不会被替换；重启继续处理原操作，不重复创建启动记录。Runtime 按 manifest 依赖顺序推进，只有依赖已就绪才启动消费者。可选包失败会结束原启动操作、关闭依赖包准入，再计算共享进程保留集合；数据库无法保存失败或进程无法清理时，Host 明确报告错误并关闭。系统操作不伪造用户 ID。

Host 的启动恢复有唯一入口 `AppState::complete_host_startup`，由 Control 或 Native 在监听入口就绪后执行一次，先恢复功能包，再恢复依赖这些进程的其他生命周期及清理任务。Agent 在恢复完成前不领取运行任务；用户生命周期请求与后台推进共用互斥边界，避免重复启动与并发完成。Control 在后台恢复期间仍服务 Core 请求，致命恢复错误关闭 HTTP 并保留清理错误；退出时取消未完成初始化，由现有进程 owner 清理子进程。CLI 验收工具会等待包的过渡状态结束，并保留失败结果。

本地 `data/host-startup-20261123/verification.json` 绑定源码 `c15b8c0d7f09ceebd68e042c2bedcde8fecb5c97518f2fb33a1b9e215eaa1ba4` 与 40/44 两组默认 sidecar 程序。32 项 Rust、64 项 Python、16 项 Core CLI，以及两组各 6 项 Agent 领域 CLI 检查通过；默认 Tauri/Server/Control 编译、五项架构检查和格式检查通过。`full` 集合在 Image 启动被阻塞、随后触发既有 5 秒服务超时时，Core 仍能登录、保存章节和读取包状态，并持续可用超过 42 秒。修复后 Control 进程未替换；全部用户包的重启恢复、初始化中途退出不留自有子进程、再次启动接续原操作均通过。启动耗时为本机 debug 夹具观测值，不是 Release 性能承诺；仍未验证生产签名安装、跨平台安装或正式体积。

Host 命令直接在 `command_manifest/registry.rs` 声明所属用户包、操作类别和所需 Worker。公开合同和运行时准入共用这些字段。常规请求只查询编译期生成的准入信息，完整 Schema 用于合同查询。`worker-catalog.json` 已移除 46 项反向命令映射，继续记录进程合同。两次 CLI 导出逐字相同，覆盖 488 个命令。124 项 API 合同测试和默认 Control、Tauri 编译通过。见 `data/capability-workload-20261203/`。

`capability-package-catalog.json` v3 声明持久任务归属。生成任务优先使用可从断点恢复的目标类型，普通队列使用明确的任务作用域，通用任务按类型匹配。提交、排空与供应商清理使用同一查询。未知的历史任务会阻塞停用，等待确认和收尾。

同一 catalog 还声明 `video_canvas_graph` 归 Canvas。开始和恢复工作流时，在同一事务锁定包状态。排空读取运行中的 `workflow_run`，覆盖两个节点之间暂时没有队列任务的时间。子任务入队时核对工作流状态和项目，按工作流拥有的包登记，使已准入的节点能在停用期间完成。Host 重启复用现有工作流恢复，把失去执行器的工作流标为可恢复中断，已完成检查点继续参与下一次续跑。

Canvas 视频续跑按项目、图、节点和工作流查找原视频记录，核对请求快照并恢复提交时的供应商连接。有任务 ID 时继续轮询。视频已完成时，用原文件补齐节点检查点并调度后续节点。供应商执行已登记但提交回执缺失时，保留视频记录并提示核对。通用视频轮询拒绝直接推进 Canvas 任务，删除原先会提前完成整条图的投影逻辑。内部工作流 Worker 合同升级为 `workflow-lifecycle-v3`，去掉已无调用方的直接标记运行接口。

旧版在任务 ID 落库后强制退出，续跑向 Mock 提交两次。更新后的独立 Canvas 组合通过 63 项 CLI 检查，Core 通过 30 项。在视频落库后、节点检查点写入前强制退出，续跑保留原文件哈希并完成裁剪。另一组在 Mock 接单后阻断回执，续跑保留原记录并报告需核对，两组各只有一次 Mock 提交。见 `data/canvas-video-resume-20261204/verification.json`。

`canvas-records-v3` 由现有 Canvas Worker 校验编辑权限、选择可执行的子图、构造文本素材快照，并读取检查点确定续跑节点。整图、单节点和运行到输出节点共用一个只读 RPC。图保存与规划共用同一拓扑排序。Core 提交工作流状态，在事务里按现有规则复核能力状态并保存 Agent 来源，绑定成功后才派发。计划返回到提交之间开始停用时，提交会被拒绝。节点执行与供应商调用仍由现有 Host 流程推进。

Linux 临时签名验收从空装 Core 开始，选装 Canvas 及其依赖后通过 62 项 CLI 检查。整图中断后续跑沿用原供应商任务，运行到输出节点和单节点运行都只写入目标节点的检查点。全程两次视频提交均使用 Mock，续跑和两次指定节点运行没有新增提交。签名的 v2 Canvas Worker 在就绪检查时被拒，Core 仍能读取已有项目。129 项 Rust 测试和默认 Server、Control、Tauri 编译检查通过。见 `data/canvas-graph-plan-worker-20261205/verification.json`。

`canvas-records-v4` 将 `RenderTextNode` 和 `LlmTextNode` 的上游输入解析、模型请求构造和文本产物发布收归现有 Canvas Worker。两类节点共用一个 Host 执行入口，LLM 预览和执行共用 Worker 的请求构造器。Core 继续处理提示词定义读取、通用模型调用、Agent 预算、取消和工作流检查点。Worker 在写入时复核项目权限、工作流归属、运行步骤和图版本，在同一事务内保存生成规格、提示词产物和节点引用。

隔离 PostgreSQL 写入故障测试验证产物发布回滚，随后续跑同一工作流并复用已完成的模型检查点。53 项 Canvas Rust 测试、80 项开发 Canvas CLI、77 项配套 Release 组件 CLI、30 项空装 Core CLI 和 25 项打包测试通过。其中模板输出进入实际 Mock 请求，模型结果沿检查点传到下游输出节点。v3、v4 开发版和 v4 Release Worker 的同一文字请求体逐字段一致。旧 v3 Worker 被 v4 Host 拒绝启用，Core 健康检查继续通过。发布时需配套支持 v4 的 Host 与 Canvas Worker。

开发版 Control 中原文本输入、请求和发布相关的 43 个命名代码区间共 94,260 字节，迁移后在 Control 中归零。Linux Release 的临时签名 Canvas ZIP 从 1,326,965 增至 1,568,635 字节。采用相同发布组件集合构建时，共享数据库库与上一批组件构建逐字节一致，新 Worker 通过旧库的符号解析。单独选 Canvas Worker 编译得到不同的依赖特性组合，曾无法解析旧库符号。本次完整安装器体积待复测。回执见 `data/canvas-text-worker-20261213/verification.json`。

`canvas-records-v5` 把图片和视频节点的图读取、上游文本及图片来源解析移到 Canvas Worker。预览和执行共用节点输入规则，文字与媒体共用图版本和工作流快照读取。Core 接收解析后的输入、图版本、当前节点配置及原视频检查点是否存在，继续负责供应商调用、视频续跑和工作流记账。公开命令与数据库结构沿用原合同，v5 需要配套的 Core 与 Worker。

改造前、改造后及独立 Release Worker 三组 Canvas CLI 分别通过 81、79、85 项检查，包含画布停用排空、进程中断后复用原视频任务、首帧生成和 LLM 节点。图片和视频预览以及五条模拟供应商请求逐项一致。过期图版本在供应商调用前被拒绝。空装 Core 另通过 30 项 CLI，旧 v4 Canvas Worker 被拒绝启用时 Core 健康检查通过。108 项定向 Rust 测试与 Control、Server、Tauri 编译通过。

开发版 Control 中 15 个画布媒体输入构造、模式检查及相关函数区间归零，旧代码范围合计 12,045 字节。新 Worker 调用新增了请求解码代码，当前开发制品中 Control 增加 54,432 字节，Worker 增加 191,144 字节。独立 Release Worker 使用 v26 Core 的实际共享库完成单包暂存及运行，独立重建的数据库库在去除编译器元数据后与现有库只差 ELF Build ID。完整安装器的体积和新合同的签名实装留待配套发布验收。见 `data/canvas-media-input-owner-20261214/verification.json`。

`canvas-records-v6` 由 Canvas Worker 创建生成规格，并在同一事务内完成规格、媒体资产、绑定和节点引用的发布。Worker 从当前检查点和锁定的节点读取输入，复核权限、工作流范围、画布版本和生成产物身份。Core 继续负责模型调用和通用工作流状态。调用超时后的迟到失败只能更新仍在运行的规格，已发布的规格保持完成状态。公开命令和数据库 schema 沿用原版。

在隔离 PostgreSQL 中拒绝节点引用更新，v5 的图片和视频各留下 1 条媒体资产，v6 两组均为 0。供应商已保存的产物继续保留。解除故障后，两组续跑均复用原产物 ID，生成规格、媒体资产和节点引用进入完成状态，新增供应商调用为 0。开发版及独立 Release Worker 分别通过 91、87 项 Canvas CLI，七条模拟请求与 v5 对照逐项一致。另通过 30 项空装 Core CLI、116 项 Rust、26 项打包测试和默认 Control、Server、Tauri 编译。v6 Host 拒绝 v5 Worker 时 Core 仍健康。

开发版 Control 移除了旧的 12 个媒体规格和资产同步函数，文件增加 5,616 字节，Canvas Worker 增加 948,792 字节。v6 的画布编辑及导入仍从 Core 登记媒体资产，两端有 5 个画布媒体仓储函数的链接符号及大小一致。独立构建的 v6 Worker 使用同一批 Core 的库通过暂存及 CLI 验收，两次构建生成的数据库库哈希一致。换用上一批 Core 库时，暂存因缺少符号而拒绝。见 `data/canvas-media-publication-owner-20261214/verification.json`。

`canvas-records-v7` 在同一个可选 Worker 内准备编辑输入并发布抽帧、裁剪和成片。Core 调用 FFmpeg 后先保存产物 ID 和输入指纹，Worker 复核产物来源，并在同一事务完成生成规格、媒体资产、成片时间线和节点引用。图片与视频上传继续由 Host 处理，媒体资产登记通过 Canvas RPC。Host 在收到 Worker 确认回滚后删除本次上传，提交结果不明时返回错误并保留原文件和记录。已有项目、公开命令和数据库结构沿用原合同。v7 要求配套的 Core 与 Canvas Worker。

同一隔离 PostgreSQL 故障下，v6 的裁剪发布失败后留下 1 条资产，续跑从视频 ID 9 重做到 10。v7 的资产增量为 0，续跑发布原视频 ID 9。实际图片和视频导入分别通过成功、登记回滚和提交报错的检查。两个 v7 程序组合各通过 92 项 Canvas CLI，七条 Mock 请求与 v6 逐项一致。另通过 30 项空装 Core CLI、116 项 Rust、26 项打包测试及默认 Control、Server、Tauri 编译。旧 v6 Worker 被拒绝时 Core 保持健康。

同库升级时，已失败的 v6 裁剪可以接续原工作流。v6 从未保存渲染产物的检查点，升级后该裁剪执行一次，保留原导入文件、视频记录和已有工作流。v7 保存检查点后的重试复用原产物。

同配置开发构建中，曾在 Control 链接的 78 个画布编辑输入、规格和媒体仓储符号归零。Control 减少 1,396,072 字节，Canvas Worker 增加 1,870,848 字节，两程序合计增加 474,776 字节。独立 Linux Release Worker 从 4,576,448 变为 5,016,648 字节，与 v6 同批的 Core 数据库库逐字节一致，使用现有库通过单包暂存和 CLI 验收。见 `data/canvas-media-registration-owner-20261214/verification.json`。

`canvas-records-v8` 的图计划直接返回按拓扑排序的节点 ID 和执行类型。v7 的 Core 每次派发前通过完整图读取判断节点类型，会反复查询节点、边、文本素材和引用元数据。现在 Core 按计划派发，在每次派发和最终完成前只查询图版本。Worker 在准备输入时恢复运行快照，在发布时锁定图版本和运行步骤。持久工作流继续使用原节点 ID 列表和输入指纹，已有工作流可以续跑。

探针与输出共用 Worker 的输入解析和媒体投影。Worker 在派发前构造原格式的输入指纹，延续 Core 和 Agent 的节点执行身份。文本输出的素材、素材版本和节点引用在同一数据库事务内提交。针对同一输出节点注入引用写入失败，v7 仍保存素材 ID 3，续跑后出现 ID 3 和 4 两条记录。v8 在失败后没有新增素材，续跑后只保留本次成功发布的 ID 4。

把已失败的 v7 输出工作流切换到配套的 v8 Host 和 Worker 后，原工作流 ID 和节点输入指纹保持一致，续跑成功。v7 失败时已写入的素材记录仍留在同一数据库。

开发版与独立 Release Worker 分别通过 102、99 项 Canvas CLI，七条模拟请求逐项一致。空装 Core 通过 30 项 CLI，旧 v7 Worker 被拒绝时 Core 仍可用。另通过 116 项 Rust 和 26 项打包测试，以及默认 Control、Server、Tauri 编译和架构门禁。Control 中整图加载、探针和输出相关的 55 个原有符号归零。开发版 Control 减少 517,728 字节，Canvas Worker 增加 551,408 字节，合计增加 33,680 字节。独立 Linux Release Worker 增加 152,976 字节，用 v7 已交付 Core 中的共享库通过单包暂存及实际调用。v8 完整安装器仍待测量。见 `data/canvas-result-node-owner-20261214/verification.json`。

`canvas-records-v9` 接管导入音频的发布。Canvas 与 Galgame 共用 Host 暂存、媒体探测、路径校验和流式哈希。Canvas Worker 复核项目写权限，将待清理路径登记后锁定清理记录，并在发布事务内保存资产和来源，原子移动文件后提交。Artifact Media Worker 按持久引用回收发布中断留下的文件，即使 Canvas 已停用也能处理。

在同一数据库提交窗口，v8 的 Control 被终止后留下无引用的最终文件。v9 的 Canvas Worker 被终止后，资产和来源回滚，随后停用 Canvas，清理进程回收该文件并保留两个已经提交的音频。测试分别导入上传数据和本地文件，核对字节、时长与哈希。同库升级保留 v8 音频、来源记录和文件哈希，随后可以继续导入。用例在隔离库将清理记录提前置为到期。

进程目录按操作声明写入归属。Project Mutation Worker 负责用户编辑文本素材。Canvas Worker 负责生成文本并更新节点引用，两条入口共用同一个素材版本事务。Canvas 与 Galgame 分别写入本能力发布的媒体记录，清理队列由 Artifact Media Worker 处理，能力 Worker 只登记待处理路径。

开发版和独立 Release Worker 分别通过 105、109 项 Canvas CLI 验收，七条 Mock 请求与 v8 一致。空装 Core 30 项、Galgame 133 项、142 项 Rust、26 项打包测试和 Core 架构门禁通过，v8 Worker 被拒绝时 Core 仍可用。Rust 验收包含五项复用暂存文件工具的图片恢复回归。Control 中旧音频编排的 30 个命名符号已移除，开发版文件少 369,456 字节，Canvas Worker 多 936,272 字节。两程序合计增加 566,816 字节，独立 Release Worker 增加 139,800 字节。见 `data/canvas-audio-publication-owner-20261214/verification.json`。

同一开发版 Control 仍链接可归属到 Video、Canvas、Manga 和 Galgame 编排的命名符号，按模块统计约 1.14、0.30、0.10 和 0.09 MiB。当前派发和模型调度仍有经 Host 装配绑定的实现。后续先核对 Video 中剩余的执行入口及模板、素材和任务回调，把业务编排与通用任务和供应商调用的依赖切开，再用 Core 链接结果与完整包体积验证。

`video-record-v14` 随 Video 安装，在停用 Video 时退出。`artifact-media-v2` 处理通用播放、视频描述更新及模型参考图片的权限校验。Canvas 与 Video 共用模型 Service 和 FFmpeg Sidecar。Galgame 读取已有导演参考资料走数据库，音频导入调用媒体 Sidecar，已移除视频模型 Service 依赖。原来未被调用的独立 Video Worker Client 代码已删除，Host 继续复用通用 Worker RPC 传输。

普通提示词更新与成片推送预留使用同一把项目写锁。在编辑事务里读取已预留和已完成的推送来源，阻止并发覆盖。收藏继续使用行版本校验。删除与编辑共用推送元数据解析。裁剪、拖动预览、Canvas 素材导入和 Galgame 音频导入的命令声明指向实际使用的媒体 Service。

恢复旧安装锁时，核对旧 Video 单包清单是否声明导演 Worker。缺少 Worker 的旧 Video 安装条目会退休，用户可安装配套 Video 包。存档、创作数据和旧 provider 归档留存。新版签名归档按当前 owner 验证，旧 provider 目录中的 Worker 不能作为 Video Worker 解析。Core 共享运行库哈希变化时，仍需要配套的能力归档。

隔离 PostgreSQL 和本地 Mock 下，独立 Canvas 通过 75 项 CLI 检查，覆盖首帧图片进入实际供应商请求、视频剪辑、记录版本冲突及导入原视频。独立 Galgame 通过 56 项 CLI 检查，保存了剧本并导入音频。旧程序在同一夹具中因误要求 Import Service 拒绝音频导入。停用 Video 后导演 Worker 退出，Canvas 已有视频的播放哈希及媒体 Worker PID 一致。36 项导演场景、27 项推送并发和故障检查、旧 v13 握手拒绝、30 项 Core CLI 和 245 项定向 Rust 测试均通过。回执见 `data/video-package-ownership-20261211/verification.json`。

`galgame-record-v1` 随 Galgame 能力包交付，接管节点图保存、存档读取与推进和 WebGAL 导出。WebGAL 命令由 Galgame 准入并直接请求其 Worker。旧版停用 Galgame 后仍可通过必装 Export 发起 WebGAL 导出，新版返回 `package_unavailable`。重新启用时从原存档步数继续。Worker 与 Core 的生成流程共用既有剧本读取和校验逻辑，Galgame 模型流程、素材规划及旧剧本行编辑仍在 Core。

能力包安装和恢复按 catalog 核对 Worker 归属，替换此前针对 Video 的单独检查。缺少所属 Worker 的旧选装条目从安装锁退休。恢复测试确认旧目录文件及其他能力条目仍可读取。Linux 隔离验收从空装 Core 安装 7 份临时签名归档组成的闭包，完成 65 项 CLI 检查。开发 Galgame 和空装 Core 分别通过 68 和 30 项。新版、旧版及签名版 WebGAL 归档的 8 个文件逐项 SHA-256 一致。另通过 278 项定向 Rust 与 25 项打包测试，一个既有手工性能用例保持忽略。回执见 `data/galgame-record-worker-20261213/verification.json`。

开发版 Control 中原节点图执行和 WebGAL 的 206 个命名代码区间共 93,395 字节，迁移后在 Control 中归零。签名 Linux Galgame ZIP 从 189,764 字节增至 1,835,535 字节。v1 Worker 的 WebGAL 路径只写 Deflate，同批 Cargo 构建仍使它链接了 `liblzma` 和 `libbz2`。这一重复依赖及完整安装器体积在第 11 节复测。

`galgame-record-v2` 接管剧本读取、行新增和编辑、行删除与重排、场景编辑和选项更新。Host 通过原 Worker RPC 发送现有命令类型，剧本读写共用一个应用端口。Worker 用现有项目权限规则校验 Viewer 或 Editor，复用剧本投影、来源节拍校验和媒体清理事务。PATCH 字段保持三种状态。省略字段保留原值，显式 `null` 清空可空字段，传值则更新。命令类型生成结果只更新了两条 PATCH 命令的 JSON Schema，前端类型文件逐字节一致。模型流水线和素材规划仍在 Core。

Linux 开发组合通过 83 项 CLI 检查，从空装 Core 安装临时签名 Galgame 后通过 80 项，空装 Core 另通过 30 项。验收覆盖场景回收敛校验、部分更新、Viewer 可读及编辑拒绝、停用后重新启用并读取原剧本。5 条模拟模型请求及 8 个 WebGAL 文件与 v1 对照一致。实际安装的 Galgame Worker 与签名归档内 ELF 的 SHA-256 相同。320 项定向 Rust、30 项打包及运行库检查、Server/Tauri 编译和前后端合同检查通过，一个已有手工性能用例保持忽略。

同配置开发版 Control 中原剧本读写的 94 个命名代码区间共 81,969 字节，迁移后归零。含 RPC 适配的整个 Control 文件增加 164,576 字节。Release Worker 从 4,874,848 增至 5,836,528 字节，签名 Galgame ZIP 增加 248,643 字节。两批 Release 数据库共享库逐字节相同，v2 Worker 以 v1 拆分后的共享库通过符号解析。启用仍要求配套的 v2 Host 握手。完整安装器体积见第 11 节 Galgame v2 批次。单包回执见 `data/galgame-script-worker-20261213/verification.json`。

`galgame-record-v3` 将素材规划和读取迁入既有 Galgame Worker。手工规划和流水线使用同一个写入事务，流水线只接收统计摘要并保存现有检查点。读取保持 Viewer 准入，写入保持 Editor 准入。原来的 Core 规划实现已删除。Galgame 的模型流水线和实际成图执行仍在 Core。

旧事务允许两个请求同时读取尚未创建的素材记录，隔离 PostgreSQL 对照中两个请求各创建 8 条，返回不同的 ID，共有 8 个重复身份。新版写事务先锁定当前项目，再在锁内查询并写入素材和引用。相同的强制重叠测试中，一个请求创建 8 条，另一个复用这 8 条，重复身份为零。v2 的隔离数据库直接换用 v3 程序后，能读回同一份剧本、存档及素材计划，新规划继续复用原 ID。

开发版 Galgame 通过 91 项 CLI 检查，从空装 Core 安装临时签名的 Release Galgame Worker 后通过 88 项，空装 Core 另通过 30 项。五条模拟模型请求和八个 WebGAL 文件与 v2 逐项一致。295 项定向 Rust 检查通过，一项已有手工测试未执行。实际安装的 Worker 与签名归档内程序的 SHA-256 一致。回执见 `data/galgame-asset-plan-owner-20261213/verification.json`。

同配置开发版 Control 从 266,201,072 降至 265,371,992 字节，83 个原素材规划命名代码区间归零。Release Worker 增加 337,704 字节，Galgame 签名 ZIP 增加 94,036 字节。新版共享数据库库大小相同，文件哈希变化。旧库可以解析 Worker 的动态符号，事务实现仍是旧版。离线封装实际拒绝该组合，v3 签名归档需要配套 Core 运行库。

`galgame-record-v4` 接管背景、事件 CG 和立绘差分的素材生成调度并删除 Core 的执行实现及数据库转发。Worker 验证目标、选择已有成果、保存素材状态。回调沿用 Host 的提示词、图片生成及立绘服务，成图回传记录 ID。Host 核对派生项目或根项目、选中 ID、回调次数和原请求尺寸。命令的 Worker 从现有命令清单读取。停用关闭新请求准入，待已接收的流式调用完成再停止进程。

背景和 CG 的媒体资产、来源记录、绑定及完成状态在一份事务内发布。PostgreSQL 注入完成状态写入失败时，三类媒体记录均未留下，已生成图片保留。重试按原图片请求指纹复用已完成的检查点，背景图新增模型请求为零。重试在媒体绑定处等待期间停用 Galgame，新调用被拒绝，原请求完成发布后进入停用终态。v3 的完整背景、CG 和立绘差分在同一隔离数据库切换 v4 后保留原 ID 和剧本绑定，新增模型请求为零。

同配置开发版 Control 减少 234,472 字节，旧素材执行的 67 个命名代码区间归零。Release Galgame Worker 增加 694,608 字节，签名 ZIP 增加 201,913 字节。v3 和 v4 的数据库与 Rust 共享运行库逐字节一致，新增回调需要配套的 v4 Host 合同。完整安装器体积沿用第 11 节的冻结批次。Galgame 文本模型流水线以及手工媒体绑定和音频导入仍在 Core。

Linux 上从空装 Core 安装临时签名 Galgame 后通过常规及故障场景各 91 项 CLI 检查，空装 Core 另通过 30 项。9 条模拟供应商请求、三类素材的响应和八个 WebGAL 文件与 v3 一致。239 项定向 Rust 检查、默认 Control/Server/Tauri 编译及前后端合同检查通过。一项已有手工测试未运行。ORM 门禁仍报告与 v3 相同的六组命中，其中包括视频 Worker 的直接 ORM 类型引用和内联测试。回执见 `data/galgame-asset-execution-owner-20261213/verification.json`。

`galgame-record-v5` 接管生成剧本的来源版本校验、节点图构造、保存和完成断点。Worker 在同一个 PostgreSQL 事务里锁定项目和运行中的工作流，核对当前任务、源快照及采用的改编单元。剧本、场景、节点图和完成断点一起提交。Host 通过原 Worker RPC 接收剧本详情，省去原来结尾第二次从数据库构建详情。Galgame 的文本模型阶段和持久化草稿构造仍由 Host 编排。

隔离 PostgreSQL 拒绝断点写入时，v4 已留下一个剧本、四个场景和一版节点图，重试生成第二版图。v5 在相同故障下四类记录都回滚。数据库提交后，若 Host 写入完成进度失败，续跑用剧本与分支计划的指纹匹配原断点，保留原剧本和场景 ID 及节点图版本。两种续跑均复用已有模型结果，新增请求为零。

单独运行素材规划时，Host 直接用已保存的剧本执行该阶段，省去整章提示词和改编计划的准备。剧本重生成仍会保护手工节点图。v4 与 v5 在同一个隔离数据库内切换，保留四个场景、手工编辑后的第 2 版节点图和三个媒体绑定。素材规划及复用新增模型请求为零。

Linux 开发环境通过 97 项 Galgame CLI、94 项同库切换 CLI、30 项空装 Core CLI 和 312 项定向 Rust 测试。两组 v4 和 v5 对照中的九条 Mock 请求及各自八个 WebGAL 文件逐项一致。默认 Control、Server、Tauri 编译和前后端合同检查通过。打包测试通过 24 项，两项因缺少 `dpkg-deb` 跳过，一个已有手工性能测试保持忽略。

开发版 Control 减少 1,398,696 字节，原剧本保存和节点图构造的 87 个命名区间归零。Galgame Worker 增加 2,262,496 字节，两程序合计增加 863,800 字节。v5 需要配套的 Host 和 Worker 合同，完整安装器及签名能力归档仍须同源重测。回执见 `data/galgame-script-publication-owner-20261213/verification.json`。

`galgame-record-v6` 将文本请求预览的阶段选择、权限校验、来源读取和断点解释交给同一个 Galgame Worker。Worker 只传回待渲染的模型消息和一份共用的改编投影。Host 使用已有模板、模型配置和上下文预算组装预览。执行和预览共用 Galgame 的消息构造、输出合同及普通模型断点解码。执行和手工保存分支计划都删除了先读取现有改编计划、清空结果、再读取本次所需计划的路径。

v5 生成剧本后会保存 `parsed_output`，请求预览却查找 `output`，隔离 CLI 可稳定复现。新版只把所需的模型阶段断点交给实际解码器，剧本发布和素材规划回执由对应阶段读取。断点缺少必需前序阶段时，预览明确指出缺项。Host 内部直接传递 `ChatRequest`，保留供预算计算使用的稳定上下文和提示词元数据。

同库切换到 v6 后可读取未修改的剧本，用 v5 断点预览视觉规划，并从剧本保存阶段发起续跑。新运行沿用三项旧模型输出，旧运行及其断点保持原样，新增模型请求为零。视觉规划预览的消息、输出合同和温度与 Mock 实际收到的请求逐项一致，预览期间没有改变断点。106 项独立 Galgame、30 项空装 Core、94 项同库切换 CLI 和 276 项 Rust 测试通过。四份模型 Schema 可导出，九条模拟模型请求和八个 WebGAL 文件与对应 v5 夹具一致。默认 Host 编译、发布清单和前后端合同检查通过。一个已有手工测试保持忽略。

同配置开发版 Control 的旧预览实现从 69 个命名区间降到零，文件增加 53,448 字节。初次移动预览时，Worker 也链接了拍摄剧本断点升级代码。复用普通模型断点解码后，这六个命名区间归零，最终 Worker 比试做版减少 1,617,280 字节。与 v5 相比，最终 Worker 增加 2,191,808 字节，两程序合计增加 2,245,256 字节。回执见 `data/galgame-preview-owner-20261213/verification.json`。

`galgame-record-v7` 把普通剧本流水线的改编投影、分支、剧本行、角色演出和视觉阶段交给 Galgame Worker。Core 保留通用模型请求、既有断点指纹和回执。Worker 在同一条调用流中提供业务输出校验，首次输出和一次纠正都复用该校验。空装 Core 通过 30 项 CLI，Galgame 通过 105 项 CLI 和 274 项相关 Rust 测试，另有 1 项既有手工用例忽略。v6 和 v7 的 10 条模拟模型请求、4 份输出 Schema 及 8 个 WebGAL 文件逐项相同。开发版 Control 中旧文本执行的 103 个命名代码区间归零，文件增加 699,232 字节，Worker 增加 2,460,384 字节。来源同步的局部场景重生成仍由 Core 编排。回执见 `data/galgame-text-execution-owner-20261213/verification.json`。

`galgame-record-v8` 接管手工绑定、解绑和音频发布。Core 将上传音频暂存在项目音频目录并复用 Media Service 探测。Worker 复核编辑权限、项目生命周期、目标台词和暂存路径，在同一事务保存媒体资产、来源和绑定，随后原子移动音频并提交。v7 的隔离故障试验中，绑定写入和补偿删除都失败后留下 1 条资产、1 条来源和 1 个文件。v8 同样的故障使事务回滚，暂存文件被清理。v7 到 v8 的同库切换保留已有音频绑定、文件哈希和剧本，新增模型请求为零。

开发组合通过 108 项独立 Galgame、104 项同库切换、30 项空装 Core 和 81 项 Canvas CLI 检查。空装 Core 从临时签名索引安装 Galgame 及其依赖后通过 105 项检查。318 项定向 Rust 测试通过，1 项既有手工用例忽略。四组 Galgame 运行的 10 条模拟模型请求与 v7 逐条相同。采用相同故障条件和数据时，v7 与 v8 的 8 个 WebGAL 文件逐项一致。额外注入音频绑定故障会消耗 PostgreSQL 的媒体资产序号，带该场景的开发组合和签名组合导出逐项一致。

Control 中手工媒体旧实现的 60 个命名区间归零，文件减少 12,264 字节，Worker 增加 417,040 字节，两程序合计增加 404,776 字节。相对 v6，v8 两程序合计增加 3,564,392 字节。完整 Release 安装器须用最新源码统一构建后测量。进程在重命名后、数据库提交前退出时，磁盘上的未引用最终文件仍需恢复或回收验证。v7 和 v8 的归属门禁均报告 Galgame Worker 与 Artifact Media Worker 同时声明 `project_cleanup_outbox` 写入。回执见 `data/galgame-record-media-owner-20261213/verification.json`。

`galgame-record-v9` 接管源同步中单场景的来源读取、提示词准备、三阶段模型结果校验和场景计划。Core 复用通用模型调用和旧断点指纹，仍在原事务提交场景、来源切换和冲突决策。带局部重生成的同步使用 Galgame 的任务准入和停用排空。旧版在目标快照还未成为项目当前快照时拒绝写入改编计划。新版只允许正在运行的源同步为自己的 Galgame 目标快照保存和采用改编计划。台词被替换时，原冲突转为历史记录，对应决策仍在同一事务落库并校验策略一致。已有数据库通过 `source_sync_decision_history` 迁移更新这一检查。

Linux 隔离库通过 119 项 Galgame、104 项同库升级和 30 项空装 Core CLI，361 项定向 Rust 测试通过，2 项手工性能探针忽略。停用 Galgame 时请求被拒绝，模拟供应商未收到请求。场景提交失败后保留旧场景和已完成的模型断点，恢复时新增模型请求为零。v8 到 v9 同库升级保留原剧本与改编断点，继续时只调用尚未完成的三个模型阶段。常规流水线的 10 条模拟请求、4 份输出 Schema 和 8 个 WebGAL 文件保持一致。开发版 Control 减少 1,493,720 字节，旧局部重生成的 68 个命名范围归零。Galgame Worker 增加 1,398,856 字节，两程序合计减少 94,864 字节。Core 仍通过分支计划编辑、提示词设置和导入历史校验引用 Galgame 业务库。开发回执见 `data/galgame-source-sync-owner-20261213/verification.json`。

提示词设置和请求组装共用四份 Galgame 输出 Schema 的生成数据。类型和语义校验继续由 Galgame 代码维护，现有模型合同测试逐份检查生成结果。开发版 Control 的 52 个 Galgame Schema 生成函数区间归零，Control 减少 132,296 字节，Worker 减少 15,376 字节。该对照也包含源同步提交前的批量冲突检查。不可用冲突和同场重复重生成在调用模型前拒绝。该批次通过 119 项 Galgame 和 30 项空装 Core CLI，15 条模拟模型请求和 8 个 WebGAL 文件与相同夹具的 v9 一致。见 `data/galgame-schema-contract-20261214/verification.json`。

`galgame-record-v10` 接管人工分支计划的保存和采用。旧版在 Galgame 停用后仍能通过通用创作文档命令保存分支。现在通用命令把分支变更发送给 Galgame Worker，Worker 校验派生项目的编辑权限和原作的读取权限，再读取冻结正文和当前已采用的改编计划。人工编辑、预览和生成复用改编依赖的版本读取。人工编辑和生成共用分支解析、节拍引用及返回场顺序校验。保存和采用沿用现有数据库事务，在项目锁内复核快照、依赖和记录版本。

Galgame、Manga 和 Character Mutation Worker 在各自事务内登记文件清理意图。Artifact Media Worker 负责默认分布式部署的领取、删除、重试和记账。目录分别声明追加意图与处理记录的职责，检查要求每个追加范围有唯一处理者。Core 的内置文件清理执行只在显式编译内置运行模式时进入程序，默认 Control 中该执行的 30 个命名区间已移除。

本批通过 128 项 Galgame 和 30 项空装 Core CLI、770 项去重后 Rust 测试、24 项打包测试，另有两项 Rust 和两项打包测试跳过。分支停用、重新启用、重复保存、无效节拍、过期版本和只读角色均有实际 CLI 验证。15 条模拟模型请求和 8 个 WebGAL 文件与前一开发版一致。默认 Control 中实时 Galgame 项目上下文读取的三个命名区间已移除。开发产物中 Control 和 Galgame Worker 分别增加 1,385,680 和 243,144 字节。完整安装器体积仍以第 11 节的 v9 测量为准。见 `data/galgame-branch-owner-20261214/verification.json`。

`import-review-read-v3` 接管项目族清单及统一项目包中项目族清单的严格校验。旧格式由现有导入入口升级后，Host 把清单交给 External Import 已有的 Worker。媒体字节仍由文件事务处理，哈希不一致或清单无效时在写入前报错。发布生产依赖门禁检查默认 Server、Control、Tauri 和 Runtime 排除 `a4n-galgame-core` 与 `a4n-import-review-core`。Galgame 的阶段范围和恢复判断由 Host 合同共用。

用 v10 实际导出的两个项目包复现了两处历史恢复失败。场景重生成自动解决关联冲突时，保存的是已处理冲突回执。新版核对已处理状态、动作与场景，正式决策仍须通过完整结果校验。统一项目包曾把 Galgame 发布计划哈希当作模型调用输入摘要检查。导入时现在把旧发布哈希保存为审计数据，并把发布回执映射到导入后的剧本。通用调用断点继续复核原始哈希及重映射后的输入。

仅启用 External Import 的安装目录通过项目族、统一项目包预览和实际导入，导入的分支可读取，重导出检查到原发布回执。两种包篡改剧本行后均被拒绝，项目列表保持一致。58 项 External Import、30 项空装 Core、128 项 Galgame CLI 和 527 项去重后的 Rust 测试通过。15 条模拟请求和 8 个 WebGAL 文件与 v10 对照相同。开发版 Control 减少 2,452,448 字节，Galgame 实现库的 445 个命名区间归零。同源 Linux 安装器体积见第 11 节。开发验收见 `data/family-archive-import-owner-20261214/verification.json`。

Galgame 导入音频时先在现有清理队列登记暂存与最终路径，再在媒体绑定事务中锁住该记录。发布事务持锁期间，即使清理记录已到期，Artifact Media Worker 也会跳过。发布中断后，Artifact Media Worker 按持久引用检查路径，回收未发布文件并保留已提交的音频。登记所用连接先于发布事务释放，两个并发导入可以使用现有的两连接池。

旧版在最终文件出现后注入提交失败，留下无引用文件及空清理记录。新版在同一提交窗口实际终止 Galgame Worker，确认数据库回滚、监督进程重启。随后停用 Galgame，Artifact Media Worker 回收了中断文件，保留成功提交的音频。另验证到期队列仍受发布事务行锁保护。133 项 Galgame CLI、17 项清理队列 Rust 测试通过，15 条模拟请求一致，WebGAL 中的音频字节与上传文件相同。验收在隔离库提前设置清理到期时间，常规队列使用现有 300 秒租约时长作为首次回收延迟。音频修复晚于本批 Release 源码冻结，断电场景尚待验收。见 `data/galgame-audio-publication-recovery-20261214/verification.json`。

漫画任务登记与后台派发共用同一份章节和参考资料指纹。Host 派发省去一轮正文、立绘和候选图查询，Worker 在首个模型调用前复核当前来源是否仍符合工作流已保存的指纹。隔离 PostgreSQL 在登记任务的事务内替换主立绘提示词。旧版读取变更后的资料并发送四次模拟请求。新版保留原指纹，返回来源变化，发送零次模型请求。重新发起后按更新后的资料完成。24 项漫画 CLI 和 21 项定向 Rust 检查通过，默认 Control、Server 和 Tauri 编译通过。本批覆盖开发 Host 与真实 Release Manga Worker。见 `data/manga-source-snapshot-20261214/verification.json`。

2026-11-23 的 Linux 隔离验证使用预装开发夹具和 Mock 模型，包含 35 个独立程序、267 项 Rust 定向测试、32 项 Python 测试和三个浏览器场景。原共享视频 Worker 的启动及生命周期结果见 `data/optional-start-isolation-final-v3-20261123/verification.json`。

后续装配清理已删除 2025 行 `UnavailablePort`，必装端口缺失直接报初始化错误；可选进程统一使用实时 RPC 注册。相对上述冻结版本净减少 2007 行，30 项装配、媒体及 Server/Native 进程回归通过，回执为本地 `data/host-port-assembly-20261123/verification.json`。没有把前一冻结版本的全链回执改写成清理后的全链验证。

阶段三的运行库交付闭包已修正：`core`、`novel`、`media` 等不含 `embedding` Service 的包集合不再复制 ONNX，`vector-rag` 和 `full` 仍保留；发布 manifest、ServiceManager 完整性校验、Tauri prepare/build 和 deploy 使用同一选择结果。Tauri 的资源映射也随集合裁剪；Linux、Windows 和 macOS 安装检查使用同一集合，portable smoke 从实际 manifest 选择进程。Core manifest 的 runtime 文件只包含共享 Rust/数据库运行库。实际 Release 压缩体积和跨平台安装仍需在各平台构建产物上测量，不能用清单数量代替体积结论。

章节资料同步已把本地后处理放到外部清理和索引之前。RAG 未启用时，本地 checkpoint 完成，原工作流停在 `chapter_content_sync.waiting_rag`，保留清理计划；后续保存继承尚未处理的清理记录。正文的 `derived_sync_status=completed` 只说明本地保存完成，`material_sync.content_index=pending` 仍如实表示索引未执行。Core 可以恢复失败的本地后处理，无须先安装 RAG。章节分析的投影也不能覆盖尚未完成的正文索引状态。

重新启用 RAG 不自动构建索引或调用模型。用户显式同步时，通过 RAG 端口登记完整项目索引工作流，同一项目的完整索引互斥，捕获所有章节的版本；向量写入和清理成功且版本仍匹配后，才确认等待的章节断点。索引期间正文变化、向量失败或请求中断时保留失败事实，并阻止检索使用未确认索引。完整索引已经覆盖新向量的场景由真实内存向量写入回归验证，尚未覆盖分布式故障下所有延迟请求交错，不将该回归称为完整并发一致性证明。

本地 `data/optional-index-db-v6-20261123/command.log` 的 20 项定向测试通过，覆盖无 RAG 的保存与恢复、清理计划继承、过期回执拒绝、请求中断、投影、检索章节范围和已退休章节排除。`data/vector-optional-index-cli-client-20261123/report.json` 的 35 项 CLI 检查使用真实独立 RAG/embedding 进程、Qdrant、隔离 PostgreSQL 和 Mock embedding，验证启用后补齐索引、检索、停用后编辑、重新启用时按 `chapter_index_pending` 拒绝旧检索，以及显式增量同步后检索到新正文；另外验证客户端 prepare、上传向量与重新检索。全过程只有六次 Mock embedding 请求；启用能力和停用期间编辑均未自动调用模型。该夹具预装能力，不证明生产签名安装，也未验证桌面本地模型生成向量。仅检索前文时按实际范围检查章节索引，完整项目索引本身未成功时仍拒绝检索。

随后已消除第二类资源耦合。Sidecar Host 的进程内模板引擎为未配置状态，Full/Minimal 开发模式继续显式构造引擎。Prompt Service 新增批量 describe，按名称返回默认定义与 registry 调用归属；列表、重置、A/B、生成和预览共用该访问路径。公共 Service 环境不再解析所有能力的专属目录，prompts、RAG 数据和 embedding 缓存分别只交给相应服务。提示词合同升级为 `prompt-render-v14`，旧 v13 拒绝准入。

已安装模板优先按 Prompt Service 的 owner 从包目录解析，复用安装锁、manifest 签名、路径和 SHA-256 校验，并拒绝未声明文件；内置模板继续使用随包目录。Tauri、portable deploy 和三平台布局检查都按同一 Service 闭包决定是否携带 prompts。Core 和纯 Vector 包不携带模板；包含 Prompt Service 的包缺少 registry 时直接失败。旧 Core 无模板启动失败及后续公共环境、预览残留调用的失败日志均保留在本地 `data/core-prompts-repro-cli-20261123` 和 `data/core-no-prompts-cli-v1-20261123` 等目录。

本批回执为 `data/core-prompt-boundary-20261123/verification.json`，状态仍为 partial。35 个程序与源码哈希已关联，282 项定向 Rust 测试、1 项真实 Prompt Service 进程测试、无模板 Core 的 16 项 CLI，以及 `data/prompt-service-cli-v4-20261123` 的 39 项 CLI、13 项提示词业务检查通过。后者使用独立 Service 和 Mock 模型，覆盖默认定义、预览、A/B、项目覆盖、创作资料绑定及试运行幂等；不是生产签名包或真实模型质量验收。默认 Server/Control/Tauri 和 embedded-capabilities Control 编译检查、五项架构门禁通过。五项打包回归包含真实 `dpkg-deb` 夹具，不等于已经安装实际 Tauri 产物。

2026-12-03 将 Tera 编译、注册表和版本实现迁入 `a4n-prompt-engine`。`a4n-prompt` 保留定义读取、共享区域解析与模型请求拼装。Sidecar 与显式内置开发模式共用 Prompt Service 的请求处理和模板校验。运行时通过同一提示词渲染合同服务 Canvas、漫画、Galgame 和视频，删除了 Host 与视频层重复声明的渲染接口及转发实现。合同升级为 `prompt-render-v16`。

配置备份导入的执行方是核心配置 Worker。其命令归回核心设置后，导入备份无需安装外部导入能力。Core 导出核心配置，提示词能力启用时同时导出自定义模板。含模板的备份必须在模板校验通过后才能写入，错误保留旧模板版本。

本批通过 190 项 Rust 检查、30 项空装 Core CLI、109 项签名选装 CLI 及其中单独执行的 15 项提示词业务检查。覆盖项目覆盖、资料绑定、使用 Mock 的生成、损坏模板拒绝和设置导入。默认 Tauri 与 Prompt Service 同批的依赖图只在 Prompt Service 下包含 Tera。最新验收见 `data/prompt-engine-boundary-20261202/verification.json`。

启动依赖随交付闭包。托管 Host 只在启用 `embedding-local` 时解析 ONNX，安装目录中的库通过同一包签名、归属和 SHA-256 校验。RAG 在启用时读取外部 Qdrant 配置。没有外部地址时，已启用的 `qdrant-local` 提供校验后的可执行文件，RAG 进程只在本机监听，使用临时凭据连接，停用时结束子进程。默认 Core 生产依赖图排除了 API Embedding 和 FastEmbed 实现。显式 embedded 开发构建继续提供进程内后端。`a4n-config::onnxruntime` 统一维护本机库名称、路径和 loader 变量。

包状态初始化也已停止把 ServiceManager 配置当作安装事实：有 release manifest 时只认 manifest 闭包，没有 manifest 时只把 catalog 标记的必装包视为已安装；服务配置只决定启停。

当前已增加 `installed-packages.json` 安装锁格式、依赖闭包校验、离线 bundle 文件哈希校验和原子写入接口；`PackageStore` 会先把文件复制到 staging，再切换 bundle 目录和安装锁，并在主锁损坏或缺失时恢复备份、清理残留 staging。发布脚本提供 `bundle-manifest` 与 `installation-lock` 命令生成对应清单。

CLI 和 Host 管理命令已接入 `install-bundle` 与 `remove-bundle`；移除只删除目标包的锁记录，仍被共享依赖引用的 bundle 文件会保留，避免误删必需能力。

`install-bundle` 同时支持 `bundle_url` 和可选 SHA-256：Runtime 会限制下载大小、校验 HTTP 来源和哈希、拒绝 ZIP 路径穿越及符号链接，再复用同一个 `PackageStore` 安装事务。

验收：构建默认 core Host 时不再链接未选择能力的具体 Worker Client、FastEmbed、媒体 provider 和转换实现；安装新能力只增加包文件，不替换 core Host。将可选业务编排从 `a4n-orchestrator` 移出 Core Host 仍是下一阶段验收项。

图像交付边界补充：包合同 v3 将 `image-generation` 从 `ai-workflow` 中独立。文字包只依赖 Prompt/LLM provider，图像包依赖小说基础数据和 Image provider；漫画、视频、Galgame、Canvas 通过图像能力复用同一 Image Service。图像命令、图片任务准入和排空切到新归属；读取既有图片仍保留在基础数据 Worker。前端包 ID 列表由 Rust 合同生成，移除手工维护的重复清单。

真实图片安装夹具确认了更深的耦合：即使输入已是完整提示词，执行端仍通过 Prompt Service 渲染默认内容只有 `{{ prompt }}` 的 `image_generation_request` 模板。现已删除该默认模板、执行和预览中的再次渲染及相应模板标记，原始请求以最终提示词进入 Image Service；上游具体模板和 LLM 提示词生成继续保留。Prompt 合同升为 `prompt-render-v15`，拒绝旧 v14。旧通用模板的自定义内容不再影响后续图像请求，已保存的记录和历史生成成果不删除。

本批回执为 `data/image-capability-20261123/verification.json`，状态仍为 partial，绑定当前 Rust/资源源码、前端源码和 40 个独立程序。281 项定向 Rust、12 项前端、1440/390 像素浏览器、7 项 Agent CLI、22 项 Director CLI、默认 Host 编译、六项架构与发布清单门禁，以及 2387 项生成合同校验通过。五项打包回归通过，其中 Debian 夹具使用离线容器中的真实 `dpkg-deb`；不等于已安装实际 Tauri 产物。

真实 CLI 的文字集合只含 Prompt/LLM 与基础 Export 服务，不包含 Image Service；原始图像集合只含 Image 与基础 Export 服务，不包含 Prompt/LLM、模板目录或 ONNX。两者各完成两轮生成，中间实际停用并重新启用；图像预览没有旧模板标记，发送给 Mock 图片接口的提示词与用户输入完全一致。多能力组合中的 Director 仍能生成镜头描述和图片，文本子调用继续受父 Run 预算约束。初始原始图像任务因访问未安装的 Prompt Service 失败，旧二进制、日志和回执保留；删除转发层后复验通过。包含初始文字复验在内，共 148 次 chat、75 次 embedding、3 次图片 HTTP Mock 请求，零付费；自有进程及八个隔离数据库容器已清理。本批证明独立交付和运行依赖，尚未测得完整包的 Release 字节收益。

### 阶段五：拆分前端能力模块

目标：用户没有安装的能力不进入前端资源目录，也不出现在核心导航中。

改动：

- 五类业务页已从 `App.tsx` 的 Core import 图移除；Core 从已安装且启用包的 Host manifest 构造路由。
- Catalog schema v2 声明 module ID、owner、源码入口、导出名和路由；发布 manifest 校验 owner 并记录单文件模块 SHA-256。
- `build-capability-frontend-modules.mjs` 使用 Core 共享 React、Router、I18n、确认对话框、通知、脏状态及任务状态实例，避免模块形成第二套应用运行时。
- 能力模块以认证请求取回，并只接受安装目录中经签名 manifest 与 SHA-256 校验的内容；桌面远程模式在执行前再次复核固定信任根。
- hidden_package_ids 继续只表示用户界面隐藏偏好，不再承担安装语义。
- command manifest 的 package policy 继续作为后端准入唯一来源，前端只消费可用性结果。

   Core 前端构建裁掉了 Video、Canvas、Manga、Galgame、Agent 页面 chunk。真实 Chromium 使用生产 Core 构建和实际编译的 Agent 模块，验证了直接打开 `/agents` 时按需下载、更新时替换页面及停用时移除入口和路由。临时签名 Linux Native 已验证安装后从原生 IPC 读取 Manga 模块。能力模块固定采用生产 JSX，以匹配 Core 共享的 React 运行时。其他模块路由、生产信任根和跨平台原生设置页仍待验收。

   Agent 设置和提示词设置分别随 `agent`、`ai-workflow` 交付。签名包的设置面板元数据随启用状态返回。设置页沿用已有标题、快捷入口和草稿保护，只在打开面板时请求模块。真实 Chromium 使用实际编译模块通过 6 个回归场景，含未安装时隐藏、启用后键盘打开、停用后退出、草稿与切换语言。390 和 1024 像素下横向溢出均为零。隔离 Host 另验了签名提示词模块的读取与文件 SHA-256，以及停用后的清单刷新。

   模块清单 v3 从安装锁返回清单 SHA-256。模块请求、React 组件缓存以及桌面远程模式的签名复核都使用该哈希。Chromium 已验证刷新清单后，同版本的新构建重新请求并挂载页面，停用后路由和入口消失。

   Linux 冻结安装器复现了启用后设置卡片更新、提示词入口缺失。Host 可以在启停请求中直接返回终态，旧设置页只在轮询结束时通知模块刷新。两条入口现共用终态处理函数。1440 和 390 像素的 Chromium 回归通过键盘执行启停，两个终态各触发一次刷新，水平溢出均为零。修复后的 Video 与完整离线安装器在真实 WebKit 启用 AI Workflow 后立即显示提示词入口，并能打开已签名设置面板。回执见 `data/package-module-terminal-20261205/verification.json` 和 `data/release-native-current-20261205/verification.json`。
### 阶段六：能力包独立更新和清理

目标：支持单包升级、回滚、移除和离线恢复。

改动：

- Tauri updater 继续负责核心应用更新。
- 新增能力索引、包下载和包恢复协议。
- 包版本与 core、协议、目标平台和迁移版本做显式兼容检查。
- 移除包只删除可重建的程序和资源；业务数据、项目记录和用户创作成果保留。
- 对依赖包禁止直接移除，要求先处理依赖包或提供明确的停用提示。

Linux 签名夹具使用独立构建的测试公钥、隔离 PostgreSQL 和 Mock provider。核心启动时没有预写可选能力锁。Agent 安装操作先装两项依赖，下载 Agent ZIP 在 65,536 字节处取消，继续时只对 Agent ZIP 发起 Range。启用后实际完成一轮对话，Host 从已签名目录提供模块。重启后走便携离线索引，篡改归档被拒绝，还原归档后可重新安装并读取原有执行记录。随后将同一 Agent 可执行文件签入不同版本的归档，安装后显式回滚，核对版本、原有线程及零新增下载。证据见 `data/capability-signed-e2e-20261201/run-6/report.json`。

文件切换与启停共用 Host 生命周期锁，下载期间可以继续处理启停。移除在返回前写入终态，后台恢复等待正在执行的文件操作退出。移除时重新计算其依赖闭包，释放已无包引用的运行时版本，删除程序前同步主锁和恢复备份。回滚只追踪各归属自身的历史，保留其他包能恢复的版本。旧 `vector-provider` 和 `embedding-provider` 归属在安装锁和回滚快照恢复时撤销，签名覆盖的原目录继续保留。分开安装的 `rag-provider` 可继续使用。

更新后的首次启用失败会先收回进程，再在同一事务保存启用失败和待回滚记录。回滚期间禁止并发启用。恢复完成时保留原停用状态。Linux 隔离 CLI 将缺少 manifest 的 0.2.0 版本置为待启用，实际启用返回 `capability_unavailable`，随后自动恢复 0.1.0，重新启用通过旧 Worker 健康检查。该测试直接准备损坏的安装状态，证据见 `data/native-desktop-20261202/rollback-cli/report.json`。

安装、更新和回滚记录保存目标版本与清单 SHA-256。安装在文件锁内复核来源哈希，回滚在同一把锁内复核历史条目的哈希。重启时，安装锁已指向目标的更新可以补记完成，仍指向同版本其他构建的更新会失败并要求重新提交。升级数据库时保留历史操作记录，缺少清单哈希的未完成旧操作会明确失败。

Linux 隔离 PostgreSQL 和临时签名夹具验证了两个同版本构建。切换前中断的更新保留原安装条目，切换后中断的更新补齐终态。恢复和手动回滚均恢复目标哈希，重放旧操作 ID 不重装已经回滚的构建。两种中断状态通过在重启前准备数据库和安装锁复现。完整断电实测仍待验收。回执见 `data/package-file-identity-20261205/verification.json`。

`a4n-capability-catalog` 维护单份能力声明及持久任务归属。事务准入和停用排空复用同一缓存查询。Host 保留进程及工具归属校验，CLI 和桌面程序直接从进程目录读取发布清单路径常量。数据库、API 合同和 Service 协议的生产依赖图已排除发布进程目录，现有门禁检查这一边界。

Linux Release 对照仅修改视频 Worker 的目录握手版本。旧结构重编数据库库及 Service 协议，发布库哈希发生变化。新结构只重编进程目录，数据库库和协议由 Cargo 复用，发布库逐字节相同。按同一动态链接及剥离参数，重构后的数据库库减少 620,392 字节。证据见 `data/package-catalog-abi-20261211/build-comparison.json`。

用同一套 Core 安装临时签名的谱系包，创建并读取章节来源快照，再停用谱系。换用新版签名索引后，谱系包和其余安装条目保持原值，只有 `source-snapshot-reader` 从 0.1.0 升至 0.1.1。重新启用后启动新构建的 Release Worker，原快照结果、Core PID 和 33 个 Core 文件哈希一致。两批 Worker 使用相同的数据库库哈希。另通过 256 项 Rust、51 项 Python、30 项 Core CLI 检查。28 个包选择结果及七份生产前端模块与 v16 发布批次一致。证据见 `data/package-catalog-abi-20261211/verification.json`。

首次发布目录拆分后的 Core 时，引用旧库哈希的归档需要和新库配套发布。此后的兼容更新可沿用已安装 Core 的库。数据库实现、编译特性或工具链变化引起的 ABI 变更仍按实际库哈希校验。

当前发布入口将数据库 Worker 与无数据库的 Service 分开构建，Import Service 的 ZIP 解码仍单独编译。此前全量组件修改一项供应商依赖，就可能改变数据库库的传递特性。拆开 Service 后，Agent 的本机 HTTP 回调仍通过 Reqwest 在数据库构建组中启用了三处额外特性。回调现在使用现有 Hyper 依赖，沿用 Control 的鉴权、错误合同和 SSE。中文多字节跨数据块时，先合成完整事件再解码。

Linux x86_64 实际构建中，Core、完整组件与单独 Agent 加迁移器的数据库库哈希一致。单独构建的 Agent 程序与完整组件中的同名程序逐字节一致，使用 Core 的实测库完成委派、修订和在线流式取消。与上一批 Release 相比，Agent Worker 由 16,859,576 降到 14,915,616 字节。Core 与完整集合的 25 个基础程序仍受构建集合的其他特性影响，数据库库与 Rust 标准库已消除这类变化。证据见 `data/release-build-groups-20261214/build-group-identity.json` 和 `data/release-build-groups-20261214/agent-release-cli/report.json`。

旧全量构建给 Hyper 启用了 HTTP/2，即使基础 Worker 自身只声明 HTTP/1。使用同一份冻结源码、相同 Release 参数，只启用 `hyper-util/http2`，Admin Worker 从 3,167,096 增至 3,997,816 字节。新增的 830,720 字节接近该 Worker 在两批正式构建中的差值。新版 Agent 归档独立暂存时使用 Core 新库通过装载检查，换用上一批 Core 库时被拒绝。见 `data/release-build-groups-20261214/http2-probe/sizes.json` 和 `data/release-build-groups-20261214/legacy-stage.log`。

Linux 下分别构建 Agent、Manga、Video、Galgame、Canvas、Source Snapshot 和 Import Review Worker。每次保留同一迁移器构建特性，七组数据库库依赖均与 Core 一致。编译目录变化后，新库与已交付库只在 ELF Build ID 上有差异。七组新程序使用从现有 Core 安装器解包的数据库库和 Rust 标准库，均通过重定位检查及单包暂存。发布索引记录的是现有用户安装的库哈希。见 `data/worker-release-independence-20261214/worker-compatibility.json`。

单包发布工具现可用 `stage --owned-package` 暂存一个能力归属，再以 `seal --base-index` 验证原索引签名并生成独立版本。新索引保留 Core 版本与其他归属，更新归档按 SHA-256 命名。打包时核对协议、平台、能力依赖和实际链接库指纹。篡改基线触发签名校验失败，输出目录为空。命令见[能力包发布文档](../development/capability-packages.zh.md#更新单个在线能力包)。

视频规划身份构造从 `a4n-video-contract` 移到视频 Host 合同。Core 复用整份规划和 Video Worker 发布规划共同调用它，数据库继续复用持久身份校验。同配置 Linux Release 共享数据库库的相关导出符号由 1 降至 0，库减少 6,088 字节，Worker 增加 14,248 字节。新版 Worker 通过现有 v25 库的重定位，并以同一库完成签名选装后的导演流程。两版都使用 `video-record-v25` 合同。

隔离 HTTP 签名索引的 12 个归属中只有 Video 条目变化。用户安装 0.1.0、停用后更新到 0.1.1，下载请求只读取一份新版 ZIP。新版 Release Worker 通过 43 项导演检查。显式回滚到 0.1.0 没有下载，原项目规划视图、Core PID 和 33 个 Core 文件哈希一致。另通过 570 项 Rust、24 项打包、30 项空装 Core CLI、43 项开发导演 CLI 和 53 条模型请求对照。回执见 `data/video-planning-abi-20261213/verification.json`。

官方 Core 的默认在线入口现为 `a4n-capability-registry` 分支上的对应版本及平台快照。索引的原始 UTF-8 字节和 Minisign 签名放在同一响应里。Capability Registry 工作流随 Core 发布初始化三平台快照，也可单独推进一个能力版本。它按 Core tag 复核签名、对应目录、归档和包内清单，公开已验收的归档后再通过 Git 提交切换快照。能力归档使用单独的 prerelease 标签，桌面 updater 继续读取 Core 的 `latest`。

隔离 Git 验收模拟了归档已公开、Git 推送被拒绝。旧快照逐字节保留，重跑复用已公开归档并推进快照，重复运行保持同一提交。该场景用本地传输模拟 GitHub，并用实际 Minisign 签名校验 Linux 归档。另验证了三平台初始快照、篡改归档拒绝和其他平台版本保留。

本地 HTTP 端到端验收每次刷新只请求一个快照。篡改快照触发签名错误，已验证的缓存仍保留。Video 独立更新只读取一个 ZIP，回滚零下载，Core PID 和 33 个 Core 文件哈希一致。17 项 Rust、25 项发布及打包检查、30 项空装 Core CLI、24 项签名更新 CLI、43 项 Release 导演检查和 actionlint 通过。本批未进行真实 GitHub 发布和生产签名，Windows/macOS 原生验收沿用总体待办。见 `data/official-capability-registry-20261213/verification.json`。

Canvas v9 在同一 Core 桌面安装上独立更新。配套的 0.1.0 先从本地签名索引安装。独立构建的 0.1.1 使用 Core 实际交付的共享库完成单包暂存和签名，签名索引只推进 Canvas。真实 WebKit 验收中，停用后更新只下载一份新归档，回滚无下载。升级前后导入的音频均保留，其他能力安装条目、Core 进程和 33 个 Core 文件哈希一致。两份包沿用 v9 合同，v8 到 v9 的首次安装需要配套 Core。见 `data/release-canvas-audio-v9-20261214/verification.json`。

v16 发布组件配套运行库均可加载。把 v16 Video Worker 交给 v14 的数据库动态库，符号解析缺少 11 项。同一对构建的其余五个数据库 Worker 均可解析符号，安装器仍会按库哈希拒绝混装。符号解析只能证明符号存在，类型布局和行为兼容仍需独立验证。见 `data/release-video-segment-plan-owner-20261211/shared-runtime-comparison.json`。

## 7. 数据和合同迁移

现有数据库中的 host_package_state、host_package_operation 和用户偏好需要保留。迁移规则如下：

- 必装包迁移为 installed + enabled。
- 当前 legacy bundle 中能通过校验的可选包迁移为 installed，启用状态沿用现状。
- legacy bundle 中不存在或校验失败的可选包迁移为 missing，不能自动启用。
- 已停用包保持 installed + disabled，不要把停用误认为未安装。
- 未完成生命周期操作继续由现有恢复 worker 接续；新增安装事务使用独立 operation 状态机。
- 业务数据不随包移除；包迁移只允许向前执行并保留回滚所需的旧版本锁文件。

协议版本需要显式递增：

- PackageManifest schema version。
- PackageCatalog contract version。
- Host/package RPC protocol version。
- 每个 Worker/Service 的 capability version。
- 前端 module manifest version。

旧 ReleaseManifest 版本只用于一次性转换，转换后运行时只读取新安装锁格式。

## 8. 安全边界

- 只接受官方或受信任 registry 的签名索引和归档。
- 包归档解压拒绝路径穿越、绝对路径和越界符号链接。
- 文件哈希、签名、目标平台、核心版本和协议版本全部校验。
- 前端资源和二进制使用同一包签名，不允许通过配置注入未验证入口。
- 安装、更新、移除操作使用临时目录和原子锁文件切换。
- 包权限声明只描述能力范围，实际 Host command 仍由后端 command manifest 和用户权限校验。
- 包管理下载日志和错误不能泄露 token、用户数据路径或私密配置。

## 9. 验证门禁

### 包格式和解析

- manifest schema、依赖闭包、重复包 ID、未知服务、版本范围和目标平台测试。
- 缺失文件、错误哈希、错误签名、路径穿越和损坏归档测试。
- 安装锁原子切换、重复请求和进程中断恢复测试。

### 运行时

- core-only 启动不发现未安装服务。
- 选中包只启动自己的 Service/Worker；共享服务只启动一次。
- 停用过程继续覆盖 generation、queue、Agent run 和外部 provider job 排空。
- 重启后未完成安装、更新和停用事务可恢复。
- 包依赖缺失时命令返回 not_installed 或 capability_unavailable，不使用隐式 fallback。

### 前端

- 未安装能力没有路由、导航、chunk 和设置面板。
- 安装后模块注册、卸载后路由移除、更新后资源哈希切换。
- 下载进度、校验失败、空间不足、重启要求和恢复状态可见。

### 发布和体积

- core-only、novel、ai-workflow、manga、video 和 full offline 组合分别构建。
- 每个归档使用 scripts/checks/package_size.py 记录压缩字节、解包文件字节和文件清单。
- CI 对每个组合保存基线并阻止未解释的体积回归。
- Linux、Windows、macOS 分别验证 binary resolver、共享运行库、签名和安装器布局。

### 用户路径

CLI mock-provider E2E 和浏览器 E2E 覆盖：

1. 安装 core-only。
2. 查看可用能力和依赖。
3. 下载并安装一个能力包。
4. 启用并执行一次真实合同调用。
5. 重启后恢复已安装能力。
6. 停用时阻止新任务并等待在途工作结束。
7. 更新失败回滚到旧版本。
8. 移除能力后保留用户数据并明确显示不可用功能。

## 10. 完成标准

重构完成后应满足：

- 最终用户不需要源码、Cargo 或本地编译环境。
- core-only 安装包不包含未选择能力的 Worker、Sidecar、前端资源和能力专属运行库。
- 用户安装能力包不替换核心 Host，也不改变其他能力的进程边界。
- 能力安装、启用、停用、更新、回滚和移除均可恢复、可审计、可幂等。
- PackageInstallationState 来自实际包仓库和校验结果，不再由 ServiceManager 配置推导。
- PackageLifecycle 继续负责工作排空，但不再冒充包安装器。
- 逻辑包 catalog、进程 catalog、安装锁和命令 manifest 各自只有一个责任来源。
- 发布流水线可以构建全部候选能力，但默认交付只包含核心和用户选择的能力集合。

## 11. 体积收益边界和测量方式

体积收益必须按实际交付集合测量，不能用“代码功能数量”推算：

- 阶段零主要减少启动进程、端口、内存和运行时故障面；它本身不会删除已打包文件。
- 阶段一和阶段二把安装状态从 Service 配置改成真实文件状态，为按包交付提供事实基础。
- 阶段三直接从归档中删除未选 Worker、Service、前端资源和运行库，这是首次安装体积的主要收益来源。
- 阶段四减少 Core Host 的编译依赖和二进制代码，但不会改变已选能力包的独立进程边界。
- 用户选择全部能力时，总体积仍接近完整集合；用户选择少量能力时，初始包和磁盘占用按依赖闭包减少。

每次发布至少生成四份可比较的清单：

1. core-only：catalog 标记为必装的能力闭包，当前包含 Platform、NovelManagement 和 Export。
2. novel：catalog 中 `novel` 集合的完整闭包。
3. media：catalog 中 `media` 集合的完整闭包。
4. full-offline：catalog 中 `full` 集合的完整闭包。

每份清单记录压缩字节、解包字节、文件数量、进程数量、前端资源数量和每个 package 的贡献。只有 package set、工具链、目标平台和源码固定后，前后数字才可比较。

2026-11-24 已完成 Linux Release 服务套件的当前源码实测，回执为本地 `data/release-size-20261124/verification.json`，逐文件清单和归档位于该目录的 `final/`。该范围包含正式 Release 配置构建的 Server、Control、Edge、CLI、迁移器、选定 Worker/Service、对应前端、模板和运行库；不包含桌面主程序及原生安装器，不能把下表作为整个桌面完整包的最终大小。Core/Novel 使用 Core 前端，Media/Full 分别使用各自裁剪的前端，归档使用同一确定性 gzip 参数。

首轮确认两项发布冗余和一项交付缺陷：数据库动态库的 `.rustc` 编译器元数据不参与运行时加载，却随库进入安装目录；Rust 标准动态库还携带调试段；Tauri 的标准库复制通配符被引号包住，实际没有展开。现由两个发布入口共用运行库复制函数，只对 Linux 的交付副本移除编译器元数据和调试段，保留链接用的原库；修正通配符并在标准库缺失时报错。Windows/macOS 目前原样复制，不能套用 Linux 收益。

最终对比使用同一批程序和相同前端，唯一差异为共享运行库交付副本的编译器元数据与调试段。两侧都补齐同一份必需 Rust 标准库，避免将缺文件误计为收益。单位为 MiB，按 1,048,576 字节计算。

| 集合 | 原文件字节 | 精简后文件字节 | 原 gzip 归档 | 精简后 gzip 归档 | 归档缩减 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Core | 343.42 | 287.98 | 130.95 | 108.74 | 16.96% |
| Novel | 343.42 | 287.98 | 130.95 | 108.74 | 16.96% |
| Media | 406.96 | 351.52 | 154.54 | 132.32 | 14.38% |
| Full 服务套件 | 485.80 | 430.35 | 183.43 | 161.22 | 12.11% |

每个集合的文件字节减少 58,142,136 字节，约 55.45 MiB。数据库动态库从 87,307,072 字节降到 33,074,704 字节，加载段（仅忽略 ELF 段表位置）与 13,353 个运行时导出保持一致。其余收益来自标准库调试段。44 个 Release 程序的加载依赖均可解析，其中 30 个程序共享数据库动态库。

本批最终回执绑定源码 `4fb782122790675859f422b5d7bcacd74b22333e1b436137ca053f3d07e95d28`、前端源码和全部 44 个 Release 程序。14 项 Rust 加载与进程测试、4 项运行库复制测试、5 项打包回归、6 项架构与发布清单门禁、Tauri 编译及格式检查通过。两套独立安装分别完成两轮文字或图片任务，期间实际停用并再启用；7 项 Agent 和 22 项 Director CLI 检查通过，文本子调用的父预算关联保留。初始缺库失败、测试夹具错误和修复前程序均保留；本批 146 次 chat、75 次 embedding、3 次图片请求全部使用 Mock，零付费。自有进程及 5 个隔离数据库容器已清理。该回执状态继续为 partial，桌面安装器、生产签名、其他平台及整体架构剩余项不据此宣布完成。

实测同时发现，Release 的基础 Worker 启动没有设置共享库搜索路径；debug 静态链接程序不会暴露此错误。基础与可选 Worker 已接入同一加载路径规则，Sidecar 的目录推导复用该实现。当前最大单个程序为约 112.05 MiB 的 Control，Core 也会携带它。删除发布元数据后仍须继续将可选业务编排迁出 Core；共享 Rust 数据库 dylib 还绑定编译器与构建 ABI，不能仅凭 RPC 合同兼容就认为可选包可独立替换。

本批当前依赖图进一步定位了编译边界：Server 启动器有 210 个依赖包名，不含 Orchestrator 或 AgentApplication；实际承载业务的 Control 有 493 个依赖包名，仍含两者。两个图都已排除 Agent engine、FastEmbed 和可选 typed Worker Client。该结果保存于 `data/release-size-20261124/host-graph.json`，反映编译依赖，不等于每个依赖的全部代码都会链接入最终程序。后续物理拆分须收缩 Control 的业务图，不能以 Server 启动器已经变小代替整个 Core 的验收。

以同一批历史 Release 程序组合出的签名便携全量归档为 168,205,621 字节，包含 Core 和 17 份独立 ZIP。仅 Core 为 112,960,872 字节，直接预装全量的服务套件为 167,868,827 字节。两种全量归档相差约 0.20%。按需分发主要减少首次下载，包含全部本地能力时仍要消除重复链接与可选进程资源。实测清单在 `data/capability-full-offline-composition-20261201/verification.json`，范围为历史 Linux 服务套件和临时签名。

Agent 应用迁出及离线索引接入后，Linux Release Control 从 116,468,736 字节降至 115,262,776 字节，少 1,205,960 字节，约 1.04%。新旧程序采用 fat LTO 和 strip。该次构建早于文件操作竞态修复与旧锁迁移，测量只覆盖单个 Release 程序。程序哈希和其他 Host 组件差异见 `data/capability-agent-host-rpc-20261201/release-host-bytes.json`。

默认桌面安装器只交付 Native 所需的程序。`a4n-tauri` 已链接 Host 装配和 Control 路由。独立的 `a4n-control`、`a4n-server`、`a4n-edge` 和 `a4n` 由本机 HTTP 拓扑使用，当前只在显式指定 `--with-local-server` 时加入桌面包。发布流水线为默认桌面安装器构建候选组件时也排除了这四个程序。

2026-12-02 实际打包的 Linux x86_64 Core `.deb` 使用同一桌面主程序和同一公共文件集合。含本机 HTTP 的版本为 164,645,420 字节（157.02 MiB），Native 为 108,506,398 字节（103.48 MiB），减少 56,139,022 字节（53.54 MiB，34.10%）。解包后只少上述四个程序，共 137,123,000 字节（130.77 MiB）。实测报告为 `data/native-desktop-20261202/final/comparison.json`。

2026-12-02 使用同一批 Linux x86_64 Release 程序测量原生安装器。两份解包树各用 `dpkg-deb --threads-max=1 -Zgzip -z9` 重打，33 个公共文件的 SHA-256 逐项一致。完整离线增加 21 个能力 ZIP、索引和签名。旧对照混用了 xz 和 gzip，以下是修正结果。证据见 `data/native-release-current-20261202-2/same-compression/comparison.json`。

| 组合 | 安装器 | 解包文件合计 |
| --- | ---: | ---: |
| Core | 112,155,420 字节（106.96 MiB） | 294,526,669 字节 |
| 完整离线 | 199,846,838 字节（190.59 MiB） | 382,660,419 字节 |
| 增量 | 87,691,418 字节（83.63 MiB） | 88,133,750 字节 |

完整离线保留所有能力程序。其中 Qdrant ZIP 占 27.46 MiB，Core 桌面主程序在解包后为 132.13 MiB。系统 WebKit/GTK 和运行时按需获取的模型权重单独计量。83.63 MiB 是同批完整离线相对 Core 的交付差值。同功能完整包的前后收益按前述服务套件 12.19% 的实测口径记录。两份测量归档使用临时信任根，原始 Tauri 更新器签名未通过。

实际原生安装另用同一 Release 主程序。首次启用 RAG 复现了 Host 与 RAG 嵌入不同临时公钥导致的外部程序签名校验失败。补齐本批夹具的 RAG v3 公钥后，WebKit 实际安装和启用通过 28 项，报告在 `data/native-release-current-20261202-2/release-offline-matched-e2e/report.json`。

同一 Linux x86_64 Release 构建的向量能力归档使用临时信任根签名。以下是所选可选归档的合计，Core 公共文件、索引、Qdrant 程序和模型文件另计。签名、逐文件 SHA-256 和动态依赖见 `data/embedding-delivery-20261202/release-archives/comparison.json`。

| 选装组合 | ZIP 合计 | 解包业务文件 |
| --- | ---: | ---: |
| RAG | 3.80 MiB | 9.57 MiB |
| RAG、API Embedding | 6.36 MiB | 16.05 MiB |
| RAG、本地 Embedding | 16.39 MiB | 43.33 MiB |
| RAG、API Embedding、本地 Embedding | 18.95 MiB | 49.81 MiB |

ONNX Runtime 的 22,065,056 字节由本地 Embedding 归档唯一持有。本地 Release 进程使用发布运行库和缓存中的 BGESmallZHV15，验证生成 512 维有限数值向量。两个后端都选装时，归档总量包含两个独立进程各自的程序。

临时信任根的 Linux 安装验收通过 55 项 CLI 检查。先以 Core 启动，再分别安装三个选装包。关闭 API 后仍可保存、接收预计算向量并重启；移除本地 Embedding 后安装目录没有 ONNX，API 检索和已保存正文依然可用。发布布局、两种 Sidecar 的真实进程和隔离数据库回归见 `data/embedding-delivery-20261202/verification.json`。

发布时先校验 Qdrant v1.18.3 的上游归档，再从 Linux ELF 移除非运行必需符号并签名。可执行文件从 88,707,704 字节降至 74,053,560 字节，签名 ZIP 从 30,564,637 字节降至 28,793,053 字节（27.46 MiB）。当前 RAG 和 API Embedding 的签名 ZIP 合计为 6.60 MiB，选择本机 Qdrant 后合计为 34.06 MiB。Qdrant 程序和许可证只进入 `qdrant-local` 归档。Core 公共文件、模型文件和索引数据另计。2026-12-01 的离线体积记录假设 Qdrant 已在外部部署，比较同等功能的完整离线交付时须计入本机存储程序。证据见 `data/qdrant-delivery-20261202/release/comparison.json`。

Linux 本机路径使用剥离符号后的临时签名归档，通过了 79 项 CLI 检查。正常关停、强制结束 Qdrant、强制结束 RAG 及重新启用均验证后续进程数量和检索结果。卸载后回收程序，494 个索引文件逐个比对哈希一致。显式外部 Qdrant 的签名路径另通过 55 项 CLI 检查。Windows x86_64 和 macOS ARM64 验证了上游归档哈希和发布布局，实际运行与异常退出清理仍待验收。回执见 `data/qdrant-delivery-20261202/verification.json`。

RAG v4 将 Qdrant 程序的签名、哈希和路径检查交给现有安装仓库和 ServiceManager。监督器在启动及重启前校验文件，将绝对路径传给 RAG。RAG 保留向量连接和子进程生命周期，删除对安装锁、公钥和进程清单的直接依赖。临时签名的 Host 与工作树构建的 RAG v4 完成 97 项隔离 CLI 检查。篡改 Qdrant 后拒绝启动且 Core 健康，恢复原文件后重新启用并检索成功。卸载仍保留逐个核对过的 494 个索引文件。另通过 94 项 Catalog、RAG 和 ServiceManager 单测，以及独立 Qdrant 进程回归。证据见 `data/managed-rag-supervisor-20261202/e2e-v2/report.json`。

构建中修复了 Tauri 拒绝未匹配资源通配符的问题。资源清单现在根据目标平台声明确切的数据库动态库、Rust 标准库和所选 ONNX 文件。解包启动还复现了两个错误。首先，子 Worker 没有收到桌面共享库目录。修正诊断路径后，加载器找到库但仍报 `undefined symbol`。`--no-build-sidecars` 从后来编译 Host 的目录取到了同名数据库库，已准备的 Worker 需要另一份。Tauri 现在传递资源根目录，并直接复用准备目录中的同批程序和运行库。便携构建把各自的 Host 工具和共享库组件集中为两次 Cargo 构建，避免逐个组件切换后留下不匹配的共享库。

最终 `.deb` 在空的隔离 PostgreSQL 上通过 Native 管理员引导、真实 WebView 登录及功能包页验证。三个核心包已启用，十个可选包均未安装，24 个核心 Worker 独立运行。含本机 HTTP 的同批安装包通过真实 HTTP 健康、CLI 合同、登录、首次保存章节和 TXT 导出，两种模式均使用安装包内的运行库。验收记录在 `data/native-desktop-20261202/final-native-smoke/fresh-final/report.json` 和 `data/native-desktop-20261202/final/smoke-http-authoring-final/report.json`。桌面程序链接早于发布工具清单去重，去重后的 44 项与构建时逐项一致，另有 39 项 Rust catalog 测试通过。

随后已修复通用协议的归属缺口：原 `a4n-worker-contract → a4n-api-contract` 会因 Agent 专用消息和 `command_runtime_config_policy` 把全量命令表带入基础传输依赖。Agent wire 已迁回已有 owner，策略查询仍复用唯一命令声明；`a4n-error → a4n-domain` 也已切断。独立 Cargo normal/build 图中，通用错误库、Worker 合同、Worker runtime、Worker client 分别包含 13、18、68、114 个不同依赖包名，只含各自需要的基础 A4N crate。此后其他业务 Worker 仍须按自己的合同核对 API 依赖，不能用基础传输已收敛代替全部业务合同精简，也不能将这次编译图变化直接折算成 Release 字节收益。

提示词和设置面板拆分后，Core 前端生产构建少 4 个 JS 文件，JS 合计减少 53,757 字节，逐文件 gzip 合计减少 15,176 字节。默认 Control 的 Linux 开发版程序从 302,269,144 字节降至 293,687,112 字节，两个构建均关闭调试信息和增量编译。程序符号归属仍显示 `a4n_orchestrator::video` 的直接文本符号占约 2.47 MiB。视频 Worker 已持有记录读写，Host 仍运行 `run_video_generation_task` 和 `run_video_prompt_generation_task`。下一步应按其持久任务、断点、取消及模型调用边界迁出执行编排，再复测同功能 Release 安装器。证据见 `data/prompt-engine-boundary-20261202/frontend-byte-comparison.json` 和 `control-dev-text-attribution.json`。

视频时间线迁移后，Linux 开发构建中可直接归属于原时间线模块的 Control 文本符号由 137,228 字节降至 4,150 字节，Video Record Worker 的时间线模块为 145,900 字节。该数据只统计可按模块名归属的代码符号，当前批次尚未重测同功能 Release 安装器。证据见 `data/video-timeline-worker-20261203/timeline-text-attribution.json`。

插入草稿准备迁出后，Worker 客户端将通用 HTTP 收发从泛型请求函数提取到同一个字节传输入口，范围随具体合同变化的代码集中在序列化和反序列化。同配置的 Linux 嵌入式开发构建中，两处精简共减少 Control 1,779,584 字节（约 1.70 MiB）。可归属的 Worker 请求收发文本符号合计由 1,421,734 字节降至 672,239 字节。证据见 `data/video-insert-preparation-20261203/embedded-control-attribution.json`。

默认 Linux 开发构建的受控对照中，删去视频记录的 Host 重复实现后，Control 减少 36,680 字节，其中旧更新和采用方法的 13,438 字节可直接归属。当前 Core 仍包含视频、漫画、Canvas 和 Galgame 的编排。这四个模块的可归属文本符号合计约 4.74 MiB。证据见 `data/video-insert-preparation-20261203/video-owner-controlled-attribution.json` 和 `data/video-insert-preparation-20261203/remaining-orchestrator-text.json`。

Canvas 运行计划迁出后，Linux 调试产物中可归属于旧规划和准备模块的 Control 文本符号从 72 个、44,182 字节降为零。Canvas Worker 中可归属于新计划模块的符号合计 29,434 字节。两组统计按符号归属计算，包含协议编解码与共享库在内的安装包体积仍需通过同源 Release 测量。见 `data/canvas-graph-plan-worker-20261205/verification.json`。

`video-record-v8` 的同配置默认 Linux 开发构建中，Control 减少 134,496 字节。迁走的准备方法有 35,392 字节旧符号从 Control 移除。Video Record Worker 增加 795,368 字节，两者合计增加 660,872 字节。单条准备和批量校验各增加一组请求及响应类型，现有泛型 RPC 在这些类型上分别生成信封编解码和调用路径。Control 中可按 `WorkerRpcClient::command_with_principal` 归属的符号从 333,737 字节增至 343,495 字节。此批量测覆盖默认开发程序，完整 Release 体积仍待验证。证据见 `data/chapter-video-preparation-20261203/attribution.json` 和 `data/chapter-video-preparation-20261203/rpc-text.json`。

`video-record-v9` 与已有 v8 Linux 开发样本使用同一 Cargo profile，Control 增加 1,186,592 字节，Video Record Worker 增加 443,280 字节，两者合计增加 1,629,872 字节。迁出的成片选择和时间线排序符号已从 Control 消失。同一 profile 的不同构建批次包含其他编译图差异，程序总字节只能作为当前开发样本对照。Core、Video 和完整集合的发布选择一致。最新 Release 安装器仍需同源重建并测量。见 `data/video-assembly-worker-20261204/verification.json`。

Linux 临时签名离线夹具复用同一个索引，选择视频和谱系查看后，选装 ZIP 从 90,835,483 字节降至 62,042,430 字节。省去的 28,793,053 字节来自本地 Qdrant。43 项检查覆盖缺失归档拒绝、视频与谱系共享 Worker、重启、卸载和签名模块在 Chromium 实际加载。证据见 `data/video-insert-preparation-20261203/offline-selection-e2e/delivery.json` 和 `data/video-insert-preparation-20261203/offline-selection-e2e/run/report.json`。

Linux Debian 发布改用 xz 压缩 Tauri 生成的控制和数据 tar，之后重新签署最终 `.deb` 字节。下表取同一份已构建负载做 gzip 9 与 xz 6 对照。两组的控制和数据 tar 解压后逐个核对 SHA-256 相同。程序、安装脚本、权限、共享库和完整离线包的所有选装归档字节一致。

| Linux x86_64 安装器 | gzip | xz | 下载缩减 |
| --- | ---: | ---: | ---: |
| Core | 106.96 MiB | 62.67 MiB | 41.41% |
| 完整离线 | 190.59 MiB | 146.01 MiB | 23.39% |

体积变化来自同一安装内容的压缩。解包占用和进程数量沿用原数据。这一对照使用 2026-12-02 的冻结 Release 产物，结果、布局检查和临时更新签名验证见 `data/debian-compression-20261203/`。

签名和运行库配套的离线夹具采用同样对照，从 190.43 MiB 降至 145.86 MiB。重压缩包解开后使用隔离 PostgreSQL 和真实 WebKit，通过登录、选装、启用等 28 项检查。16 个可选进程各运行一份，5 个签名前端模块经 Native IPC 读取成功。本机一次数据 tar 解压测量由 2.31 秒增至 3.50 秒。见 `data/debian-compression-20261203/verification.json`。

该离线夹具内的 21 个签名 ZIP 合计 87,957,825 字节。其中 Qdrant 占 27.46 MiB，本地 Embedding provider 占 12.76 MiB，Prompt 和 LLM provider 占 9.10 MiB。完整离线包交付这些已压缩的独立文件，外层压缩的收益主要来自 Core 的程序和运行库。选择外部 Qdrant 的部署可省掉其 ZIP，保留本地向量库的完整集合继续计入这部分成本。

迁移预检移出桌面程序后，同配置 Linux Cargo Release 对照中，`a4n-tauri` 从 133,848,776 字节降至 127,458,024，`a4n-migration` 从 17,097,896 增至 17,156,912。两个程序合计减少 6,331,736 字节，约 6.04 MiB。145 项迁移模块测试通过，Debug 和 Release 的真实迁移器都用只读 PostgreSQL 连接完成预检。完整安装器体积沿用上方独立测量。见 `data/migration-process-boundary-20261203/verification.json`。

### 2026-12-03 Linux x86_64 Release

两份安装器使用同一份 Core 主程序、运行库和基础 Worker，均使用 `xz -6 --threads=1`。逐文件核对的 33 个公共文件哈希一致。完整离线增加签名索引、索引签名和 22 个选装归档。完整离线使用 Tauri 的 `bundle` 命令复用已编译的 Core。以下解包字节包含离线 ZIP 文件，解压安装各个选装 ZIP 后的文件及用户数据另计。

| 组合 | 安装器 | 解包文件合计 |
| --- | ---: | ---: |
| Core | 62,690,316 字节（59.79 MiB） | 284,468,229 字节 |
| 完整离线 | 150,545,920 字节（143.57 MiB） | 373,085,522 字节 |
| 增量 | 87,855,604 字节（83.79 MiB） | 88,617,293 字节 |

按实际签名归档计算，Core 加文字能力下载 68.96 MiB，加 Canvas 及其依赖下载 83.86 MiB。完整离线的 22 份 ZIP 合计 84.50 MiB，最大的两份是 Qdrant（27.46 MiB）和本地 Embedding 运行包（12.76 MiB）。Core 解包后的 `a4n-tauri` 为 122.38 MiB，`liba4n_db.so` 为 31.75 MiB。Core 仍链接可选业务编排，且交付共享数据库库。需要分别测量这两处拆分对 Core 和同功能完整包的影响。

从解包目录运行的 WebKit 使用独立 PostgreSQL。Core 通过首次登录、必装包状态与离线索引缺省检查。完整离线通过 28 项检查，启动 16 个可选进程并通过 IPC 读取七个签名前端模块。验证使用临时信任根，原始 gzip Core 的临时更新签名已核对，重压缩的 xz 安装器用于本地实装。回执见 `data/capability-release-20261203-current/verification.json` 和 `data/capability-release-20261203-current/comparison.json`。

2026-12-04 使用这批冻结的 Linux x86_64 Release 负载重打安装器。22 份能力归档从 Deflate ZIP 改为 Zstandard ZIP，合计由 88,600,960 字节降至 66,342,443 字节。完整 `.deb` 的外层继续使用 xz 6，从 150,545,920 字节降至 128,754,952 字节（122.79 MiB），减少 20.78 MiB，降幅 14.47%。33 个安装器公共文件、归档内程序及资源逐项核对 SHA-256；临时签名和索引随新归档重签。Rust ZIP 读取器完整读取 22 份归档，安装器布局检查通过。签名与解包对照见 `data/capability-zip-codecs-20261204/verification.json`。最新源码的 Native 实装与生产签名仍待验收。

同批实际 ELF 依赖显示，Agent、Manga、Canvas、Video Provider、Source Snapshot Reader 和 Import Transform 直接链接 Core 的 `liba4n_db.so`。这六个包的独立更新需要核对共享数据库库的构建 ABI。只读取前端资源的能力包没有这条依赖。证据见 `data/capability-zip-codecs-20261204/core-runtime-linkage.json`。

2026-12-05 用另一批 Release 的同名数据库库运行符号解析，Canvas、Agent 和 Video Record Worker 分别缺少 22、47 和 94 个符号。配套库均通过。发布器现在按实际二进制的依赖生成每个包的运行库指纹，Linux 在签名前检查实际加载的库和符号。22 个 Linux 包中，6 个要求数据库库和 Rust 标准库，6 个只要求 Rust 标准库，10 个没有这两类共享库依赖。各包继续引用 Core 的库，清单 v2 和更新后的临时签名共使 22 份归档增加 1,608 字节。归档内代码和资源逐项核对 SHA-256 相同。

离线打包和在线安装依据签名索引预检所选依赖闭包，安装仓库用清单哈希确认依赖的确切版本，并在启用和回滚时检查实际库。Linux 临时签名实装中，错配库使新安装在暂存前失败，安装锁保持原值。已安装的 Source Snapshot Worker 在启动前被拒绝，Core 仍可用。同一 Core 上可安装没有共享 Rust 依赖的 Qdrant，恢复配套库后谱系包正常启停。回执见 `data/shared-runtime-abi-20261205/verification.json`。Windows 和 macOS 的安装器签名、加载路径和实装仍待运行验证。

### 2026-12-05 Linux x86_64 Release

下表来自同一批 Release 组件和临时签名的实际安装器。Debian 控制与数据归档和 RPM 负载均使用 XZ 6。括号内为离线归档数量。解包文件字节包含 ZIP 本身，用户安装 ZIP 后展开的文件另计。

| 组合（选装归档数） | `.deb`（MiB） | `.rpm`（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core、Novel（0） | 59.86 | 61.04 | 284,632,613 |
| AI Workflow（2） | 66.54 | 67.77 | 291,724,650 |
| Manga（7） | 73.61 | 74.84 | 299,166,827 |
| Video（8） | 77.37 | 78.66 | 303,186,988 |
| Canvas（7） | 77.66 | 78.93 | 303,465,174 |
| Media（10） | 79.19 | 80.46 | 305,068,522 |
| 完整离线（22） | 122.93 | 124.27 | 351,053,757 |

完整离线 RPM 的 Gzip 6 对照件为 179,490,243 字节，XZ 6 为 130,305,613 字节，减少 49,184,630 字节（46.91 MiB，27.40%）。解包后 57 个文件逐项一致。完整 `.deb` 相比上一批同格式增加了 146,800 字节。22 份选装归档合计 66,400,231 字节，其中本地 Qdrant 与 Embedding 合计 31,948,416 字节，占选装归档的 48.11%。体积、文件哈希及各组闭包见 `data/release-current-20261205/installer-layouts.json`。

Core 的 `.deb` 和 `.rpm` 均通过真实 WebKit 的首次登录和进程闭包检查。冻结版 Video 及完整离线包成功安装并启用所选能力，完整离线启动 16 个选装进程并通过 Native IPC 读取七个签名模块。两组选装在自动刷新设置入口的断言失败，手动触发刷新后能打开签名提示词面板。配套 Release CLI 通过 30 项 Core、49 项文字和 60 项 Canvas 检查。快照、产物哈希和各项结果见 `data/release-current-20261205/verification.json`。

### 2026-12-05 Linux x86_64 Release v11 复验

同一个桌面程序用于下列六个安装器。每种格式的 33 个 Core 文件逐项核对 SHA-256，Video 和完整离线只增加各自的签名离线索引、选装归档及相应选择清单。两种格式继续使用 XZ 6。

| 组合（选装归档数） | `.deb`（MiB） | `.rpm`（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core、Novel（0） | 59.86 | 61.07 | 284,936,509 |
| Video（8） | 77.58 | 78.86 | 303,654,888 |
| 完整离线（22） | 123.10 | 124.44 | 351,520,516 |

六个安装器与 22 份能力归档通过临时签名校验。两种 Core 安装器各通过 3 项真实 WebKit 检查。两种 Video 各通过 14 项，覆盖自动显示签名提示词面板、实际视频推送、接受、剪辑和播放读取。两种完整离线安装器各通过 33 项，启动 16 个选装进程且每个只有一个实例，Native IPC 读取 7 个签名模块。完整 `.deb` 比前一份同格式快照增加 176,204 字节。这些体积与实装结果对应 v11，v12 的片段方案编辑当前只验证开发组合。见 `data/release-native-current-20261205/verification.json`。

### 2026-12-05 Linux x86_64 Release 复验 Worker RPC

同一批程序封装为 Core、Video 和完整离线三套组合。和 v11 使用相同的 XZ 6 压缩、33 个 Core 文件及 0、8、22 个离线能力归档。此批冻结源码包含 v13 的视频提示词材料迁移和 Worker RPC 收敛。模型输出纠正的收敛使用之后的开发版对照。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core、Novel | 59.15 | 60.33 | 281,203,381 |
| Video | 76.96 | 78.24 | 300,048,264 |
| 完整离线 | 122.48 | 123.84 | 347,913,910 |

相比 v11，桌面主程序减少 3,743,392 字节，Core `.deb` 减少 749,444 字节（1.19%），完整离线 `.deb` 减少 650,936 字节（0.50%）。22 个选装 ZIP 合计增加 126,522 字节，其中视频 Provider 归档增加 126,503 字节。本地 Qdrant 和本地 Embedding 归档合计 31,948,418 字节，占选装归档总量约 48%。按文件和安装器口径记录了两端变化，见 `data/release-rpc-envelope-20261205/comparison.json`。

六份安装器通过临时签名、解包清单及 100 项真实 WebKit 检查。完整离线组合各启动 16 个选装进程，每个一个实例，Native IPC 各读取 7 个签名前端模块。Video 组合验证了视频推送、剪辑和播放读取。见 `data/release-rpc-envelope-20261205/verification.json`。

### 2026-12-11 Linux x86_64 Release 复验漫画执行拆分

续跑已冻结的 v8 源码，包含通用模型纠正去重与漫画运行迁移。六份安装器均使用 XZ 6。每种格式的三组安装器使用同一份桌面程序及相同的 33 个 Core 文件。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core、Novel | 58.77 | 59.96 | 279,629,733 |
| Video | 76.57 | 77.86 | 298,468,202 |
| 完整离线 | 123.06 | 124.42 | 347,332,546 |

与上个同配置 Release 相比，Core `.deb` 减少 391,724 字节，完整离线 `.deb` 增加 608,208 字节（0.47%）。22 份选装归档合计增加 992,284 字节，其中漫画归档增加 988,931 字节。减少的 Core 字节未抵消漫画 Worker 增加的归档字节。这次变化的依据是整个冻结批次，单个改动的字节以同配置开发版对照为准。对照见 `data/release-manga-execution-20261205/comparison.json`。

六份安装器完成临时签名验证、解包清单核对和 100 项 WebKit 检查。两份完整离线包各启用 16 个选装进程，逐进程只启动一份，并通过 Native IPC 读取七份签名前端模块。首次测试误选了 HTTP 布局，并发重试又发生虚拟显示会话退出。使用正确布局串行补齐三组后，六份安装器均通过。见 `data/release-manga-execution-20261205/verification.json`。

### 2026-12-11 Linux x86_64 Release 复验视频归属和漫画 v9

使用同样的 XZ 6 参数。相对上一节的冻结版本，实测交付体积如下。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | `.deb` 变化（字节） |
| --- | ---: | ---: | ---: |
| Core、Novel | 58.64 | 59.82 | −141,096 |
| Video | 76.39 | 77.71 | −191,288 |
| 完整离线 | 122.91 | 124.30 | −156,544 |

按已签名归档的实际依赖计算，Canvas 组合少下载 2,016,626 字节，Galgame 少 5,761,385 字节，Manga 少 1,342,088 字节。完整离线仍包含 22 份归档，合计只减少 2,244 字节。迁移导演 Worker 主要缩小按需安装范围，完整包仍交付同一批进程。新版 Video Provider 只声明 Rust 标准库指纹，导演 Worker 所需的数据库共享库指纹归 Video 包。两类升级依赖来自各自的实际 ELF 链接结果。

六份安装器完成临时签名和解包校验。WebKit 验证了三种交付集合，并在隔离的 Core 解包目录分别选装 Canvas 和 Galgame，共 126 项检查。Canvas 组合没有导演 Worker，Galgame 组合只启动实际需要的媒体 Sidecar 等依赖。本次 Release 源码冻结早于 Canvas 和 Galgame 两处导入命令的准入修正，这两处修正用当前 CLI 和独立安装程序验证。证据见 `data/release-video-package-ownership-20261211/verification.json` 和 `data/release-video-package-ownership-20261211/comparison.json`。

当前 Linux 开发版 Control 中，Video、Canvas、Manga 和 Galgame 四个模块仍有约 3.95 MiB 的可归属函数体。单独选装已能移开进程和资源，这些 Host 内执行代码仍会进入默认构建。完整包的后续优化同时受本地 Qdrant、ONNX 等必交付组件和跨进程共享运行库的独立升级边界影响。函数符号统计见 `data/video-package-ownership-20261211/control-module-symbols.json`。

### 2026-12-11 Linux x86_64 Release 复验共享片段规划

包含 v15、v16 及前一批冻结后修正的导入准入。三种交付组合使用同批 Release 组件和 XZ 6，与上一节的对应组合比较。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | `.deb` 变化（字节） |
| --- | ---: | ---: | ---: |
| Core、Novel | 58.52 | 59.72 | −126,316 |
| Video | 76.33 | 77.65 | −58,676 |
| 完整离线 | 122.85 | 124.23 | −60,964 |

完整离线 `.deb` 仍交付 22 份选装归档，实测减少 0.047%。Release 桌面程序减少 288,800 字节，Video Worker 增加 265,024 字节，完整归档集合增加 70,189 字节。Qdrant 和本地 Embedding 的两份归档合计 31,948,860 字节，占完整安装器约 24.8%。六份安装器按最终字节通过临时签名和布局校验，同格式的三个组合共有 33 个逐文件哈希相同的 Core 文件。证据见 `data/release-video-segment-plan-owner-20261211/comparison.json` 和 `data/release-video-segment-plan-owner-20261211/installer-layouts.json`。

六份安装器解包后在真实 WebKit 中运行。另从 Core 分别选装 Canvas 和 Galgame，共通过 126 项检查。空装 Core 没有可选进程。独立 Canvas 启动共享 Video Service，导演 Worker 只出现在含 Video 的交付组合。临时签名私钥及隔离数据库已清理。验收见 `data/release-video-segment-plan-owner-20261211/verification.json`。

### 2026-12-11 Linux x86_64 Release 复验视频提示词

本批包含 Video Worker v17 和此前拆分的能力目录，仍使用 XZ 6。五种交付组合复用同一份已编译桌面程序，十份安装器按最终字节通过临时签名校验，所有组合使用同样的 33 个 Core 文件。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | 选装归档数 |
| --- | ---: | ---: | ---: |
| Core、Novel | 58.38 | 59.56 | 0 |
| AI Workflow | 65.01 | 66.25 | 2 |
| Manga | 71.72 | 72.98 | 6 |
| Video | 76.17 | 77.48 | 8 |
| 完整离线 | 122.72 | 124.06 | 22 |

完整离线 `.deb` 比上一批减少 136,032 字节（0.106%），22 份选装归档合计增加 10 字节。桌面程序减少 114,592 字节，数据库共享库减少 623,448 字节，Video Worker 增加 351,136 字节。本地 Qdrant 和本地 Embedding 的两份归档合计 30.47 MiB，占完整离线 `.deb` 的 24.8%。本批完整包的变化包含能力目录拆分和提示词迁移，v17 单项改动的开发构建对照见实施状态。逐文件证据见 `data/release-video-prompt-output-owner-20261211/installer-layouts.json` 和 `data/release-video-prompt-output-owner-20261211/comparison.json`。

十份安装器解包后在真实 WebKit 中运行。另从 Core 分别选装 Canvas 和 Galgame，共通过 170 项检查。空装 Core 启动的可选进程为零。独立 Manga 只启动漫画 Worker、来源快照 Worker、Prompt Service、LLM Gateway 和 Image Service。临时签名私钥及隔离数据库已清理。冻结源码之后只补充了测试和模型调用登记，生产源码与当前工作区的差异为两份临时信任根配置。验收见 `data/release-video-prompt-output-owner-20261211/verification.json`。

### 2026-12-12 Linux x86_64 Release 复验迁移器共享数据库库

`a4n-migration` 从 17,123,296 字节降到 8,555,440 字节，加载与 Worker 同批发布的 `liba4n_db.so` 和 Rust 标准库。基础工具单独构建阶段省掉一次，桌面程序仍使用全量 LTO。候选的五种组合复用同一个桌面程序和 33 个 Core 文件，沿用 XZ 6，完整离线交付 22 份签名选装归档。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | `.deb` 减少（字节） |
| --- | ---: | ---: | ---: |
| Core、Novel | 55.91 | 56.87 | 2,592,656 |
| AI Workflow | 62.56 | 63.55 | 2,570,756 |
| Manga | 69.29 | 70.28 | 2,542,036 |
| Video | 73.73 | 74.81 | 2,555,316 |
| 完整离线 | 120.25 | 121.41 | 2,592,520 |

完整离线 `.deb` 降幅为 2.01%，Core 为 4.24%。22 份选装归档合计仅少 2,357 字节，主要收益来自删除迁移器内的静态链接副本。解包后直接运行迁移器，隔离 PostgreSQL 的 178 项 schema 迁移、只读预检、重复运行和数据迁移均通过。发布检查可在启动前拒绝装入同名旧数据库库的安装器。证据见 `data/native-shared-db-20261211/comparison.json`、`data/native-shared-db-20261211/shared-library-compatibility.json` 和 `data/native-shared-db-20261211/migrator-installed-db/report.json`。

十份临时签名的安装器通过布局和实际共享库检查。真实 WebKit 在这十份安装器和两组独立选装上通过 170 项检查。七个前端模块与上一批逐字节相同。20 项打包测试和架构门禁通过，临时签名私钥与隔离数据库已清理。生产源码与构建快照的差异仅为两份临时信任根配置。回执见 `data/native-shared-db-20261211/verification.json`。

### 2026-12-12 项目归档重复编译与共享数据库边界

项目族导出使用连接池，派生项目复制使用当前事务。两条路径通过同一个 SeaORM 连接适配器执行查询，保留各自的事务可见性。项目族导入、统一项目包导入和派生复制在文件写入时选择对应实现，共用一份数据库 ID 重映射和写入流程。两个 Canvas 归档入口与旧画布迁移也复用同一入库事务。

Linux 同配置开发版 Control 中，项目族导出、项目族媒体入库和 Canvas 入库的异步实现份数分别从 2、3、2 降到 1、1、1，最终文件减少 595,280 字节。初次 Release 收敛使桌面程序减少 561,312 字节，共享数据库库增加 1,985,904 字节，完整离线 `.deb` 增加 127,560 字节。共享库构建也为 Host 独有的项目族归档生成了具体实现。

现在由 `a4n-orchestrator` 为 Host 启用 `project-family-transfer`。Worker、Service 和迁移器的发布编译组保留自身使用的数据库实现，包括旧画布迁移需要的 Canvas 入库。共享数据库库的项目族导出及导入命名符号从 53 项降到零，文件比重构前小 922,536 字节。架构检查读取与发布相同的组件清单，检查共享运行库的依赖闭包。安装器按发布流水线生成的预编译文件交付。

隔离 PostgreSQL 下 380 项 Rust 回归通过，包含未提交章节的读取范围和媒体写入失败时的数据库回滚。真实 CLI 通过 26 项检查，包括两个 Canvas 归档入口重导出后的媒体 SHA-256、项目族导入的快照映射，以及派生复制对原快照的复用。见 `data/project-family-db-reuse-20261212/development-comparison.json`、`data/project-family-db-reuse-20261212/rust-boundary-db/database.json` 和 `data/project-family-db-reuse-20261212/transfer-final-cli/report.json`。

旧迁移器回滚复制出的 Canvas 项目时直接删除项目主表，仍存在的视频行会触发外键错误。显式回滚和迁移失败补偿改用数据库的项目级联删除，数据库回滚失败时保留仍被引用的媒体文件。隔离测试覆盖第二个旧项目缺媒体时撤销已复制的项目、迁移映射和媒体，成功安装后重复执行迁移，以及账户停用时显式回滚并保留源项目和原媒体。新版迁移器通过 178 项 schema 迁移、只读更新预检和数据迁移。见 `data/project-transfer-boundary-release-20261212/legacy-before-db/command.log`、`data/project-transfer-boundary-release-20261212/legacy-confirmed/legacy-canvas.json` 和 `data/project-transfer-boundary-release-20261212/migrator-contract-final/report.json`。

同配置 Linux x86_64 Release 中，桌面程序减少 508,384 字节，共享数据库库减少 922,536 字节。迁移器链接级联删除后增加 1,149,448 字节。以下为 XZ 6 安装器的实际交付体积。

| 组合 | `.deb`（MiB） | `.deb` 减少（字节） | `.rpm`（MiB） | `.rpm` 减少（字节） |
| --- | ---: | ---: | ---: | ---: |
| Core、Novel | 55.77 | 146,124 | 56.82 | 44,912 |
| Video | 73.63 | 108,504 | 74.75 | 69,680 |
| 完整离线 | 120.14 | 113,468 | 121.34 | 71,212 |

完整离线 `.deb` 降幅为 0.09%，`.rpm` 为 0.056%。六份临时签名安装器和 22 份能力归档通过布局、签名和实际装载检查。真实 WebKit 通过 102 项检查，两份完整安装器均验证了单独 Canvas 归档和统一项目包导入的媒体哈希。Video `.rpm` 首轮登录时 WebDriver 连接中断，同一安装器在新的隔离环境通过复验。六份依赖 `liba4n_db.so` 的选装归档绑定本批 Core 库哈希。见 `data/project-transfer-boundary-release-20261212/verification.json`。

旧版复制派生画布时，项目和媒体先提交，成员另写。向成员写入注入故障后，补偿删除触发视频外键，数据库留下一个无迁移映射的画布项目，媒体文件已被清理。新版将每个画布项目的入库、成员、历史和迁移映射放在同一事务。成员使用一次批量写入。隔离 PostgreSQL 的成员或迁移映射写入失败时，保留源项目，同时回滚目标项目、成员、会话和复制媒体。解除故障后可以重试，成员角色、会话消息和源媒体哈希均通过核对。显式回滚、重复执行和后续项目失败的补偿也通过。26 项相关 Rust 回归通过。见 `data/canvas-migration-members-20261212/cli-comparison.json`、`data/canvas-migration-members-20261212/verified/legacy-canvas.json` 和 `data/canvas-migration-members-20261212/rust-db/database.json`。

已确认的数据库回滚会清理本次复制的媒体。如果在确认提交结果之前连接中断，迁移保留可能已被引用的文件。进程强制退出或断电后的遗留副本清理仍需实测。

### 2026-12-12 Linux x86_64 Release 复验视频提示词发布和 Debian 压缩

前三组安装器按 XZ 6 与上一批对照。同一批桌面程序减少 226,048 字节，Video Worker 增加 429,048 字节，数据库共享库增加 128,960 字节。22 份能力归档合计增加 143,617 字节，其中视频依赖闭包增加 142,963 字节。新版 Worker 使用上一批 Core 的同名共享库时缺少链接符号，需要配套库和 `video-record-v18` Host 合同。见 `data/release-video-prompt-publication-20261212/worker-loader-comparison.json`。

| 组合 | `.deb`（MiB） | `.deb` 变化（字节） | `.rpm`（MiB） | `.rpm` 变化（字节） |
| --- | ---: | ---: | ---: | ---: |
| Core、Novel | 55.77 | +3,276 | 56.79 | −33,776 |
| Video | 73.72 | +95,300 | 74.85 | +113,140 |
| 完整离线 | 120.25 | +113,656 | 121.44 | +99,880 |

Debian 发布脚本将 XZ 预设从 6 调到 9。同一批完整离线 `.deb` 从 126,087,556 降至 120,657,244 字节（115.07 MiB），减少 5,430,312 字节（4.31%）。控制和数据 tar 解压后 SHA-256 一致，包含相同的基础文件与 22 份选装归档。XZ 工具报告的解压内存需求从 9 MiB 增至 65 MiB。对照见 `data/release-video-prompt-publication-20261212/installer-layouts.json`。

22 份能力归档和七份安装器通过临时签名校验。Core、Video 和完整离线解包运行共通过 136 项真实 WebKit 检查，包含 XZ 9 完整离线包。Video `.rpm` 首轮 WebKit 远程检查端口冲突，同一安装器更换隔离会话后通过。临时签名私钥已清理。上述安装器使用先冻结的 v18 源码，当前工作区的画布迁移事务修复已用独立迁移器验收，随下一批 Release 重建。见 `data/release-video-prompt-publication-20261212/verification.json`。

### 2026-12-12 Linux x86_64 Release 复验视频素材归属

本批包含 Video Worker v19 及已通过独立验收的画布迁移事务修复。Core、Video 和完整离线的 Debian 安装器统一使用 XZ 9，RPM 使用 XZ 6。每种格式的三组安装器包含同一批 33 个基础文件。完整离线另外交付 22 份可选归档。

| 组合 | `.deb`（MiB） | `.rpm`（MiB） | `.rpm` 变化（字节） |
| --- | ---: | ---: | ---: |
| Core、Novel | 50.83 | 56.76 | −29,864 |
| Video | 68.88 | 74.92 | +64,660 |
| 完整离线 | 114.71 | 121.50 | +65,760 |

同为 XZ 9 的完整 `.deb` 从 120,657,244 降到 120,287,332 字节，减少 369,912 字节（0.31%）。本批桌面程序、迁移器和数据库共享库分别减少 47,936、111,944、8,536 字节。Video Worker 增加 238,248 字节，22 份归档的合计增加 60,266 字节。完整包的对照包含本批源码和压缩后的各组件。见 `data/release-video-prompt-materials-20261212/comparison.json`。

v19 Worker 与配套库的实际装载通过，使用 v18 同名库时缺少链接符号。六份依赖数据库共享库的可选包仍绑定本批库的 SHA-256。见 `data/release-video-prompt-materials-20261212/worker-loader-comparison.json`。

六份安装器和 22 份归档通过临时签名、文件布局与共享库检查，解包后的 Core、Video 和完整离线共通过 102 项真实 WebKit 检查。直接运行签名 Video 归档中的 Worker，读取了隔离库的章节素材及蓝图投影。从 Core `.deb` 取出的迁移器也通过了成员和映射写入故障、重试及显式回滚。构建快照与当前生产源码的差异为两份临时签名配置，测试私钥已清理。见 `data/release-video-prompt-materials-20261212/verification.json`。

同一方式统计开发版中直接归属于视频提示词模块的函数范围，Control 仍有 1,218,589 字节。其中帧生成链、最终视频提示词链和共享片段规划的函数体分别占 187,899、146,136 和 81,837 字节。下一批从阶段执行边界继续迁移，保留 Core 的通用任务和模型执行生命周期。测量见 `data/video-prompt-materials-20261212/remaining-control-prompt-symbols.json`。

### 2026-12-12 初始首帧执行 v20

Video Record Worker 使用已有素材读取和发布事务，负责初始首帧提示词的组装、生成时机和落库。每次运行校验项目、章节和当前工作流，再通过同一连接请求 Core 执行模型调用。Core 用返回的素材生成原模型请求，沿用提示词覆盖、输出纠正、事件、取消和检查点。首帧生成后只发布一次，删除了 Core 的草稿构建和收尾时再次发布的路径。边界帧、分镜帧、最终视频提示词及共享片段规划还有执行步骤在 Core。

同组导演场景的两次首帧生成，PostgreSQL 发布事务由 4 次降至 2 次。Control 中可归属旧首帧工作流及草稿实现的 13 个命名函数消失，模型调用适配仍在。完整导演场景的 51 条 Mock 请求逐项一致。隔离库的 v19 发布故障使旧记录回滚并留下完成的模型检查点，安装 v20 后复用同一工作流和检查点完成发布，模型未再次调用。模型进行中取消首帧再生成，原提示词保持一致。562 项定向 Rust、41 项导演、43 项同库升级与取消、30 项 Core 空装和 8 项旧 Worker 拒绝检查通过。见 `data/video-first-frame-owner-20261212/verification.json`。

首版把素材摘要放进 `a4n-video-contract`。该 crate 同时是共享数据库库的依赖，所以首版 Worker 会要求旧库没有导出的帧素材函数。最后把帧素材、资产指纹、参考槽位和可重生成记录的匹配规则放进 `a4n-video-host-contract`。Core 和 Worker 复用这些规则，各自通过已有数据库读写接口访问。数据库 crate 与其视频合同依赖的源码恢复到 v19，依赖门禁检查数据库闭包不引入视频工作流合同。

修正后的签名 Release Worker 用 v19 库通过重定位，并完成 41 项导演 CLI 检查。51 条 Mock 请求与 v19 基线逐项一致。两批数据库库均为 32,086,072 字节，文件差异为 GNU build ID 的 20 字节，以及已经剥离的 Rust 编译元数据所对应符号的大小字段 2 字节。现行签名清单仍核对库的完整 SHA-256，分别重建会产生不同的依赖指纹。Video Worker 自身也需要 v20 的 Host 握手。见 `data/release-video-first-frame-final-20261212/worker-loader-comparison.json` 和 `data/release-video-first-frame-final-20261212/older-runtime/director.json`。

Linux x86_64 的安装器按 v19 的相同配置对照，Debian 用 XZ 9，RPM 用 XZ 6。桌面程序增加 210,688 字节，Video Worker 增加 191,568 字节，数据库共享库大小相同。22 份选装归档一共增加 45,910 字节。

| 组合 | `.deb`（MiB） | `.deb` 变化（字节） | `.rpm`（MiB） | `.rpm` 变化（字节） |
| --- | ---: | ---: | ---: | ---: |
| Core、Novel | 50.87 | +44,632 | 56.79 | +24,776 |
| Video | 68.97 | +91,600 | 74.98 | +67,264 |
| 完整离线 | 115.18 | +487,212 | 121.56 | +67,020 |

完整离线 `.deb` 增幅为 0.405%，`.rpm` 增幅为 0.053%。首帧阶段省去一次数据库发布，Core 和 Worker 各自承担新的回调编解码。之后继续以同功能完整包的实测字节数衡量各阶段拆分。见 `data/release-video-first-frame-final-20261212/comparison.json`。

六份安装器和 22 份能力归档通过临时签名、布局和实际装载检查。解包后的 Core、Video 和完整离线通过 102 项真实 WebKit 检查。实际签名 Video Worker 通过大于 2 MiB 的首帧请求解码和项目范围拒绝检查，解包迁移器通过成员和映射写入故障、重试与回滚。生产源码与冻结构建仅有两份测试信任根配置的差异。测试私钥、进程和隔离库已清理。见 `data/release-video-first-frame-final-20261212/verification.json`。

### 2026-12-12 单片段分镜执行 v21

首帧和单片段分镜通过同一个 Video Record Worker 命令及模型回调执行。Worker 根据当前工作流和目标片段选取素材、判断复用、组装分镜上下文，并在一次事务发布提示词和生成记录。Core 执行模型调用、取消、输出纠正和检查点。旧实现保留了整章分镜复用与批处理分支，实际入口只提供一个目标片段，并在生成后和收尾各同步一次。该路径及其 34 个开发版命名函数已删除，同场景 PostgreSQL 发布事务由 2 次降到 1 次。

旧版本重复请求当前分镜时，复用产生了返回记录，任务终态却因缺少已保存事件报失败。新版核对章节、片段身份、输出语言、素材指纹和帧结构后，返回原记录并完成任务。CLI 对照确认同一结果版本且零新增模型请求。分镜板编号校验现在进入模型检查点前的校验，注入错误编号后只纠正一次并发布有效帧。

562 项定向 Rust、41 项完整导演场景、39 项含分镜复用和纠正的导演检查、41 项分镜同库升级、43 项首帧同库升级及取消、30 项 Core 空装和 8 项旧 Worker 拒绝通过。51 条完整场景的 Mock 请求逐项一致。首帧及分镜在模型完成后注入发布失败，v21 在原数据库上复用 v20 的工作流及检查点，续跑零新增模型调用。取消首帧再生成时原结果保持一致。见 `data/video-storyboard-owner-20261212/verification.json`。

同为 XZ 9 的完整离线 `.deb` 从 115.18 增至 115.24 MiB，增加 59,672 字节。Core 为 50.88 MiB，Video 为 69.01 MiB。完整离线 `.rpm` 为 121.60 MiB，增加 36,080 字节。桌面程序减少 69,376 字节，Video Worker 增加 191,960 字节，数据库共享库逐字节相同。见 `data/release-video-storyboard-20261212/comparison.json`。

22 份归档、6 份临时签名安装器和 102 项真实 WebKit 检查通过。完整 Debian 首轮 WebDriver 断连，同一安装器在新隔离环境复验通过。签名 Video Worker 通过大于 2 MiB 的请求及范围校验，使用 v20 共享库通过 41 项导演检查。解包迁移器通过故障回滚检查。见 `data/release-video-storyboard-20261212/verification.json`。

边界帧入口只处理一个目标片段的首尾两帧。续跑会根据已经生成并落库的上一帧图片选择尾帧参考图。当前程序的隔离复现中，两条记录都已保存时再次生成，查到的记录 ID、帧号及提示词一致，新增模型调用为零，任务却因没有提交事件报失败。迁入现有 Video Worker 时，按顺序验证逐帧保存、已有前缀复用和取消，完整复用直接返回存量记录并报告成功。见 `data/video-boundary-frame-20261213/reproduce-confirmed/director.json`。

对照还在保存首帧提示词后实际生成首帧图片，再续跑尾帧。尾帧的一次模型请求将该图片用作 `previous_boundary_frame` 的参考图 1，保存记录也以该图片 ID 开头。续跑保持首帧提示词内容。见 `data/video-boundary-frame-20261213/previous-image/director.json`。

空装 Core 的实际命令清单返回 488 个描述，185 个来自选装包。全部命令的入参与结果 Schema 紧凑 JSON 合计 1,166,226 字节，XZ 6 后为 49,084 字节。开发版 CLI 和 Control 分别链接了 1,989 个命令 Schema 命名函数，每份函数体共 1,788,912 字节。默认原生安装器只包含其中的 Host 侧。两处代码都由命令描述查询保留，CLI 的单次命令调用也会用完整描述读取认证要求。后续可用同一命令声明生成描述数据，先对照命令发现、准入和接口，再测发布体积。见 `data/video-storyboard-owner-20261212/command-schema/command-schema-delivery.json` 和 `data/video-storyboard-owner-20261212/command-schema-symbols.json`。

同配置发布构建的 45 个外部组件和运行库中，43 个文件字节一致。Agent Worker 的文件大小相同，哈希随视频握手从 v20 升到 v21 而变化。ELF 差异为 20 字节构建 ID 及只读数据段中两处视频版本字符。Agent 的健康接口从完整进程目录取自己的能力名单，链接时随它带入了其他 Worker 的版本。见 `data/release-video-storyboard-20261212/agent-worker-catalog-linkage.json`。

### Agent 能力声明和命令 Schema

Agent Worker 在构建时从同一目录提取自己的能力名单和版本，生产依赖图移除进程 catalog。两次完整发布组件构建单独切换视频握手 v21 与 v22，Agent 程序的 SHA-256 完全相同。相对原版少 129,128 字节。两版 Agent 分别在 v21 发布的数据库共享库上启动，`/healthz` 和 37 项 `/capabilities` 逐字节一致，缺少凭据和错误凭据均拒绝。共享目录的修改仍会触发 Cargo 执行 Agent 构建脚本。见 `data/agent-catalog-projection-20261212/verification.json`。

既有 Rust 命令表生成 488 个命令的 Schema 数据。`npm run generate:api-contract` 与现有 TypeScript 合同一同更新，逐项测试校验数据与 Rust 定义。发布程序按需解析单条命令，CLI 普通调用直接复用命令表的鉴权规则，页面会话准入只读取目标命令。CLI 的完整清单、视频筛选、单命令描述和兼容命令输出与 v21 逐字节一致。见 `data/command-schema-projection-20261212/cli-parity.json`。

同为关闭调试信息和增量编译的 Linux 开发版，CLI 从 39,057,720 降至 28,653,592 字节，Control 从 286,704,488 降至 269,218,552 字节。两端各有 1,989 个命令 Schema 生成函数归零。Core 仍提供完整命令发现，选装能力的执行准入继续按包安装和启用状态判断。

215 项定向 Rust 检查通过，另有一个既有手动用例未执行。空装 Core 的 30 项检查及 41 项导演 CLI 检查通过，51 条 Mock 请求逐条一致。调试夹具混用不同批次的动态 Worker 与数据库库时启动失败，换用同批组件后通过。前端命令合同、生成合同及运行时图检查通过。见 `data/command-schema-projection-20261212/verification.json`。

### Linux 完整离线安装器压缩方式

22 个选装 ZIP 先分别使用 Zstandard 压缩时，外层 XZ 难以压缩不同 Worker 之间的重复数据。相同 v21 安装器载荷保留每份 ZIP 的文件内容和权限，把 ZIP 条目改为存储模式后用相同 XZ 9 重压。压缩载荷从 120,812,588 降至 99,141,244 字节，减少 21,671,344 字节。内层归档合计从 68,044,639 增至 243,028,700 字节。该对照只测压缩，重新封装的归档需要按新字节重新签名。逐归档文件对照见 `data/offline-compression-20261212/unchanged-members.json`。

同一个发布脚本可以用 `seal --store-for-installer` 为外层压缩的离线安装器生成这一批归档及索引。能力归属、文件内容、签名验证和安装路径沿用既有流程。在线单独下载继续使用 Zstandard 归档。离线安装器的较小下载量以解包后的磁盘占用为代价。

同配置 Linux x86_64 Release 中，桌面程序从 121,825,192 降至 116,944,584 字节，Agent Worker 从 19,765,336 降至 16,859,120 字节。以下为实际安装器体积，Debian 外层均使用 XZ 9，RPM 使用 XZ 6。

| 安装器 | v21（MiB） | 新版默认（MiB） | 新版离线统一压缩（MiB） |
| --- | ---: | ---: | ---: |
| Core `.deb` | 50.88 | 50.17 | |
| Video `.deb` | 69.01 | 68.28 | |
| 完整 `.deb` | 115.24 | 113.96 | 93.73 |
| 完整 `.rpm` | 121.60 | 120.18 | 113.29 |

相同功能的完整离线 `.deb` 相对 v21 减少 22,552,340 字节（18.66%），`.rpm` 减少 8,706,780 字节（6.83%）。两种新版完整安装器的 22 个能力清单及业务文件哈希相同。统一压缩的安装器解包后额外保存约 164 MiB 的本地归档。

实装验收也复现了 `--bundle-only` 重用已经标记为 RPM 的桌面程序时，下一份 Debian 安装器继承错误的更新格式。Linux 重复封装现在恢复 Tauri 的初始标记，解包检查实际程序的格式。新版两种压缩方式的 `.deb` 主程序逐字节一致。验证和测量见 `data/release-command-schema-20261212/verification.json`。

两组各 22 份签名归档及 8 份临时签名安装器通过校验。Core、Video 和两种完整离线组合共通过 170 项真实 WebKit 检查，覆盖按需安装、启用、独立进程、签名前端模块和已有作品读写。修正格式后另用一把临时密钥给两份安装器签名，内部能力归档继续使用原测试信任根。正式签名、在线更新和 Windows、macOS 原生实装仍待验收。

### 2026-12-13 边界帧执行与 Linux Release 复验

`video-record-v22` 将首帧、分镜和边界帧收敛到同一 Worker 请求。Worker 负责选择已保存的帧和参考图，逐帧发布有效结果。Core 在同一连接上执行模型调用并保存检查点，项目素材仅随首次回调传输。尾帧可以引用上次调用已落库的首帧图片。重复请求已完整的边界帧时返回原记录及时间戳，新增模型请求为零。Host 原边界帧执行链的 52 个命名函数已移除。

同一双帧场景中的 PostgreSQL 发布事务从 4 次降到 2 次。在尾帧发布失败后，配套更新 Core 和 Video Worker 可以接续原工作流及两个检查点，只补写尾帧。取消正在生成的尾帧时，已保存的首帧提示词和图片仍可用。574 项定向 Rust 检查通过，1 项既有手动用例未执行。41 项完整导演回归与上一批逐项对照，51 条 Mock 模型请求一致。空装 Core 通过 30 项 CLI 检查，另通过 8 项旧 Worker 合同拒绝与 Core 可用性检查。见 `data/release-video-boundary-20261213/verification.json`。

Linux x86_64 安装器由这批冻结源码和同一个临时信任根生成，Debian 使用 XZ 9，RPM 使用 XZ 6。

| 交付组合 | Debian（MiB） | RPM（MiB） |
| --- | ---: | ---: |
| Core | 50.12 | 55.86 |
| Core + Video 及其依赖 | 68.24 | 74.08 |
| 完整离线 | 113.92 | 120.13 |
| 完整离线，归档由安装器统一压缩 | 93.37 | 113.27 |

统一压缩保留两种完整包相同的 22 份能力清单和业务文件。对比 v21 的标准完整安装器，Debian 体积减少 18.97%，RPM 减少 6.85%。同批统一压缩的归档在解包后多占用 163.66 MiB。8 份安装器通过签名和布局检查，解包启动后通过 170 项 WebKit 检查。实际执行导演场景的 Release Video Worker 与签名归档内的程序 SHA-256 一致。见 `data/release-video-boundary-20261213/verification.json`。

### 2026-12-13 Linux 共享运行库的构建路径

冻结的两批 Release 产物中，数据库共享库大小一致，但由源码目录引起的编译器元数据长度和 ELF Build ID 差异改变了发布哈希。安装时按文件哈希校验会因此拒绝配套的能力包。两次独立重建同一小型 Rust dylib 复现了这个差异。Linux 的桌面组件和便携组件现在在编译时用 `--remap-path-prefix` 将项目目录映射到 `/a4n`。

在两个路径不同的源码目录中重建完整外部组件，使用同一工具链、特性集合和目标架构。两批发布的数据库库和 Rust 标准库逐字节一致。使用前一批库运行后一批 Video Worker，通过包含首帧图片复用的 40 项导演 CLI 检查，同场景下的 50 条模型请求一致。安装器仍根据签名清单校验库的完整 SHA-256。实际运行库接口或 Worker RPC 合同变化时，仍需要对应的 Core。上表安装器是路径修复前冻结构建的体积对照。见 `data/release-video-boundary-20261213/path-repro/verified.json`。

### 2026-12-13 单片段最终视频提示词

`video-record-v23` 把首尾帧、首帧串联、分镜和 Chat 的最终提示词交给同一个 Video Worker。帧提示词及最终提示词共用 Worker 请求通道。Worker 读取当前规划，核对目标片段、运行和执行方案，选择帧及参考图并判断是否能复用已保存结果。需要新模型结果时，Core 通过流回调渲染项目模板、执行模型调用与输出纠正、保存检查点。Worker 使用已有事务保存最终提示词和生成记录，直接返回事务结果。Core 继续负责用户命令准入、任务绑定和取消。

旧执行入口要求指定一个片段，内部仍按整章可选目标构造视频单元、生成额度、结果图和待发布列表。新入口只计算选定片段的执行副本和帧集合。开发版 Control 中旧整章链的 113 个命名函数降至零。相同开发构建配置下，Control 文件减少 1,266,904 字节，Video Worker 增加 592,936 字节，两者合计减少 673,968 字节。见 `data/video-final-prompt-owner-20261213/component-comparison.json`。

四种最终提示词模式的隔离 CLI 比较中，v22 和 v23 各通过 43 项导演检查，53 条模型请求逐条一致。原有首帧图片与边界帧复用场景另通过 40 项，50 条请求与 v22 一致。空装 Core 与 v22 Worker 的合同拒绝通过。两个版本的进程合同不同，v23 的首次发布需要配套 Core。本批开发验证以独立 Worker 和 Mock provider 运行。

同库升级在 v22 保存分镜最终提示词的模型检查点后注入发布故障。提示词和生成记录在同一事务回滚。升级后 v23 沿用原工作流、检查点及请求指纹，补写段内最终提示词，新增模型请求为零。44 项导演与恢复检查通过。见 `data/video-final-prompt-owner-20261213/final-publication-v22-v23/director.json`。

修正测试夹具的持久正文和 Chat 执行方案后，554 项定向 Rust 检查通过，1 项既有手动用例未执行。空装 Core 通过 30 项 CLI 检查，v22 Worker 的合同拒绝和 Core 健康通过 8 项。开发验证回执见 `data/video-final-prompt-owner-20261213/verification.json`。

同一开发版 Control 仍链接视频提示词模块的 704,159 字节、Galgame 流水线的 448,593 字节及 Canvas 视频和文字生成合计 271,411 字节。统计范围为这些模块中可按符号归属的函数体。见 `data/video-final-prompt-owner-20261213/remaining-core-symbols.json`。

### 2026-12-13 Linux Release v23 与完整离线交付

本批 Linux x86_64 安装器使用同一套 Core 和独立进程。标准完整安装器内嵌 22 份 Zstandard ZIP。统一压缩的版本使用另行签名的存储模式 ZIP，交给外层 XZ 9 压缩。Core 和 Video 的 RPM 使用 XZ 6。

| 交付组合 | Debian（MiB） | RPM（MiB） |
| --- | ---: | ---: |
| Core | 49.96 | 55.65 |
| Core + Video 及其依赖 | 68.19 | 73.98 |
| 标准完整离线 | 113.53 | 120.01 |
| 统一压缩的完整离线 | 93.58 | 103.64 |

两种完整交付使用相同的 22 份能力清单及业务文件。统一压缩的 Debian 少 20,921,960 字节（17.57%），RPM 少 17,165,960 字节（13.64%）。将同一份统一压缩 RPM 从 XZ 6 切到 XZ 9 单独减少 9,970,952 字节，57 个解包文件逐项一致。统一压缩安装器解包后多占 163.83 MiB，用于保存仍待用户选择安装的能力归档。见 `data/release-video-final-20261213/installer-layouts.json` 和 `data/full-offline-release-20261213/rpm-xz9/same-files-compression.json`。

相同压缩参数的 v22 到 v23 标准完整 Debian 减少 406,640 字节。桌面 ELF 减少 696,736 字节，Video Worker 增加 251,616 字节，映射到同一路径的两份 Core 共享运行库 SHA-256 一致。Release Worker 与签名 Video 归档内程序的 SHA-256 一致，运行 43 项导演检查时的 53 条模型请求也与 v22 相同。见 `data/release-video-final-20261213/component-comparison.json` 和 `data/release-video-final-20261213/release-worker-director/director.json`。

9 份临时签名安装器的布局和签名均通过校验，解包装载后通过 204 项原生 WebKit 检查。发布清单验收覆盖 Core 自动更新地址、完整离线签名与实际体积回归，另通过 28 项打包测试和 actionlint。生产信任根及 Windows、macOS 的实际安装仍待验收。见 `data/release-video-final-20261213/verification.json`。

### 2026-12-13 Video Worker 统一发布逐镜头片段规划

`video-record-v24` 在 Video Worker 内读取逐镜头检查点、合并已发布片段和执行方案、核对来源并写入规划。Core 继续准备镜头上下文、调用模型和保存模型检查点。每次部分发布传送当前规划范围及需要更新的阶段信息，Worker 持久化后仅返回确认。发布正式规划时，Worker 在同一事务保存完整记录、最终检查点及本次生成记录。中途失败保留逐镜头结果及部分规划，完整标记在正式提交时更新。

Linux 同配置开发构建中，Control 有 40 个原规划发布函数范围移除，文件减少 270,208 字节。Video Worker 增加 651,368 字节，两程序合计增加 381,160 字节。完整 Release 安装器待单独复测。见 `data/video-segment-publication-20261213/component-comparison.json`。

导演 CLI 通过 43 项检查，53 条 Mock 请求与 v23 逐条一致。v23 的第三个镜头保存检查点后遇到发布故障，配套更新 Core 与 Worker 后在同一数据库复用原工作流、检查点、指纹及结果，新增模型请求为零。隔离 PostgreSQL 验证正式生成记录写入失败时，最终标记和正式发布一起回滚，已保存镜头检查点可继续使用。见 `data/video-segment-publication-20261213/verification.json`。

572 项定向 Rust、30 项 Core CLI 和 8 项旧 Worker 拒绝与 Core 健康检查通过，1 项既有 Rust 用例未执行。默认 Tauri、Server 和 Control 编译检查及 Core 依赖图检查通过。片段模型调用调度和复用检查仍在 Core，v24 的首次发布需与同版 Worker 配套。见 `data/video-segment-publication-20261213/verification.json`。

### 2026-12-13 Video Worker 执行逐镜头片段规划

`video-record-v25` 复用 `video.prompt.generate` 连接。Video Worker 按拍摄顺序处理镜头，判断哪些结果可以复用，安排剩余调用，继承执行方案并发布部分及最终规划。Core 解析跨业务的拍摄剧本来源，负责整份已完成规划的复用预检，以及模板、模型调用、输出纠正和断点保存。首次调用只发送镜头校验字段、场景上下文和前后镜头的衔接信息。已复用的发布结果保留来源记录，并跳过新增模型请求及逐镜头发布。

本批修正了进程目录的写入归属。Video Worker 写入已完成的片段规划标记和草稿执行方案，Workflow Lifecycle Worker 更新未终结检查点的取消状态。两条路径使用同一工作流行锁。隔离数据库验证注入正式发布失败后，正式规划、最终标记和生成记录一起回滚，逐镜头检查点仍可续跑。取消测试验证已完成的镜头断点和最终标记保持原值。

导演 CLI 43 项检查和 53 条模拟模型请求与 v24 一致。镜头上下文只包含当前场景及前后边界。第三个镜头保存断点后注入发布故障，配套升级 Core 和 Worker 后，在同一数据库使用原工作流、原检查点和原指纹完成规划，新增模型请求为零。另通过 30 项空装 Core、8 项旧 Worker 拒绝及健康检查、570 项定向 Rust 检查和默认 Control、Server、Tauri 编译，1 项既有 Rust 用例未执行。见 `data/video-segment-session-20261213/final/verification.json`。

同配置 Linux 开发构建移除了 Control 中原调度模块的 66 个函数范围。收窄输入后，Video Worker 中完整投影的 12 个反序列化函数范围归零，文件比传完整投影的 v25 构建减少 272,024 字节。相对 v24，Control 文件增加 29,224 字节，Video Worker 增加 619,728 字节，两者合计增加 648,952 字节。见 `data/video-segment-session-20261213/final/component-comparison.json`。

Linux Release 的实际装载显示，v25 Video Worker 配 v23 数据库库时缺少 `video_segment_plan_execution_identity`。规划身份构造只由 Core 和 Video Worker 调用。它进入 `a4n-video-contract` 后，因数据库依赖同一 crate 而由 `liba4n_db.so` 导出。进一步收紧独立更新边界时，应将只供编排调用的构造逻辑留在视频 Host 合同，数据库继续使用持久身份的校验规则。本批合同升级需要配套更新 Core 和 Video Worker。

Linux x86_64 Release 用同一份 Core 封装四种安装组合。Core、Video 和标准完整 RPM 使用 XZ 6，统一压缩的完整 RPM 使用 XZ 9。与 v23 的同配置实测对照如下。

| 交付组合 | Debian（MiB） | Debian 变化（字节） | RPM（MiB） | RPM 变化（字节） |
| --- | ---: | ---: | ---: | ---: |
| Core | 49.90 | −71,076 | 55.60 | −57,800 |
| Core + Video 及其依赖 | 68.27 | +88,584 | 74.04 | +59,212 |
| 标准完整离线 | 113.94 | +427,324 | 120.07 | +64,252 |
| 统一压缩的完整离线 | 93.67 | +94,780 | 103.69 | +52,144 |

桌面程序减少 135,648 字节，Video Worker 增加 464,152 字节，共享数据库库增加 6,088 字节。统一压缩版本解包后比标准完整版本多占 172,105,005 字节，两者均包含同一组 22 个能力归属。实际产物通过交付体积门禁，离线封装用 v23 数据库库时明确拒绝 v25 Video 归档。

八份临时签名安装器通过签名、布局和 170 项真实 WebKit 检查。签名 Video 归档中的 Release Worker 通过同一组 43 项导演检查，53 条模拟模型请求与开发构建逐条一致。另通过 23 项打包回归。此次 Linux 构建使用 Node 24.21.0，生产签名、Windows/macOS 原生验收和官方独立能力更新仍待完成。见 `data/release-video-segment-session-20261213/verification.json`。

### 2026-12-13 Linux Release 按职责缩小 ZIP 编解码依赖

旧全量组件构建中，Cargo 会合并同一依赖的特性。External Import 读取外部 ZIP 文档，启用了 XZ、Bzip2 等扩展读取特性。同批的 Export 和 Galgame 只写 Deflate 归档，仍被连带链接这些解码器。发布入口现在先单独构建 Import Service，再一起构建使用配套共享数据库库的组件。ZIP 写入明确声明 Deflate 和时间戳特性，扩展读取能力在 Import 和当前 Core 主题包读取入口显式保留。

| Linux x86_64 产物 | 拆分前（字节） | 拆分后（字节） | 减少（字节） |
| --- | ---: | ---: | ---: |
| Galgame Worker | 5,525,216 | 4,874,848 | 650,368 |
| Export Service | 5,709,176 | 5,015,392 | 693,784 |
| Import Service | 5,778,336 | 4,809,952 | 968,384 |
| 22 份 Zstandard 能力 ZIP | 69,619,696 | 69,127,967 | 491,729 |
| 完整离线 Debian，外层 XZ 9 | 98,841,288 | 98,681,584 | 159,704（0.16%） |
| 完整离线 RPM，外层 XZ 9 | 110,422,077 | 110,011,885 | 410,192（0.37%） |

每种安装器前后使用逐字节相同的桌面程序，保留同样 57 个文件路径和 22 份能力归属。离线 ZIP 使用存储模式，两个安装器解包后各减少 2,369,776 字节。四份安装器的最终字节通过临时签名及布局校验。新版 DEB、RPM 各通过 34 项真实 WebKit 检查。Zstandard 和存储模式的签名归档分别通过 65 项 Galgame CLI 检查，导出的 WebGAL 文件哈希一致。本节体积对应 v1 剧本 Worker 的冻结构建。见 `data/archive-codecs-20261213/verification.json`。

真实 Import Service 对照的 Stored、Deflate、Bzip2、Zstandard 结果一致，Python 生成的 LZMA 样本两版均返回相同读取错误。独立 Import 的 38 项 Rust 测试通过，覆盖当前库的 XZ 读写夹具。共享构建图中的 `getrandom/wasm_js` 随 ZIP 默认加密特性分离而消失，数据库库哈希随之改变。新版 Galgame Worker 以旧库加载时有 183 个未解析符号，发布暂存明确拒绝该组合。新版能力包继续绑定配套 Core 的实际库哈希。

### 2026-12-13 Core 主题包解码交给 External Import

旧 `import_theme_package` 由 External Import 准入，`a4n-runtime` 在 Core 解压主题包，因此空装 Control 仍链接 `liblzma` 和 `libbz2`。`import-transform-v4` 使用现有 Import Service 读取主题清单和所声明的资源。主题清单以原始 JSON 文本返回，Host 继续执行严格字段校验、权限、资源哈希和保存。24 MiB 总量和 20 MiB 单资源上限在解码时执行。Core 为签名能力安装保留 Stored、Deflate 和 Zstandard。开发内嵌转换入口调用同一解析实现。

同配置开发版 Control 从 266,717,496 降至 266,201,072 字节，已移除对 `liblzma` 和 `libbz2` 的直接链接。独立 Release Import Service 从 4,809,952 增至 4,864,560 字节，保留两项解码依赖。签名选装复用 v2 构建的数据库共享库，Import Service 与签名归档内及实际安装程序逐一核对 SHA-256。启用需要对应的 v4 Host 合同。

Linux 使用 v3 和 v4 开发组合各通过 48 项 CLI 检查，从空装 Core 安装两份临时签名的 External Import 归档后通过 49 项。验收包括导入前后的访问准入、Stored、Deflate、Bzip2 主题资源逐字节对照、错误摘要与重复字段拒绝及停用后保留主题。Rust 对照另覆盖 XZ、Zstandard 和单资源上限，合计 106 项测试。30 项打包检查、默认 Server/Tauri 与内嵌转换编译、Core 依赖图和前后端合同检查通过。结果见 `data/theme-archive-owner-20261213/verification.json`。

### 2026-12-13 Linux Release 复验 Galgame v2 和外部导入 v4

Linux x86_64 使用同一份 Core 和 XZ 9 封装三种交付组合。同格式的 33 个 Core 文件逐个核对 SHA-256，离线能力归档使用存储模式，由安装器外层统一压缩。

| 交付组合 | 能力归档 | Debian（MiB） | RPM（MiB） |
| --- | ---: | ---: | ---: |
| Core | 0 | 49.65 | 50.13 |
| Core + Galgame 及其依赖 | 7 | 55.48 | 60.66 |
| 完整离线 | 22 | 94.49 | 104.95 |

同为 XZ 9、57 个文件路径和 22 份能力归档，完整包相对 ZIP 编解码拆分批次分别增加 398,156 和 33,100 字节。桌面程序移除了对 `liblzma` 和 `libbz2` 的直接链接。六份安装器通过临时签名、布局及 100 项实际 WebKit 检查。空装 Core 没有可选进程。Galgame 组合只启用其依赖闭包中的六个进程，外部导入和视频生成均未启动。临时签名私钥和隔离数据库已清理。该表对应冻结的 Galgame v2 源码，Galgame v3 的测量覆盖开发版 Control、Release Worker 和签名能力归档。回执见 `data/release-galgame-import-20261213/verification.json`。

### 2026-12-14 Linux Release 复验 Galgame v9 与完整离线体积

三种交付使用同一份冻结源码和 Linux x86_64 Release 程序。Debian 与 RPM 均使用 XZ 9。每种格式的 33 个 Core 文件 SHA-256 逐项一致。离线归档使用存储模式，22 份归档的程序和资源与对应的在线 Zstandard ZIP 逐项一致。

| 交付组合 | 能力归档 | Debian（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: | ---: |
| Core | 0 | 49.56 | 50.08 | 256,764,877 |
| Core + Galgame 及其依赖 | 7 | 56.17 | 61.47 | 313,889,172 |
| 完整离线 | 22 | 94.90 | 105.74 | 505,938,552 |

相对同配置 Galgame v2，Core Debian 和 RPM 分别减少 85,540 和 53,668 字节。完整离线分别增加 431,972 和 833,420 字节。冻结批次中桌面程序减少 497,312 字节，Galgame Worker 增加 3,603,792 字节。这组变化覆盖 v3 至 v9。之后的 Schema 生成数据与批量准入修正已通过开发验收，尚未进入这批安装器。

完整 Debian 解包占 482.50 MiB，其中本地 Qdrant 归档为 74,066,124 字节，本地 Embedding 归档为 35,815,366 字节。启用全部能力后，22 个能力目录另占 237.63 MiB，安装器的原离线归档仍可供重装。桌面程序为 114,875,072 字节，仍静态链接数据库实现。另有 32 个程序共用一份 32,088,816 字节的 `liba4n_db.so`。这些数字按文件计量，用户项目、数据库内容与另行下载的模型权重另计。

六份安装器通过临时签名、布局和 100 项实际 WebKit 检查。空装 Core 启动的可选进程为零，Galgame 组合只启用六个依赖进程，完整组合启用含 Qdrant 的 17 个可选进程。用本批 Release Worker、配套共享运行库和开发 Host 完成 119 项 CLI，15 条模拟模型请求与冻结前的 v9 开发结果逐条一致。临时私钥和隔离数据库已清理。见 `data/release-galgame-source-sync-20261214/verification.json`。

### 2026-12-14 Linux Release 复验项目归档拆分

Galgame v10 与 Import Review v3 的冻结批次使用同一 Linux x86_64 Core、Release 组件和 XZ 9 参数。每种格式的 33 个 Core 文件逐项校验一致，完整离线的 22 份能力归档与对应在线归档的有效文件字节一致。

| 交付组合 | 能力归档 | Debian（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: | ---: |
| Core | 0 | 49.38 | 49.88 | 256,172,885 |
| Core + External Import | 2 | 51.01 | 53.06 | 267,698,152 |
| Core + Galgame 及其依赖 | 7 | 56.10 | 61.29 | 313,432,140 |
| 完整离线 | 22 | 95.28 | 106.25 | 508,839,296 |

相对同配置 v9，Core Debian 和 RPM 分别减少 189,376 和 210,488 字节。完整离线分别增加 397,620 和 535,856 字节。桌面程序减少 586,000 字节，Import Review Worker 增加 3,348,560 字节，共享数据库库增加 28,656 字节。拆分让用户只在安装 External Import 时拿到项目归档的严格校验，完整离线还需交付这份实现及其链接依赖。

八份安装器通过临时签名、布局和 114 项实际 WebKit 检查。空装 Core 的可选进程为零。External Import 组合启用两个进程，Galgame 组合启用六个，完整组合启用 17 个。另用同批签名归档对应的 Release Import 程序、配套运行库和开发 Host 完成 58 项隔离 CLI，包含无 Galgame Worker 的历史归档导入和重导出。此批冻结早于音频中断恢复与漫画任务指纹改动。见 `data/release-family-archive-owner-20261214/verification.json`。

### 2026-12-14 Linux Release 复验数据库构建分组

Linux x86_64 的三个组合使用同一套 Core 及 XZ 9 参数。每种格式的 33 个基础文件逐项核对一致。

| 交付组合 | 能力归档 | Debian（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: | ---: |
| Core | 0 | 47.58 | 47.88 | 236,481,701 |
| Core + Agent 及其依赖 | 3 | 53.23 | 54.85 | 277,221,855 |
| 完整离线 | 22 | 92.76 | 102.65 | 479,535,928 |

相对上一批同配置 Release，完整 Debian 少 2,640,692 字节（2.64%），RPM 少 3,780,456 字节（3.39%）。两份完整安装器均保留 22 个能力归属，解包后少 29,303,368 字节。两批 46 个同名组件文件合计从 389,707,016 降到 360,538,272 字节。HTTP/2 的受控对照及独立构建验证见阶段六。

六份安装器通过临时签名、布局和 96 项实际 WebKit 检查。空装 Core 的可选进程为零，Agent 组合启用三个依赖闭包内的进程，完整组合启用 17 个。签名归档、实际安装的 Agent 和独立编译程序的 SHA-256 一致。另通过 30 项 Core CLI、133 项 Galgame CLI、10 项 Agent Rust、26 项打包和 10 项云部署夹具检查。Release Galgame Worker 复现了音频提交窗口的进程中断，并成功回收未提交文件、保留已保存音频。Release Agent 业务场景的 37 条模型请求及在线取消均使用 Mock。Windows 和 macOS 本轮覆盖构建分组的 dry-run。见 `data/release-build-groups-20261214/verification.json`。

随后用更新后的发布检查复验这批 Core 与完整离线 DEB、RPM，核对 22 份归档及解包后共享库的哈希。Tauri CLI 2.12.0 对真实 Core DEB 生成了带版本的临时签名，Minisign 校验通过。另通过 26 项发布及打包回归，含缺失离线包、签名缺少版本、归档或运行库错配的拒绝检查。Windows 和 macOS 本轮使用模拟解包后的目录验证布局，实际 MSI、DMG 体积与运行结果待原生验证。见 `data/desktop-offline-cross-platform-20261214/verification.json`。

### 2026-12-14 Linux Release 隔离 Core Service 构建

使用同一份桌面程序、运行库、22 份能力归档和 XZ 9 参数重新封装。逐文件核对后，四份安装器只替换了 Export Service，解包文件合计各少 1,476,072 字节。

| 交付组合 | Debian（MiB） | Debian 变化（字节） | RPM（MiB） | RPM 变化（字节） |
| --- | ---: | ---: | ---: | ---: |
| Core | 47.35 | −245,512 | 47.69 | −202,216 |
| 完整离线 | 92.84 | +86,108 | 102.46 | −196,536 |

完整 Debian 的重封装改变了 72 个 tar 成员中 27 个的顺序，成员时间戳也发生变化。在原数据 tar 中只替换 Export，使用相同 XZ 参数重新压缩，数据成员减少 250,680 字节。表中记录实际生成的安装器体积，固定顺序的对照单独记录。

四份测试安装器通过实际解包、签名和共享库检查。隔离 Core CLI 通过 30 项检查，Core DEB 和完整离线 RPM 合计通过 37 项实装 WebKit 检查，覆盖空装启动、选装独立进程及 Canvas 归档往返。见 `data/worker-release-independence-20261214/verification.json`。

### 2026-12-14 Video Worker 接管帧提示词执行

`video-record-v26` 从活动工作流读取规划 ID、目标片段、时长和方案指纹，复核实际章节来源以及当前规划后构造执行单元与帧身份。Core 的执行阶段删除了整份片段规划读取和执行单元构造。Worker 回调只附带目标片段、时长、画幅和原文范围等模型调用所需字段。Core 继续负责模型调用、断点和返回帧序校验。排队后的方案变化在模型调用前明确拒绝。对外命令和数据库结构沿用原合同，首次启用 v26 需要使用配套的 Core 和 Worker。

v25、v26 开发组合和装载 Release Worker 的 v26 组合各通过 43 项导演 CLI 检查，三组的 53 条模拟模型请求逐条一致。空装 Core 通过 30 项 CLI 检查，旧 v25 Worker 在启用时被拒绝且 Core 健康检查通过。422 项 Rust 回归及默认 Control、Server、Tauri 编译检查通过。

同配置开发构建中，Control 和 Video Worker 分别少 45,096 和 83,048 字节。Control 的旧规划读取和执行单元构造函数范围合计从九个降为零。Linux 单独构建的 Release Worker 少 2,008 字节，使用现有 Core 安装器内的共享库完成符号解析和单包暂存。见 `data/video-frame-execution-owner-20261214/verification.json`。

### 2026-12-14 完整离线 Debian 压缩字典

对同一个 478,111,232 字节的数据 tar 只改 XZ 字典。64 MiB 和 128 MiB 的数据成员分别为 97,352,496 和 92,962,076 字节，减少 4,390,420 字节（4.51%），解压结果逐字节一致。增大字典后，XZ 可以复用相隔 64 MiB 以上的共同字节。全路径排序增加 144,000 字节，仅排序能力归档减少 3,608 字节，均未采用。见 `data/release-video-frame-v26-20261214/deb-xz-dictionary-experiment.json` 和 `data/release-video-frame-v26-20261214/deb-member-order-experiment.json`。

用 128 MiB 字典重新封装上一批完整 Debian，安装器由 97,354,748 降为 92,964,328 字节。`dpkg-deb` 解包后，57 个文件逐个通过 SHA-256 比较，安装器布局、共享库和 22 份签名能力归档检查通过。见 `data/release-video-frame-v26-20261214/deb-dictionary-fixture/files.json`。

发布流程只对完整离线 Debian 的数据成员使用 128 MiB 字典，解压所需内存约为 129 MiB。Core Debian 和控制成员沿用 64 MiB 字典。归档内容、权限、签名流程和运行时闭包沿用现有合同。

### 2026-12-14 Linux Release v26 与 Video 按需安装

同一套 v26 Release 组件和测试信任根生成五份原生安装器。每种格式的 Core 与完整离线包中，33 个基础文件逐项一致。

| 安装器 | 压缩后（MiB） | 解包文件字节 | 能力归档 |
| --- | ---: | ---: | ---: |
| Core Debian | 47.36 | 235,028,349 | 0 |
| Core RPM | 52.06 | 235,028,349 | 0 |
| 完整离线 Debian，64 MiB 字典 | 92.52 | 478,114,000 | 22 |
| 完整离线 Debian，128 MiB 字典 | 88.84 | 478,114,000 | 22 |
| 完整离线 RPM | 102.46 | 478,114,000 | 22 |

两份完整 Debian 来自同一个 Tauri 归档，解包后 57 个文件的 SHA-256 一致。128 MiB 字典减少 3,865,996 字节（3.98%）。Core RPM 采用 Tauri 默认配置，完整 RPM 指定 XZ 9。

真实桌面从空装 Core 连接隔离签名索引。管理员只点击 Video 的安装按钮，HTTP 只取得 Video 及其七个依赖的 ZIP，合计 18,544,462 字节。两种完整离线 Debian 中只选 Video 也得到同样八个落盘目录，每个文件都匹配签名清单。三个场景启用后均只新增七个进程，并通过视频推送、剪辑和播放。空装 Core 验证了零选装进程，完整组合验证了所有可选进程和 Canvas 媒体归档往返。

通过 121 项 WebKit 检查、26 项发布及打包测试、Core 编译图门禁、actionlint 和格式检查。所有原生检查使用隔离数据库和临时签名。正式签名及 Windows、macOS 实装仍待验收。见 `data/release-video-frame-v26-20261214/verification.json`。

### 2026-12-14 Linux Release 复验 Canvas v7

使用同一套 Release 组件和临时信任根生成四份安装器。完整离线 Debian 沿用 128 MiB XZ 字典。每种格式的 Core 与完整离线包中，33 个基础文件哈希一致。

| 安装器 | 压缩后（MiB） | 相对上一批的差额（字节） | 解包文件字节 | 能力归档 |
| --- | ---: | ---: | ---: | ---: |
| Core Debian | 47.25 | −119,120 | 234,492,981 | 0 |
| Core RPM | 51.91 | −150,528 | 234,492,981 | 0 |
| 完整离线 Debian | 88.69 | −158,860 | 478,396,688 | 22 |
| 完整离线 RPM | 102.52 | +60,804 | 478,396,688 | 22 |

此对照包含上一批之后 Canvas v5 至 v7 的改动。桌面主程序减少 539,872 字节，完整包内 Canvas Worker 增加 845,192 字节。完整离线的解包字节增加 282,688，压缩后两种格式小幅变化。独立构建的 Canvas v7 Worker 使用新 Core 安装器中的共享库完成符号解析和单包暂存，独立构建的数据库库只差 ELF Build ID。

真实 WebKit 中，空装 Core 的管理员只选择 Canvas。HTTP 下载了依赖闭包内七份签名 ZIP，共 16,849,463 字节。完整离线 Debian 只选择 Canvas 时落盘归属和签名文件载荷与在线场景一致。两组均新增六个进程，导入、裁剪和播放通过，Video Worker 未启动。Core、完整离线及单选 Canvas 的 118 项 WebKit 验收记录全部通过。正式签名、Windows 和 macOS 实装仍待验收。见 `data/release-canvas-registration-v7-20261214/verification.json`。

### 2026-12-15 Linux Release 复验 Canvas v9

四份 x86_64 安装器采用与 v7 相同的压缩参数。完整离线 Debian 使用 128 MiB XZ 字典。两种格式的 Core 与完整离线包各自共享同样的 33 个基础文件。

| 安装器 | 压缩后（MiB） | 相对 v7（字节） | 解包文件字节 | 能力归档 |
| --- | ---: | ---: | ---: | ---: |
| Core Debian | 47.26 | +14,564 | 234,223,829 | 0 |
| Core RPM | 51.85 | −70,448 | 234,223,829 | 0 |
| 完整离线 Debian | 88.81 | +128,544 | 478,441,072 | 22 |
| 完整离线 RPM | 102.59 | +81,728 | 478,441,072 | 22 |

这次对照覆盖 v8 和 v9 的 Canvas 改动。桌面程序减少 269,536 字节，批量发布的 Canvas Worker 增加 310,672 字节。完整离线包的压缩体积变化低于 0.14%。与 12 月 2 日的 190.59 MiB Linux 完整 Debian 归档相比，当前少 53.40%，跨批次差额包含压缩、运行库和业务拆分的变化。

在线或离线只选装 Canvas 时均新增六个进程，资产登记、音频导入、视频裁剪和播放通过。首次在线安装只下载闭包中的七份归档，共 16,953,178 字节。包括独立更新和回滚在内共通过 136 项 WebKit 验收记录。独立构建的数据库共享库与 Core 实际交付库只差 ELF Build ID，0.1.1 归档绑定交付库的原始哈希。

安装器冻结后更新了进程目录的写入归属声明。新目录通过了 51 项目录测试、Core 门禁和默认 Host 编译，七组发布组合的清单逐项一致。原生验收使用临时签名、隔离数据库和本地测试索引。生产签名、断电恢复和 Windows、macOS 实装仍待验收。见 `data/release-canvas-audio-v9-20261214/verification.json`。

### 2026-12-15 Video Worker 接管参考媒体片段解析

`video-record-v27` 由同一 Video Worker 为预览、生成和导入解析当前共享规划、章节来源、镜头内片段、执行指纹和媒体槽。Core 移除了生成与导入各自读取规划并拼装提示词的路径。预览和生成只传目标身份，导入另外传探测后的视频参数。Worker 在持有项目写锁的事务中校验权限和当前规划，保存导入记录并返回视频 ID。Core 继续负责用户文件、供应商调用和任务检查点，公开命令输入与数据库结构沿用原合同。

v26、v27 开发版和独立 Release Worker 各通过 44 项导演 CLI 检查，57 条 Mock 请求逐条一致。预览期间没有新增视频记录或供应商请求。同库切换 v27 后，已生成和手工导入的两条视频、文件哈希及预览请求保持一致，新增供应商请求为零。30 项空装 Core、8 项旧 Worker 拒绝及 Core 可用性检查、475 项 Rust、26 项发布及打包检查、前后端合同和默认 Host 编译通过。

同配置开发版 Control 中旧参考媒体导入及提示词拼装的 13 个命名符号已移除。Control 和 Video Worker 文件分别增加 43,072 和 393,960 字节。独立 Linux Release Worker 增加 427,568 字节，用已交付 Core 的共享库完成单包暂存及实际调用。Core、Video 和完整集合的发行清单逐项一致。v27 要求配套 Host 合同。单包回执见 `data/video-reference-media-owner-20261215/verification.json`，统一构建的完整安装器见后两节。

### 2026-12-15 章节、参考媒体与 Canvas 共用视频供应商执行

三条入口共用 Runtime 的提交、队列登记和用量记录。每次提交只解析一次归属项目、只渲染一次供应商提示词，请求快照和实际发送使用同一份结果。自动轮询共用 8 秒间隔、30 分钟期限、连续三次错误中断以及等待态写入。Canvas 通过窄接口访问轮询，继续按画布工作流的持久取消状态和原供应商任务恢复，章节及参考媒体沿用生成任务取消令牌。两侧按各自的产物归属发布。

仅安装 Canvas 的 105 项 CLI 检查覆盖停用排空、Control 退出后的恢复及请求快照和实际请求逐字段核对。视频与剪辑沿用原运行和供应商任务，恢复没有额外提交。44 项导演 CLI、30 项空装 Core CLI、356 项 Orchestrator Rust 测试和 26 项打包测试通过。Canvas 的 7 条和导演的 57 条 Mock 请求分别与各自基线一致。与 v27 同配置的开发版 Control 减少 48,616 字节，旧画布轮询转接和中断实现的四个命名符号已移除。Worker RPC 合同继续使用 `video-record-v27` 和 `canvas-record-v9`。见 `data/video-provider-poll-owner-20261215/verification.json`。

v9 的 Canvas Worker 在节点准备时取得工作流和检查点，随后 Core 直接查找续跑的视频记录。这一批开发版 Control 中按命名空间核算的 Canvas、Video 函数体分别为 379,068 和 1,372,295 字节，包含两条路径都需要的通用方法。见 `data/video-provider-poll-owner-20261215/linked-workflow-ranges.json`。

### 2026-12-15 Linux Release v27 与 x86 Debian 压缩复验

四份 Linux x86_64 安装器使用同一源码和测试信任根。两种格式的 Core 与完整离线包各自共享同样的 33 个基础文件。完整离线包含 22 份能力归档，其有效文件和在线归档的 SHA-256 逐项一致。

| 安装器 | 压缩后（MiB） | 相对 Canvas v9（字节） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core Debian | 45.55 | −1,796,152 | 234,145,821 |
| Core RPM | 51.82 | −32,060 | 234,145,821 |
| 完整离线 Debian | 85.94 | −3,008,452 | 478,782,800 |
| 完整离线 RPM | 102.70 | +114,284 | 478,782,800 |

Debian 的数据成员在 XZ 压缩前使用可逆的 x86 分支转换，使可执行文件中带不同相对跳转偏移的指令更容易匹配。安装器从 Debian 控制记录读取目标架构，Core 与完整离线继续用各自的 64 MiB 和 128 MiB 字典。同一批原始安装器仅启用该转换的对照中，Core 少 1,806,576 字节（3.64%），完整离线少 3,291,760 字节（3.52%）。控制与数据 tar 解包后逐字节一致。相对前一批，桌面程序少 78,008 字节，完整包的 Video ZIP 增加 419,688 字节。七种安装组合通过发布体积门禁。

从四份实际安装器解包后启动，完成 121 项原生 WebKit 检查。Core 从本地签名索引只选 Canvas 时下载七份 ZIP，共 16,953,172 字节。在线和完整包离线只选 Canvas 均新增六个进程，完整包只选 Video 新增七个进程，均验证媒体文件保存和播放。签名归档中相同的 Release Worker 与当前开发 Host 配套另通过 44 项导演及 106 项 Canvas CLI，57 条和 7 条 Mock 请求分别与开发组合一致。首轮完整 DEB 遇到 WebKit 调试端口占用，串行复验通过。验收使用隔离数据库及临时签名。正式签名和 Windows、macOS 原生安装待验收。见 `data/release-video-v27-shared-poll-20261215/verification.json`。

### 2026-12-15 Canvas Worker 接管视频续跑记录和文件发布

`canvas-records-v10` 在现有节点准备请求中返回续跑的视频记录。Worker 复用当前项目、图版本和工作流检查点，按同一范围读取原任务。两条历史记录同时匹配时终止恢复，并保留原任务。Core 继续处理供应商配置、任务调度和用量记录。

供应商返回的成片字节由 Core 暂存并交给 Media Service 探测。Canvas Worker 收到路径和探测结果后，先登记清理，再在同一事务内核对项目、运行节点、图版本及原视频，提升文件并提交完成状态。每次尝试使用独立路径。成片记录提交后，画布资产和节点引用继续走现有发布事务，图节点提交失败时可复用成片。

隔离库在成片文件可见而完成状态尚未提交时停止发布进程。v9 留下一个成片文件，记录保持 running 且没有对应清理项。v10 在停用 Canvas 后由 Artifact Media Worker 回收该文件，保留此前成功发布的文件哈希。恢复复用原视频 ID 和供应商任务，新增提交为零。v9 切换到 v10 的同库测试也保留既有成片和在途任务。Core 在 Worker 接收文件前退出时的暂存清理及断电恢复仍待验证。

原型直接序列化共享数据库的领域结构，导致单包暂存因缺少共享库符号失败。当前 Media Service、Core 和 Canvas Worker 复用同一份探测结构，Media Service 的 JSON 格式相同。独立 Release Canvas Worker 使用前一版 Core 安装器的真实共享库通过加载和单包暂存，重建数据库库除 Build ID 外按字节一致。文件发布 RPC 需要配套的 v10 Host。公开命令和数据库表结构沿用原合同。

开发和独立 Release Worker 组合分别通过 114 和 117 项仅装 Canvas 的 CLI 检查。原有七条 Mock 请求逐项一致，另外一条是故障夹具的首次提交。133 项 Galgame、44 项导演、30 项空装 Core、3 项 v9 合同拒绝及隔离检查、227 项 Rust 和 26 项打包回归通过。默认 Host 编译、旧 Media Service 运行、媒体探测合同和架构门禁也通过。

同配置开发版 Control 中旧续跑查询与直接成片写入的五个命名符号已移除，文件增加 47,504 字节。独立 Release Canvas Worker 比上一版安装器中的程序增加 127,200 字节。Core、Canvas 和完整离线的交付清单仍分别为零、七和 22 份能力归档。v10 整套安装器待重测。Core 仍负责画布初始视频记录和供应商工作流调度。见 `data/canvas-video-completion-owner-20261215/verification.json`。

### 2026-12-15 Canvas Worker 接管视频登记和暂存交接

`canvas-records-v11` 在锁定项目、当前工作流步骤和图版本后核对请求。Canvas Worker 从检查点读取素材来源，在同一事务创建视频记录和关联生成账本。章节视频、参考媒体和 Canvas 复用同一个账本输入构造。Host 保存供应商执行配置并占用并发槽后才提交请求。

Host 在创建暂存文件前将暂存路径和成片路径登记到同一条清理记录。写入时锁定该记录，释放数据库连接后调用 Media Service 探测。Canvas Worker 复核登记的路径和当前节点，再在发布事务中提升文件并保存完成状态。探测或交接失败保留原供应商任务供续跑，Artifact Media Worker 根据数据库引用清理文件。

隔离库中拒绝写入生成账本，视频记录同时回滚，Mock 供应商收到的新增提交为零。旧版在暂存文件写完后终止 Control，留下 1,820 字节文件且无清理记录。新版在同一窗口终止 Control，重启后停用 Canvas，清理进程回收文件并保留已发布成片的哈希。启用后续跑沿用原视频 ID 和供应商任务，新增提交为零。v10 升至 v11 的同库复验也保留已有成片及在途任务。

最初的独立 Release 构建引用了旧数据库共享库缺少的三个符号。内联清理查询构造并合并账本字段提取后，新 Worker 使用上一版安装器解包的共享库通过动态链接和单包暂存。暂存结果包含 Canvas Worker 和现有共享库的哈希。重新构建的数据库共享库大小相同，哈希有所变化。独立 Release Worker 从 5,463,520 增至 5,801,768 字节。v11 需要配套 Host。整套安装器的实际体积、正式签名和跨平台实装须按发布组合验收。证据见 `data/canvas-video-admission-owner-20261215/verification.json`。

仅装 Canvas 的开发组合和独立 Release Worker 组合分别通过 129、125 项 CLI 检查。空装 Core 通过 30 项，另有 171 项定向 Rust 和 23 项打包回归通过。Control、Server、Tauri 和 Canvas Worker 的默认编译及 Core 架构门禁通过。测试使用隔离 PostgreSQL 和本地 Mock 供应商。

### 2026-12-15 Linux Release 复验 Canvas v11

同一份冻结源码和临时信任根产出 Core 与完整离线的 Debian、RPM 安装器。Core 有 33 个基础文件。完整离线沿用相同基础文件，并携带 22 份能力归档。在线与离线归档的业务载荷逐项核对 SHA-256 一致。

| 安装器 | 压缩后（MiB） | 相对上一批（字节） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core Debian | 45.55 | +3,632 | 234,143,685 |
| Core RPM | 51.79 | −23,164 | 234,143,685 |
| 完整离线 Debian | 86.01 | +76,912 | 479,258,544 |
| 完整离线 RPM | 102.81 | +113,024 | 479,258,544 |

四份安装器解包后通过 121 项原生 WebKit 检查。空装 Core 的可选进程为零。用户只选 Canvas 时，在线下载七份归档，共 17,090,828 字节。在线与完整离线均只新增六个进程，并通过导入、裁剪和播放检查。完整离线只选 Video 时新增七个进程，成片推送和后处理通过。

从签名归档提取的同一 Canvas Worker 用发行版共享库通过 127 项 CLI 检查。隔离库验证登记失败回滚、暂存及成片发布中断、停用期间回收和原任务续跑。七种交付组合通过体积门禁。此次 Linux 成品对应 Canvas v11 和 Video v27。正式信任根、真实断电及 Windows、macOS 实装仍待验收。见 `data/release-canvas-v11-20261215/verification.json`。

### 2026-12-15 Video Worker 接管共享片段规划编辑

旧版通过 CLI 保存导演片段后，`metadata_json.segments` 已更新，`visual_prompt` 仍返回修改前的文本。同一条规划的两种表示随即分歧。生成发布和导入转写也各自构造这份展示文本。

`video-record-v28` 通过原有片段规划端口接管手工编辑。Worker 在项目和章节锁内核对编辑权限、当前规划、时间戳及拍摄剧本身份。编辑对齐受影响的镜头约束，保留无关片段的执行方案。数据库用一次条件更新保存元数据和展示文本。生成发布、手工编辑、读取及项目导入使用同一个展示文本构造。较早留下的旧文本在读取时由结构化片段重新生成。

开发版、独立 Release Worker 和 v27 升至 v28 的同库组合各通过 45 项导演 CLI。回归覆盖双字段持久化、无改动重复提交、版本冲突、来源字段的编辑限制，以及已有规划的续跑和归档导入。同库升级恢复旧记录的展示内容，保留元数据和原时间戳。三组 57 条 Mock 供应商请求与上一批逐项一致。另通过 221 项相关 Rust、30 项空装 Core 和 8 项旧 Worker 拒绝检查。

开发版 Control 的 17 个旧编辑命名代码区间全部移除，原区间合计 23,915 字节。独立 Release Worker 为 8,998,928 字节，比上一批安装器中的 Worker 增加 187,672 字节。改用结构化错误映射后，该 Worker 使用已交付 Canvas v11 Core 的共享库通过动态加载、单包暂存和实际导演流程。v28 的编辑 RPC 需要配套 Host，整套 v28 安装器仍待测量。见 `data/video-segment-plan-edit-owner-20261215/verification.json`。

### 2026-12-15 Video Worker 统一普通提示词写入

旧版先单独提交提示词编辑，再逐项删除下游产物。删除提示词时采用反向顺序。在隔离 PostgreSQL 拒绝删除视频时，CLI 返回失败，已保存的提示词时长由 6 秒变为 7 秒。拒绝删除提示词时，原提示词仍在，视频记录已删，文件清理意图已提交。

`video-record-v29` 把普通提示词编辑、删除和优化结果发布交给 Video Worker。Worker 锁定项目和章节后核对权限、版本和下游策略，在同一事务提交提示词、生成审计、素材及尾帧清理、关联工作流取消和文件清理意图。文件由现有 Artifact Media Worker 按队列回收。优化仍由 Host 渲染并调用模型，发布前复核用户原先确认删除的产物，发现变化时返回冲突。已取消工作流的进程队列在数据库提交后同步。

19 项开发版提示词 CLI 和 20 项同库升级检查通过，覆盖保留下游、拒绝覆盖、数据库故障回滚和重试。优化发布失败后重试沿用模型断点，总计发出一次 Mock 请求。v28 升至 v29 后，原提示词、视频记录及文件哈希保持一致。独立 Release Worker 另通过 45 项导演 CLI，57 条 Mock 请求与 v28 逐项一致。空装 Core 30 项、旧 Worker 拒绝 8 项、定向 Rust 236 项和打包 22 项通过。

开发版 Control 中的 36 个旧写入和清理函数区间归零，文件增加 1,172,456 字节。独立 Release Worker 为 9,930,384 字节，比 v28 增加 931,456 字节。该 Worker 使用已有 Linux Core 安装器解包出的共享库完成动态加载、单包暂存和实际执行。v29 RPC 需要配套 Host，原生安装器的实测见下节。提示词写入回执见 `data/video-prompt-mutation-owner-20261215/verification.json`。

### 2026-12-15 Linux RPM 单块压缩

Tauri 2.12.0 生成的上一版完整 RPM 将 CPIO 负载写成 17 个 XZ 块。各块重新建立字典，跨块的相似机器码和资源无法共用压缩匹配。对同一 CPIO 单独改为单块并保留 64 MiB 字典和 XZ 9，负载减少 9,973,268 字节。随后加入 x86 分支地址转换。128 MiB 字典原型通过摘要校验，但超过 RPM 默认的 100 MiB 解码上限，Fedora 实装无法读取负载。

发布脚本采用单块 XZ、x86 分支地址转换及 96 MiB 完整离线字典。Core 使用 64 MiB。脚本重算头部和负载摘要，发布阶段使用 `rpm --checksig` 和 `rpm2cpio` 复核后再签署最终文件。以 Canvas v11 和 Video v27 的实际安装器作同载荷对照，Core RPM 从 54,308,869 降至 48,051,733 字节，完整 RPM 从 107,805,481 降至 92,226,941 字节。Fedora 43 的 RPM 6 通过摘要校验和安装，解码后的 CPIO、文件权限、依赖及安装脚本逐项一致。见 `data/release-video-v29-20261215/rpm-compression-probe/`。

### 2026-12-15 Video v29 Linux 原生安装器

同一份冻结源码和临时签名根产出四份安装器。相对上一批 Canvas v11 与 Video v27 的安装器，实际文件为：

| 安装器 | 压缩后（MiB） | 相对上一批（字节） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core Debian | 45.52 | −28,076 | 233,837,741 |
| Core RPM | 45.80 | −6,280,148 | 233,837,741 |
| 完整离线 Debian | 86.23 | +226,960 | 480,085,664 |
| 完整离线 RPM | 88.21 | −15,308,376 | 480,085,664 |

对同批 v29 的同一 CPIO 负载，Core RPM 减少 6,237,928 字节，完整 RPM 减少 15,545,756 字节（14.39%）。Fedora 实际验证了摘要、依赖、脚本、文件权限、解包和安装。完整离线仍交付 22 份签名能力归档，Core 保留 33 个基础文件。

真实 WebKit 从空装 Core 在线选择 Video，首装读取 8 个归档共 18,972,054 字节，启动 7 个可选进程。切换为独立构建的 0.1.1 后只读取 1 个新归档，共 3,083,509 字节。回滚复用本地归档。更新前及更新后各保存的一个视频在回滚后仍可读取。Core 进程、33 个 Core 文件和其他已启用能力使用的三个共享进程同时通过核对。首次验收尝试向已推送序列的开头插入片段，Worker 按现有规则拒绝，改用最后一个已推送片段作插入锚点后复验通过。

四份安装器及选装组合通过 122 项原生 WebKit 检查。七个交付预设通过体积门禁，另有 23 项发布与打包回归通过。从签名归档提取的 v29 Worker 用安装器中的运行库通过 19 项提示词 CLI 检查。隔离测试复验编辑和优化发布回滚、文件清理和模型断点复用。正式发布签名、真实断电及 Windows、macOS 原生安装仍待验收。见 `data/release-video-v29-20261215/verification.json`。

### 2026-12-15 Video Worker 接管提示词优化

`video-record-v30` 将优化的素材上下文、业务校验、模型断点和结果发布集中到 Video Worker，删除旧预检 RPC 和 Host 中的业务实现。跨进程传递必要素材和审计字段。Core 统一负责提示词渲染、通用请求组装与序列化、模型执行及一次纠正。

隔离库在模型断点提交后暂停发布事务。初版 v30 在这个窗口终止 Worker 时，工作流保留为运行中，下一次执行会被并发检查拒绝。现由 Core 创建或恢复工作流后把 ID 发给 Worker，连接断开时也能写入失败状态。复验确认 Worker 重启后复用断点，完成结果和文件清理，新增模型请求为零。另用 v30 接续 v29 发布失败的工作流，原工作流 ID、断点 ID 和指纹均通过核对。

开发版 Control 移除旧优化模块的 66 个命名代码区间，原区间合计 119,313 字节，程序净减 1,546,968 字节。收窄协议及工作流交接后，开发版 Worker 比第一版 v30 少 1,996,368 字节。独立 Release Worker 为 11,015,536 字节，比 v29 增加 1,085,152 字节。

仅选 Worker 执行 Cargo 构建时，`sea-query` 缺少发布组中的派生特性，`sea-query-binder` 缺少对应运行时特性。安装器已交付的数据库库因此有 639 个符号无法匹配。将迁移器及其 `desktop-shared-runtime` 特性纳入同一构建后，Worker 使用原 Core 安装器的库通过符号检查和单包暂存。包只携带 Worker 自身及选装资源。v30 RPC 需要配套 Host，Host 在启动握手拒绝 v29 Worker。

210 项定向 Rust、169 项 CLI 和 27 项打包检查通过，1 项既有忽略测试本轮未执行。发布失败与 Worker 退出场景的 20 条 Mock 请求、完整导演流程的 57 条 Mock 请求分别与 v29 逐条一致。回执见 `data/video-prompt-optimization-owner-20261215/verification.json`。

### 2026-12-15 Video v30 Linux 原生安装器

四份 Linux x86_64 安装器使用同一冻结源码和临时签名根。Core 保留 33 个基础文件，完整离线添加签名索引及 22 个能力归档。每种格式的 33 个公共文件逐项核对哈希。

| 安装器 | 下载体积（MiB） | 较 v29 变化（字节） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core Debian | 45.49 | −38,988 | 233,943,237 |
| Core RPM | 45.76 | −41,172 | 233,943,237 |
| 完整离线 Debian | 86.24 | +10,900 | 481,255,816 |
| 完整离线 RPM | 88.31 | +107,068 | 481,255,816 |

桌面主程序比 v29 增加 81,664 字节，完整构建的 Video Worker 增加 1,075,520 字节。两批使用同一 SHA-256 的数据库共享库。相同 v30 CPIO 负载重压后，Core RPM 减少 6,292,316 字节，完整 RPM 减少 15,614,420 字节。Fedora 核对包摘要、安装脚本内容、文件权限及 CPIO 字节，并在隔离根目录完成安装。

四份安装器及选装组合通过 122 项原生 WebKit 检查。空装 Core 在线选择 Video 时下载 8 份归档，共 19,225,552 字节。独立更新下载 1 份，共 3,351,957 字节。回滚复用本地归档，更新前后保存的两个视频均可读取。签名归档中的 Worker 通过 20 项提示词 CLI 检查。七个交付预设通过体积门禁。正式签名、真实断电及 Windows、macOS 原生实装仍待验收。见 `data/release-video-v30-20261215/verification.json`。

2026-12-16 的浏览器验收发现 Galgame 和 Canvas 独立前端模块残留 Node 运行变量，浏览器导入时会失败。独立前端构建现在把该变量在编译时替换为生产模式。漫画 Worker 在返回结果前发送同轮排队的进度事件，保留最后一个步骤的失败信息。上面的 Video v30 安装器体积来自这两处修复前的样包。

### 2026-12-16 Manga Worker 接管整页提示词优化

旧版 Core 先完成优化工作流，再通过另一次 Worker 请求写绘图产物。隔离 PostgreSQL 拒绝更新提示词时，原提示词、产物及文件都保留，工作流却已经完成。相同输入重试时又发出一次相同的模型请求。

`manga-record-v10` 在漫画现有跨进程模型会话内完成优化。Manga Worker 校验权限、版本和来源，准备素材输入，验证模型输出、读取断点，并在一个事务内写入绘图产物和提示词投影。手工编辑和优化共用版本保护及绘图产物写入。Core 继续提供通用模型调度、一次纠正和断点保存，在结果发布成功后才结束工作流。同时移除了优化完成后 Core 的提示词重读及章节全部产物查询。

故障注入确认，数据库拒绝提交或 Worker 在事务中被终止后，Core 将工作流置为可重试的失败。重试复用原工作流及断点，模型新增请求为零，已生成图片的 ID 与文件哈希一致。v9 和 v10 的优化请求体及模型断点指纹一致。同库替换 v9 Host 和 Worker 后，v10 能直接读取此前保存的提示词、产物版本及图片文件。空输出通过 JSON 字段类型检查后由 Worker 拒绝，Core 只发起一次纠正，两次无效输出均未形成完成断点。

同配置的开发版 Control 移除了旧优化和重读路径的 33 个命名代码区间，合计 30,355 字节。程序文件净增 583,464 字节。独立 Release Worker 为 8,391,472 字节。上一批完整构建的 v9 Worker 为 8,166,568 字节。独立 Worker 使用 Video v30 Core 安装器中的共享库通过动态加载、单包暂存和 CLI 故障验收。v10 需要配套 Host，旧 v9 Worker 在启动握手被拒绝。

224 项 CLI、114 项定向 Rust 和 27 项打包检查通过，1 项既有忽略测试本轮未执行。CLI 同时覆盖空装 Core 和已有签名 Video v30 Worker。默认 Tauri 编译检查、模型合同导出和架构门禁通过。v10 完整安装器体积待同配置实测。见 `data/manga-prompt-optimization-owner-20261215/verification.json`。

### 2026-12-16 Manga Worker 接管生成准入

`manga-record-v11` 在任务登记前读取漫画来源和可用素材，返回章节 ID 与原格式输入指纹。Core 用它登记任务并维持幂等。显式阶段的产物冲突也由漫画 Worker 检查，已有成图时在新工作流开始前拒绝。任务登记后若来源变化，执行时复核并要求从更新后的来源发起请求。

最小 Manga 闭包通过 28 项 CLI 检查。从 `master` 验收版的 v9 在同一 PostgreSQL 库接续，32 项检查确认原工作流、任务指纹和页面记录均可直接读取。重复成图与登记后素材变化两种场景的新增 Mock 请求均为零。v11 Host 又通过 6 项旧 v10 Worker 拒绝和 Core 健康检查。见 `data/manga-v11-validation-20261216/`。

### 2026-12-16 Manga Worker 接管生成参考图的准备与绑定

`manga-record-v12` 在 Worker 中复核漫画页版本、正文指纹、上游产物和绑定容量，再向 Core 返回图片提示词、元数据与参考素材。Core 复用通用图片配置、供应商执行和素材保存。图片保存后，Worker 在现有页面写入事务中复核版本，并复用手工阶段产物的保存入口绑定新图片。生成期间若发生页面编辑，任务返回绑定失败，已经生成的图片仍保存在素材库。

v11 和 v12 的最小 Manga 闭包各通过 39 项 Mock CLI 检查。未知需求、跨项目页面、旧版本和第三张参考图均在派发前被拒绝。图片供应商失败时保留原资料，生成期间编辑页面时保留新的页面版本和已生成素材。两版的 4 条实际图片请求体逐项一致。空装 Core 通过 30 项 CLI 检查，v12 Host 通过 6 项旧 v11 Worker 拒绝和 Core 健康检查。

同配置 Linux 开发版中，可归属参考图素材读取和校验的 18 个 Core 符号区间归零。Control 减少 70,336 字节，Manga Worker 增加 397,664 字节。当前数据按开发二进制计量。见 `data/manga-v12-reference-owner-20261216/`。

### 2026-12-16 Manga Worker 接管整页成图准备

`manga-record-v13` 统一成图预览、独立生成及自动成图使用的版面解析、正文指纹校验和参考素材。自动成图沿用 Worker 已保存的页面版本，通过原生成回调传送计划，省去 Core 再查询漫画页。手动成图在登记任务前检查页面状态，实际派发前复核。已有成图仍可预览。缺少提示词、来源过期和重复成图在任务登记前返回错误。

供应商执行和文件保存沿用通用图片入口。结果绑定按项目、章节、页码、提示词和版本作条件更新。预览命令及独立成图任务由 Manga 管理准入和排空，使停用时能等待已接收的成图任务。

v12 和 v13 的最小 Manga 组合各通过 24 项 CLI 检查，三条实际图片请求逐项相同。另通过 65 项媒体 CLI 检查、6 项旧 Worker 拒绝和 Core 健康检查，以及 175 项定向 Rust 检查。Rust 用例覆盖跨页绑定和并发成图冲突，一项既有性能用例未运行。同配置 Linux 开发版的 Control 移除了漫画成图布局解析函数，程序文件增加 1,450,536 字节，Manga Worker 增加 173,504 字节。Release 安装器仍需同配置测量。见 `data/manga-v13-page-image-owner-20261216/verification.json`。

### 2026-12-16 Core 解除 Manga 实现依赖

默认 Core 的 Host 装配和 Orchestrator 曾通过 `a4n-manga-core` 引用模型请求封装、参考发现 Schema 和历史分页校验。模型请求封装现在归 Host 的漫画 RPC 回调。参考发现的原始模型输出类型、各阶段输出 Schema 和历史分页合同归领域层，漫画 Worker 保留布局处理、候选素材解析和工作流执行。Core 生产依赖检查显式禁止引入 `a4n-manga-core`。Manga 与 External Import 仍能通过各自的 Worker 读取和校验既有记录。

同配置 Linux 开发版中，Control 文件减少 1,807,600 字节，原 `a4n_manga_core` 的 29 个可归属函数区间全部移除。Manga Worker 减少 15,864 字节。十份漫画模型输出 Schema 逐字节一致，最小 Manga 闭包的 19 条 Mock 请求按内容及次数一致。空装 Core 30 项、Manga 24 项、媒体 65 项、同库替换程序 22 项 CLI 检查通过。同库续跑复用事实和视觉两个已完成断点，只请求语音和综合阶段。见 `data/manga-core-graph-20261216/`。

### 2026-12-16 漫画成图发布与清理登记共用事务

图片生成的正式结果先由通用图片工作流保存。随后发布漫画页绑定时，同一数据库事务按页面版本更新绑定、删除旧图片记录并登记文件清理。清理登记失败时，页面绑定和旧记录一起回滚，已保存的新图片和生成断点保留。重试从同一断点取得图片，提交成功后由现有 Artifact Media Worker 回收旧文件。

隔离 PostgreSQL 注入原故障后，23 项漫画 CLI 检查确认回滚、同一图片 ID 续跑和旧文件回收，Mock 图片供应商共收到一次请求。另有 65 项媒体 CLI、6 项定向 Rust 和默认 Host 编译检查通过。见 `data/manga-core-graph-20261216/atomic-cli/report.json` 和 `data/manga-core-graph-20261216/atomic-rust-db/`。

### 2026-12-16 Manga v13 Linux 原生安装器

四份 Linux x86_64 样包由同一源码快照生成。快照包含漫画实现拆出 Core 的改动，冻结时间早于成图发布事务修复。每种格式的 Core 和完整离线包均共享同一组 33 个基础文件，完整离线包另外携带签名索引和 22 个能力归档。对应在线与离线归档的业务文件哈希逐项一致。

| 交付组合 | Debian（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core | 45.57 | 45.84 | 234,316,277 |
| 完整离线 | 86.50 | 88.47 | 482,200,003 |

同批 Tauri 初始安装器重压后，完整离线 Debian 从 182.27 MiB 降到 86.50 MiB，减少 52.54%。前后的控制和数据 tar 解压哈希一致。RPM 从 103.46 MiB 降到 88.47 MiB，减少 14.49%，CPIO、依赖及安装脚本一致。

同配置下，完整离线 Debian 和 RPM 分别比 Video v30 样包增加 276,980 和 164,112 字节。四个安装器及单选漫画的组合通过 90 项原生 WebKit 检查。单选漫画只安装漫画及其五个依赖，并读取 `manga` 和 `prompt-settings` 两个签名前端模块。七组交付预设通过体积检查，Fedora 验证了 RPM 摘要、解包内容及隔离安装。见 `data/release-manga-core-graph-20261216/verification.json`。

桌面主程序继续静态链接数据库实现，基础和可选组件中另有 32 个程序共用一份 `liba4n_db.so`。新漫画 Worker 用 Video v30 Core 的共享库加载时缺少三个 Rust 符号，换成配套库后通过重定位。Core 编译图隔离已经生效，独立更新还要满足共享库的 ABI 约束。见 `data/release-manga-core-graph-20261216/manga-worker-v30-loader.log` 与同目录的配套库对照。

### 2026-12-16 可选程序解除 Core 共享 Rust 库依赖

桌面和便携发行按能力清单划分 Core 与可选构建。基础 Worker、Core Service 和 Linux 桌面迁移器仍由同批 Core 提供共享 Rust 库。可选 Worker 和 Service 静态链接 Rust 依赖，各进程继续通过原协议通信。可选 Worker 使用 `opt-level="z"`，Service 沿用默认 Release 优化级别。External Import 的构建独立于其余 Service。云端增量部署使用部署版本配套的共享运行库。

云端增量归档现在直接读取 `deploy-plan.rb delta` 生成的 `delta-manifest.json` 复制文件。计划补入共享 `liba4n_db.so` 或静态资源时，封包、远端校验和回滚使用同一份文件选择，避免部署计划声明了运行库而归档遗漏。

能力归档生成器还会拒绝把 Core 的进程或共享 Rust 运行库写入可选能力 ZIP。Core 二进制和 `liba4n_db`、`libstd` 只能由 Core 清单交付，能力包只能声明并携带自己的 Worker、Service、外部运行库和前端模块。这样完整离线包的增量来自用户选择的能力归档，不会因封装错误重复携带 Core。

七个 Worker 和九个 Service 的 Linux Release 探针均已移除对 Core 数据库库与共享 Rust 标准库的动态导入。独立构建的 Manga v13 用 Video v30 的库目录通过重定位，单包暂存无需复制任何 Core 库。原 v13 Host 运行新 Worker 通过 23 项隔离 CLI 检查，覆盖成图故障回滚、同图续跑及旧文件回收。旧 v30 Host 的漫画 RPC 合同仍是 v9，跨版本加载探针只用于验证共享库边界。

七个 Worker 的 Zstandard 19 可执行文件载荷由共享库版的 14.91 MiB 增至常规静态链接的 27.36 MiB，启用体积优化后为 19.73 MiB。带清单、签名和前端资源的 22 份在线归档合计 70.37 MiB，比上一批增加 3.70 MiB。独立编译的体积优化版通过 23 项漫画 CLI 和 65 项媒体 CLI 检查。逐程序大小和试编译结果见 `data/release-optional-optimized-20261216/worker-sizes.json`。

原生 Linux Core 从隔离签名索引首次安装漫画及五个依赖，共下载 15,852,358 字节。随后从常规静态构建的 0.1.0 更新到独立构建的 0.1.1，只下载一份 4,358,230 字节的归档。回滚复用本地文件。更新前后保存的漫画来源、Core 进程、33 个 Core 文件和供其他已启用能力使用的进程保持一致。见 `data/release-optional-independent-20261216/native-core-deb-online-manga/`。

同一份 Core、九个 Service、前端模块及签名根用于比较常规静态链接和体积优化。两版完整离线都交付 22 份能力归档。

| Linux x86_64 交付 | Core DEB（MiB） | Core RPM（MiB） | 完整离线 DEB（MiB） | 完整离线 RPM（MiB） |
| --- | ---: | ---: | ---: | ---: |
| 上一批共享库版 | 45.57 | 45.84 | 86.50 | 88.47 |
| 常规静态链接 | 45.53 | 45.82 | 91.73 | 92.48 |
| 体积优化 | 45.53 | 45.82 | 88.25 | 89.48 |

体积优化版的四份安装器及单选漫画通过 90 项原生 WebKit 检查，Fedora 验证两份 RPM 的摘要、CPIO 和隔离安装。22 份签名归档的 Core Rust 库依赖均为空。相对共享库版的体积门禁，Media 和全量在线的两种格式以及完整离线 DEB 仍超过各自允许的增量。完整离线 DEB 增加 1,833,580 字节，比允许值多 19,475 字节。该批使用临时签名，正式签名及跨平台实装待验收。见 `data/release-optional-optimized-20261216/verification.json` 和 `data/release-optional-optimized-20261216/baseline-growth.json`。

### 2026-12-16 master 验收安装器

首个推送到远端 `master` 的验收提交为 `e1d4375f290046a9f5f351a16be26a441b6470cf`。同一 GitHub CI Core DEB 经发布脚本重压，由 95,026,278 字节降到 48,041,260 字节。控制档案及解包数据档案的 SHA-256 逐项相同，保留 33 个 Core 文件。重压后的 DEB 通过布局检查和隔离 WebKit 登录、功能包列表验收。该 CI 验收安装器未签名，回执位于 `data/master-acceptance-video-v30-20261216/installer/`。

该提交的本机模型全量验收已通过。远端模型任务的六组浏览器在会话创建阶段遇到不可用的 `/usr/bin/chromium`。Windows MSI 阶段的 Ruby 清单文本保留了回车字符，macOS 构建遇到 Bash 3.2 的空数组展开错误。`debug` 已改用 runner 自带的 Chrome 与 ChromeDriver，统一清单行结束符并兼容旧 Bash，Bash 3.2 的 macOS 和 Windows 打包命令预演及 27 项打包检查通过。跨平台实装和远端 CI 仍待复跑，远端正式能力仓库尚未发布。

第二个验收提交 `71e7c7c1801cf15a0d689804d17c5273b1ff12c7` 已推送到远端 `master`。它包含漫画 v13、成图发布事务和上述 CI 修复。推送前同一提交通过 29,146 条校验、72 组 843 项 Rust、21 组 CLI 和 6 组真实 Chromium 场景，供应商使用 Mock。回执见 `data/m13/data/r2/model-full/report.json`。

该提交的远端也完成了 29,146 条模型校验及 6 组浏览器场景，最后的发布门禁报告工作区有未跟踪文件。干净检出复现表明 CI 的本地构建锁位于仓库根目录，现已纳入忽略规则。Linux CI 已编译出 DEB，重压缩调用没有执行权限。工作区修复沿用正式发布的 Bash 调用，并在原路径原子替换安装包，实物复验确认解包哈希一致。macOS 任务未获得托管 runner，以上 CI 修复待重新推送后复跑。

同一 `master` 提交的 Windows x64 MSI 通过 GitHub 布局检查，成品为 123,346,944 字节。CI 成品和 SHA-256 位于 `data/optional-worker-linkage-20261216/master-windows-msi/`。macOS 已重新调度，应用实装仍待验收。

### 2026-12-16 Agent 仓储拆分的 Linux Release

| x86_64 安装器 | DEB（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core | 45.45 | 45.74 | 233,843,413 |
| 完整离线 | 88.21 | 89.43 | 473,513,415 |

相对上一批同配置的可选 Worker 体积优化版，Core DEB、RPM 分别少 79,944、80,580 字节，完整离线 DEB、RPM 分别少 45,172、56,680 字节。每种格式的 33 个 Core 文件在两种安装组合中逐项一致。完整离线包仍带 22 份签名归档。

安装器的 `liba4n_db.so` 少 22,432 字节，Agent 命名空间的导出代码符号由 32 个降到 9 个。26 个 Core 组件通过重定位检查，Agent Worker 可使用独立 Rust 链接。相对早期共享库版，完整离线 DEB 达到既有体积门禁，Media 与全量在线交付的四项比较仍超限。

Core DEB 和完整 DEB 中只选装 Agent 的组合通过 16 项实际 WebKit 检查。随后补齐纯数据库测试构建所需的 dev 依赖和测试条件，默认数据库测试编译及隔离连接池回归通过。安装器使用临时签名，正式签名和 Windows、macOS 原生实装待验。见 `data/agent-storage-boundary-20261216/verification.json`。

### 2026-12-16 可选 Service 分组与跨平台构建

桌面和便携发布对可选 Worker 及 Service 使用同一体积配置。Import Service 保持单独构建，因为它的 ZIP 解码特性只服务外部导入。Core 使用现有编译配置。九个 Linux Release Service 的独立对照中，可执行文件合计少 21,633,816 字节，按 Zstandard 19 计算的文件载荷少约 5.65 MiB。九个程序通过重定位检查。API Embedding 未引入 ONNX，只有本地 Embedding 使用该动态库。

隔离夹具通过 277 项 Prompt、Import、Canvas 和向量 CLI 检查，另通过 15 项提示词定义检查。两个独立本地 Embedding 进程用同一份 BGE 权重处理 16 段文本，返回的向量和模型身份完全一致。各预热一轮后，八轮正式请求的耗时中位数为 1.433 秒和 1.425 秒。

远端 macOS 烟测在编译 Server 时找不到 Control 启动函数。Server 的启动和重启共用该函数，只有 Linux 父进程信号设置需要平台条件。已移除启动函数上的 Linux 条件。便携包检查在离线冷缓存中因解析传递依赖失败。Host 数据库边界现在读取 Cargo 工作区声明，仍禁止生产 Host 的直接仓储依赖。原故障在空缓存复现，修复后同样的缓存条件通过。另通过 18 项 Server 测试、28 项打包测试和两平台发布命令预演。远端实际构建需使用更新后的提交复跑。

| Linux x86_64 安装器 | DEB（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core | 45.47 | 45.73 | 233,843,413 |
| 完整离线 | 84.83 | 86.40 | 451,879,599 |

相对 Agent 仓储拆分批次，完整离线 DEB、RPM 分别少 3,543,640 和 3,178,868 字节。每种格式的 Core 和完整离线组合共用 33 个基础文件。22 份签名在线归档的总量从 73,796,223 降到 67,875,365 字节，归档内的路径清单逐项一致。七组交付预设及完整离线通过上一批和早期共享库两套体积基线，上一批超限的四项在线比较均已通过。

空装 Core 在线单选 Canvas 时只下载七份所需归档，实际下载量从 17,649,639 降到 14,038,020 字节。空装、在线选装和完整离线共通过 53 项原生 WebKit 检查，Fedora 校验两种 RPM 的摘要、CPIO 和隔离安装。Linux 样包使用临时签名，冻结早于 Server 平台修复。正式签名和 Windows、macOS 原生安装仍待验收。见 `data/optional-service-size-20261216/verification.json`。

### 2026-12-17 Manga Worker 接管工作流登记

`manga-record-v14` 将指定阶段的产物检查、工作流创建、重新开始和断点续跑归到同一个 Worker 命令。Worker 在登记时核对项目、章节、请求人和运行中的生成任务，在同一事务写入工作流与队列绑定。同一任务重发可以取得原工作流 ID，同一章节的其他任务遇到运行中工作流时返回冲突。

Host 收到登记响应后将绑定写入生成任务快照，通过原通用入口处理模型调用和任务终态。Worker 已提交而响应丢失时，Host 终结任务的事务可从队列读取绑定并同时结束工作流。若任务已先结束，迟到的登记会在任务状态检查处被拒绝。对外命令和历史断点沿用原数据结构。v14 使用配套 Host，登记实现仅在 Manga Worker 的数据库构建中启用。

隔离 PostgreSQL 的 12 项生成持久化测试和 3 项共享恢复测试通过，覆盖并发争用、重复登记、模拟响应丢失、已结束任务拒绝、指纹不匹配、原工作流续跑和中断后新建。另有 55 项内部合同和进程清单测试、3 项 Worker 注册测试通过。默认开发版 Control 中的漫画工作流登记符号为零，独立 Manga Worker 链接该实现。Core 编译图、能力边界、进程归属和发布清单门禁通过。

使用 Mock 供应商和最小 Manga 组合，在同一数据库从 v13 切换到配套 v14 程序，通过 33 项 CLI 检查。续跑保留工作流 ID 和两个有效断点，重新调用语音与综合两个阶段，并将生成任务快照关联到原工作流。登记后立绘来源变化的用例未向供应商发送请求。另通过 6 项旧 Worker 拒绝及 Core 健康检查，以及 34 项空装 Core 检查。开发夹具复用了其余程序和运行库。见 `data/manga-v14-workflow-owner-20261217/verification.json`。

### 2026-12-17 Manga v14 Linux 原生安装器

| Linux x86_64 安装器 | DEB（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core | 45.46 | 45.74 | 233,776,157 |
| 完整离线 | 85.32 | 86.46 | 452,043,983 |

相对同配置的可选 Service 体积优化版，完整离线 DEB、RPM 分别增加 514,320 和 61,536 字节。22 份离线能力 ZIP 一共增加 231,640 字节，其中漫画归档增加 228,616 字节。七组交付预设和完整离线均通过两套已有体积基线。Core 与完整离线的 33 个基础文件逐项一致，在线与离线能力归档的业务文件哈希相同，22 个选装包均无需 Core Rust 共享库。从 Core 在线单选漫画时，六份依赖归档合计 11,889,295 字节。

两种 Core、两种完整离线及单选漫画共通过 90 项真实 WebKit 检查。空装时只有 24 个基础 Worker 和 Export Service。单选漫画安装六份归档、启动五个可选进程，加载漫画与提示词两个签名模块。完整离线启用全部能力时启动 17 个选装进程。Fedora 核对 RPM 摘要、CPIO 与隔离安装。四份样包使用临时签名，本机桌面 ELF 最高要求 GLIBC 2.43。发布 runner 的 Linux 兼容性、正式签名和 Windows、macOS 实装继续单独验收。见 `data/release-current-v14-20261217/verification.json`。

### 2026-12-17 云端共享运行库与增量部署

云端沿用桌面和便携发行的构建分组。选装 Worker、Service 和外部导入静态链接 Rust 依赖，使用体积优化配置，继续按原进程协议运行。Core Worker 构建结束后，立即暂存同批 `liba4n_db.so` 和 `libstd`。后续选装构建可能改写 Cargo 缓存中的同名动态库，封包只读取暂存副本。旧站点沿用发布清单的能力选择并全量切换一次。

部署范围从发布分组的实际 Cargo 依赖图计算。原规划按声明边反查，Server 的测试专用特性把漫画 Worker 的源码改动误判为 Server 改动。现在同类更改只触发受影响的已选发布进程。增量归档按远端与目标清单的 SHA-256 选文件，未变化的 ONNX 和 Qdrant 复用已发布副本。待复用文件缺失或哈希不符时，规划要求全量重建。重新编译本地 Embedding 还须使用与本次增量发布相同字节的 ONNX 库。

Ubuntu 24.04 Release 实编的 24 个 Core Worker 均链接到同一份数据库库。Manga Worker 和 Image Service 的 ELF 没有 Core Rust 库依赖，26 个程序均通过重定位检查。分批构建前后，Cargo 缓存中的数据库动态库哈希变化，两份 Core 发布库的 SHA-256 保持一致。

同一套云端封包脚本从含漫画、本地 Embedding 和 Qdrant 的基线生成 **4,027,885 字节**增量归档，只含实际 Ubuntu Release Manga Worker 和三份清单文件。四个运行资源与其余程序的哈希保持一致，增量阶段没有下载。全量基线夹具归档为 186,218,373 字节，部分程序及静态页面沿用既有夹具。见 `data/cloud-release-linkage-20261217/release-archive.c1Cs5Z/verification.json`。真实 SSH 切换及在线 Worker 重启期间的服务可用性仍待验收。

补编云端迁移器、Export Service 和 Source Snapshot Worker 后，使用两套隔离 PostgreSQL 通过 34 项空装 Core 和 24 项漫画 Mock CLI 检查。首次用旧桌面迁移器搭配新云端库时出现缺少 Rust 符号，复验使用云端入口生成的静态链接迁移器。另有 35 项部署、29 项能力打包及编译图、能力边界、进程归属和发布清单门禁通过。见 `data/cloud-release-linkage-20261217/verification.json`。

### 2026-12-19 Manga Worker 统一漫画页成图发布

`manga-record-v15` 将手动和自动成图的页面绑定、版本校验和失败图片回收归给 Manga Worker。此前 Core 先绑定图片，Manga Worker 再保存成图阶段产物。第二步失败会留下已绑定的页面，续跑随即被已有成图检查拒绝。新版自动成图从 Core 取得已保存图片后，由 Worker 在同一个事务提交页面绑定、成图阶段产物和旧图清理登记，省去经 Host 转发的发布回调。手动成图调用同一发布实现，Core 在收到发布成功回执后结束独立图片工作流。

自动成图的图片断点按页记录，避免同章页面互相覆盖。页状态更新只推进提示词版本，图片模型请求未变化时仍可复用原图片。发布事务继续核对当前页面版本和图片归属，绑定冲突只回收失败请求的图片。续跑会核对已有的旧格式断点。Host 和 v15 Worker 需要配套升级。

隔离 PostgreSQL 拒绝两个自动成图阶段写入时，页面绑定和成图产物均回滚，两页各保留一个图片断点。续跑复用两个图片 ID，新增 Mock 图片请求为零。手动成图注入旧图删除错误后，重试也复用同一图片，供应商只收到一次请求。最小 Manga 组合通过 30 项 CLI 检查，空装 Core 通过 34 项，使用旧 v14 Worker 的组合通过 6 项拒绝和 Core 健康检查。另有 57 项相关 Rust 检查通过。见 `data/manga-v15-page-publication-20261219/`。

与 v14 开发程序对照，Control 中的漫画页发布和旧完成回调命名符号均降为零。Control 减少 17,360 字节，Manga Worker 增加 499,696 字节，合计增加 482,336 字节。

本批使用候选提交 `4c4252e77fabdda01d6f58c23ea38b8461d6b9be` 重新构建 Linux x86_64 安装器，使用隔离 Cargo 目标目录，避免旧版同名 `.rlib` 进入结果。四份安装器、33 个 Core 文件、22 个能力归档和布局日志逐项记录于 `data/release-manga-v15-20261219-v2/release-final.json`。

| Linux x86_64 安装器 | DEB 字节 | RPM 字节 | 解包文件字节 | 相对 v14 |
| --- | ---: | ---: | ---: | ---: |
| Core | 47,708,604 | 48,008,685 | 233,961,749 | DEB +42,572，RPM +43,392 |
| 完整离线 | 89,088,196 | 90,755,465 | 452,522,271 | DEB -376,180，RPM +99,388 |

完整离线包含 22 份能力归档，在线归档合计 68,020,520 字节，离线归档合计 218,541,644 字节。Core 和完整离线的 DEB/RPM，以及单选 Manga 的 DEB 原生安装均通过隔离 PostgreSQL、Xvfb 和 WebKit 验收。体积变化主要来自 Manga Worker 代码进入可选归档，以及完整离线外层压缩和 Rust ELF 内容的变化。Core 本身只增加约 42 KiB，说明这次归属迁移没有把 Manga 实现重新链接进 Core。

同库升级复现了 v14 的半提交状态。两页已绑定图片却没有成图阶段产物，旧工作流只保存了最后写入的一条图片断点。v15 续跑时依据每张图片的发布记录复核原工作流、请求内容和文件事实，再由 Manga Worker 在页面版本校验下补齐阶段产物。同库切换 Host 和 Worker 的 32 项 CLI 检查通过，两张图片的 ID 和文件哈希一致，新增 Mock 请求为零。更换尺寸后的续跑失败，原图保留且没有新增成图阶段产物。见 `data/manga-v14-v15-upgrade-20261219/recovery-final/report.json`。

### 2026-12-20 Video Worker 定义提示词优化请求

`video-record-v31` 将优化所用的模板、参数、上下文、输出 Schema、追踪标识及工作流业务键一并归给 Video Worker。Core 通过 `ContextAwareJsonPromptDraft` 渲染并组装模型请求，沿用统一的调用预算、流式执行、记录和一次输出纠正。Worker 继续检查业务输出、保存模型断点并在事务中发布提示词。普通更新、删除和优化共用同一个 Host RPC 适配器和下游取消同步逻辑，删除 Orchestrator 的视频优化端口、对应的装配字段以及重复的取消回执结构。

工作流登记信息采用领域层的同一 `UpsertWorkflowRunInput`，数据库和 RPC 共用该类型。Core 的工作流管理器负责登记和最终状态，保留连接失败时结束工作流的能力。此前 Worker 自行登记运行中状态并等待 Host 确认终态，如果 Worker 进程退出，Host 无法可靠结束执行。v31 在 Worker 收到工作流 ID 前完成统一登记，连接断开时由 Core 结束执行，减少跨进程终态确认步骤。

隔离 PostgreSQL 在模型断点保存后阻塞发布事务并终止 Video Worker，工作流变为 failed，断点保持 completed。重启后复用同一模型结果完成发布，新增模型请求为零。v30 到 v31 的同库升级也保留原工作流 ID、断点 ID 和指纹。两次验收各 20 个 Mock 请求，其请求路径和请求体与 v30 对照逐项一致。通过 142 项 Rust 测试、21 项 Worker 退出续跑、21 项同库升级、34 项空装 Core、8 项旧 Worker 拒绝与 Core 健康 CLI 检查，以及模型调用登记、Core 编译图和能力边界门禁。证据见 `data/video-optimization-v31-20261220/verification.json`。

此批重建了开发版 Host 和 Video Worker，其他测试进程使用 v15 Release 产物。Control 中旧的专用优化端口相关命名符号从 28 个降到零，文件从 256,410,840 字节变为 256,452,496 字节，增加 41,656 字节。本批收益主要体现为业务归属和恢复一致性。新的 Host 与 Worker 合同需要配套发布，共享数据库运行库及完整离线安装器须使用新源码重新构建和测量。视频其他生成阶段仍有专属请求装配在 Core 中。

### 2026-12-20 Video Worker 统一帧与最终视频提示词请求及校验

`video-record-v32` 将首帧、分镜、边界帧及各模式最终视频提示词的原文提取、变量组装、上下文包、调用键、指纹参数和业务输出校验归给 Video Worker。Core 通过同一个模型执行入口渲染用户模板、记录模板依赖、执行模型流和一次纠正，并持久化通用断点及自定义输出。不同帧类型和最终提示词共用同一生成连接完成校验，Worker 已持有待发布的解析结果，收到模型追踪回执即可提交产物。删除旧 `video.prompt.validate_output` RPC、装配端口和传输 DTO，已保存提示词的复核直接使用本地校验函数。

原文选择、参考图和输出字段等业务规则保持原有语义。对照 v31 使用同一开发构建配置，Control 从 256,452,496 字节降至 256,035,952 字节，Video Worker 从 61,474,488 字节降至 61,138,040 字节，两者合计减少 752,992 字节。Control 中旧帧校验入口、原文选择函数和独立校验 RPC 的命名符号均降为零。共享片段规划仍需使用上下文包及变量构造函数，因此当前两个程序仍链接这部分辅助实现。

隔离 PostgreSQL 和 Mock 供应商分别通过 45 项完整导演 CLI、46 项分镜帧同库升级、46 项最终视频提示词同库升级、34 项空装 Core、8 项旧 Worker 拒绝与健康检查。三轮导演验收各 57 次请求，路径和请求体与 v30 逐项一致。两项升级测试在 v31 保存模型断点后注入发布错误，切换到 v32 后保留原工作流、断点 ID、指纹和断点内容，续跑新增模型请求为零。另有 426 项相关 Rust 测试、默认 Tauri 编译、模型调用登记和 Core 架构门禁通过。回执见 `data/video-model-owner-v32-20261220/verification.json`。

本批开发测试复用上版 Release 的其他进程和共享库，新增 Host 与 Video Worker 合同须配套发布。完整离线安装器的 Release 体积尚待重测，共享片段规划与插入片段的专属模型编排仍需继续迁移。

### 2026-12-20 Video Worker 接管共享片段规划及插入片段的模型请求

`video-record-v33` 将共享片段规划的镜头上下文、提示词变量、模板依赖和业务输出校验，以及插入片段的工作流登记输入和模型请求，交由 Video Worker 生成。Core 沿用原有模板渲染、模型执行、一次纠正及通用断点保存。插入片段取消两次独立的准备和校验 RPC，在同一条生成连接内复核任务、时间线版本和结果。上下文包、视频模型变量和请求构造函数只链接进 Video Worker。

旧版先在工作流写完成状态，再提交任务终态。第一笔写入失败时，第二笔把已有完成断点的工作流标为不可恢复。新版由现有任务终态事务一并提交插入片段工作流状态。升级迁移只恢复缺少阻断原因且指纹匹配的失败草稿，复跑仍核对任务、来源和结果。

隔离 PostgreSQL 中先用 v32 保存插入片段和共享规划的模型断点，再注入写入失败。配套升级后两项均保留原工作流、断点和指纹，新增模型请求为零。两次同库升级各通过 46 项导演 CLI，57 次 Mock 请求的路径及请求体均与 v32 逐项一致。同配置开发构建的 Control 和 Video Worker 合计减少 995,096 字节，Control 中视频上下文包和阶段变量组装的对应符号降为零。[验收记录](../../data/video-model-owner-v33-20261220/verification.json)

### 2026-12-20 v33 的 Linux Release 交付验证

以远端 `master` 的 `6ffc9a676` 冻结源码，沿用上一批的压缩设置构建临时签名安装器。

| 交付 | DEB（MiB） | RPM（MiB） | 解包文件字节 |
| --- | ---: | ---: | ---: |
| Core | 45.49 | 45.78 | 234,277,909 |
| 完整离线 | 84.86 | 86.49 | 452,713,871 |

完整离线 DEB 和 RPM 分别少 105,048 和 63,584 字节。解包后多 191,600 字节，其中桌面主程序增加 283,392 字节，Video Worker 减少 124,608 字节。22 份在线与离线归档内的业务文件逐项一致，各归属之间没有字节相同的文件副本。七套在线下载组合及完整离线通过上一批的体积门禁。

四份安装器、完整离线单选 Video 和空装 Core 在线单选 Video 共通过 106 项原生 WebKit 检查。空装只有 24 个基础 Worker 和 Export Service。在线单选 Video 下载 8 份归档，共 16,653,339 字节。两种单选均启动 7 个选装进程，导入、回放和剪辑通过。用归档中的同一 Release Worker、配套运行库和开发版 HTTP Host 通过 45 项导演 CLI，57 次 Mock 请求与同版开发 Worker 逐项一致。Fedora 容器核验 RPM 载荷并完成隔离安装。同一提交的 Ubuntu CI Core DEB 为 48,087,120 字节，在干净的 Ubuntu 24.04 执行软件包安装后，27 个程序的动态依赖和重定位均通过。Ubuntu 结果覆盖 Core，完整离线实装使用本机临时签名样包。[发布验收记录](../../data/release-video-v33-20261220/verification.json)

空构建目录的 Cargo 日志显示 `a4n-service-protocol` 与 `a4n-progress` 各编译 6 次，`a4n-db` 编译 3 次。分组用静态链接保留选装进程的独立更新，用同批共享库交付基础 Worker，单独构建 Import 以隔离额外 ZIP 解码依赖。要继续压缩完整包，须按这些分组核对重复链接及运行库成本。

`debug` 后续从 Host 变量表删去风格、语言、时长、画幅和参考图五个副本。Worker 直接使用经校验的执行参数组装这些字段。隔离导演 CLI 45 项通过，57 次 Mock 请求逐项一致。本批安装器对应远端 v33 源码。[对照记录](../../data/video-template-variables-20261220/verification.json)

### 2026-12-20 Video Worker 统一共享片段规划的复用和发布

`video-record-v34` 将整份规划的复用准入、已发布镜头选择、旧规划校验及发布收归 Video Worker。Host 只解析拍摄剧本来源、构建一次当前来源投影，以及提供模板渲染、模型调用、断点和进度回调。Worker 在章节写锁及活动工作流约束下读取旧规划并提交整份复用结果，避免在读取和重新发布之间覆盖并发编辑。整份复用直接返回已保存记录，模板规则只在需要生成或合并时请求渲染。

移除独立的 `video.prompt.prepare_materials`、`video.prompt.validate_segment_plan` 和 `video.prompt.publish` RPC。素材查询、来源片段划分和旧规划校验在 Worker 内完成。素材准备和发布输入移出 Host 合同，校验直接借用已有镜头投影及动作节拍，删除原校验传输结构和 Host 中的旧规划查询、复用规则及阶段门禁转发。

同配置 Linux 开发构建中，Control 从 255,728,624 字节降到 255,235,288 字节，Video Worker 从 60,442,688 字节降到 59,861,536 字节，两者合计减少 1,074,488 字节。隔离数据库通过 428 项相关 Rust 测试、45 项导演 CLI、46 项从 v33 同库恢复检查。两次完整导演流程各 57 次 Mock 请求均与 v33 一致。升级前保存的镜头断点保留原工作流 ID、断点 ID 和指纹，恢复新增模型请求为零。空装 Core 34 项及 v33 Worker 拒绝与健康检查 8 项通过，复验前后 Core 程序哈希一致。当前合同需要配套 Host 和 Worker，不新增业务数据库迁移。完整离线安装器须重测。[验收记录](../../data/video-segment-owner-v34-20261220/verification.json)

远端 v33 的工作区测试缺少 Qdrant，模型验收及 Nightly 格式检查缺少 `rustfmt`。浏览器测试的 Vite 就绪检查受到彩色终端控制字符影响。Generation Web/Tauri 任务的多行命令实际未传入正确 Cargo feature，两个指定测试均要求 `embedded-capabilities`。现由同一隔离数据库与 Qdrant runner 执行该任务，构建实际需要的外部 Worker。Tauri 图片生成测试改为安装并启用 `image-generation` 和 `image-provider`，测试依赖图与产品拆包一致。旧 Host 数据库边界测试同步至 Cargo metadata 输入，构建反馈的关闭测试等待真实就绪。Windows 与 macOS 旧任务在原时间限制内未完成构建，验收预算调整至四小时，仍需在远端实测。供应链检查另报告依赖公告，尚待逐项处理；本批不调整第三方依赖版本。

### 2026-12-20 Video Worker 单独持有视频执行投影

`video-record-v35` 通过同一生成连接接收已解析的拍摄剧本和来源身份。Host 继续解析整章与局部拍摄设计，并从剧本直接取得模型断点所需镜头 ID。Video Worker 负责将剧本转换为视频执行场景、人物、动作节拍与导演约束。生成与手工修改共用转换函数，生成只构造实际使用的场景集合。旧 Host 内的视频执行投影实现已移除。

同配置开发构建中，Control 从 255,235,288 字节降到 255,128,856 字节，Video Worker 从 59,861,536 字节降到 59,638,400 字节，合计减少 329,568 字节。Control 中涉及视频执行投影的 13 个旧函数范围合计 12,481 字节，迁移后归零。隔离数据库通过 429 项相关 Rust、45 项导演 CLI、46 项从 v34 同库升级、34 项空装 Core 和 8 项旧 Worker 拒绝检查。两轮各 57 次 Mock 请求逐项一致，升级复用原镜头断点，新增模型请求为零。配套合同须升级到 v35。[验收记录](../../data/video-projection-owner-v35-20261220/verification.json)

继续核对重复链接与编译。v34 同配置的两个开发 ELF 有 19,386 个名称与大小均匹配且至少 64 字节的函数范围，合计 11,425,338 字节。其中 1,583 个地址范围的机器码逐字节相同，共 210,756 字节。数据库、领域类型、SQLx、Serde、Tokio 等均参与重复链接。实际独立选装和单块压缩仍需依据 Release 归档核算总收益。 [符号对照](../../data/video-segment-owner-v34-20261220/linkage-duplication.json)

可选 Worker 与 Service 两个静态构建组有 218 个重叠依赖，其中 192 个 feature 集一致。合并会扩大 19 个 Worker 公共依赖和 9 个 Service 公共依赖的 feature 集，包括给 Service 侧 `a4n-error` 启用数据库特性，以及给 Worker 侧添加 HTTP/2 等传输能力。采用两个构建组，分别控制实际链接闭包。后续应进一步评估共享运行库及其独立升级成本。 [编译图对照](../../data/video-segment-owner-v34-20261220/build-group-feature-comparison.json)

### 2026-12-20 v35 Linux Release 和按需安装

在相同默认 Release 和 XZ 参数下，完整离线 DEB 为 84.72 MiB，RPM 为 86.35 MiB，分别比 v33 减少 142,764 和 146,760 字节。Core DEB 与 RPM 为 45.41 和 45.70 MiB。每种格式的 33 个基础文件与完整离线包逐项一致。完整离线包的 22 份能力归档均与发布清单的哈希一致。

临时签名安装器通过 106 项实际 WebKit 检查，覆盖空装 Core、完整离线安装和 Video 单选。从 Core 在线安装 Video 时实际下载 8 份归档，共 16,591,685 字节，启用了 7 个可选进程。本地 Qdrant 与 Embedding 的在线归档合计 30,776,421 字节，占 22 份在线归档字节的 45.33%。[安装器及启动回执](../../data/release-video-v35-20261220/verification-baseline.json) [能力归档清单](../../data/release-video-v35-20261220/capability-archives.json)

同一 Core 另通过 16 项在线安装、单包更新和回滚检查。使用同一合同的开发 Video Worker 构造临时签名的 0.1.1 测试包，更新时仅下载这一份归档。回滚还原原 Worker 文件，核对 33 个 Core 文件、三个共享服务进程，以及更新前后保存的两个视频哈希。[Video 更新与回滚](../../data/release-video-v35-20261220/native-baseline-core-deb-video-update/report.json)

### 2026-12-20 精简桌面 HTTP 依赖和项目归档组装

通用 HTTP 依赖与 Tauri 更新器统一使用 `reqwest 0.13` 和平台 TLS。此前业务请求使用 `reqwest 0.12` 与平台 TLS，更新器单独使用 `reqwest 0.13` 与 Rustls，两份实现进入同一个桌面程序。Linux、Windows 和 macOS 的默认桌面依赖图均已收敛至一个版本和一套后端，依赖图门禁检查两种重复。更新器保留系统代理和原归档格式，依赖限定在注册更新命令的桌面目标。iOS 和 Android 的目标图已排除更新器。HTTP、mTLS 和更新下载行为以及实际安装器减量单独记录。

后续候选通过 219 个 workspace 包的 `--all-targets` 编译检查、50 项 HTTP 和服务管理检查及 2 项桌面更新恢复测试。其中一项测试启动独立 TLS 服务，校验连接与轮换客户端证书后的重新连接。实际应用更新下载仍须由合并后的 Release 验证。

Agent、Asset Graph、Source Snapshot 和 Import Review 已经由 Host 的包进程注册表发送 RPC。删除四个无人依赖的旧 Client，减少 978 行 Rust 及其构建目标。旧 Import Review Client 缺少当前接口，曾导致整个 workspace 无法通过编译。

项目族导出和统一项目包现在共用派生项目与快照 ID 投影、行查询、媒体索引和清单组装。项目族的导入和派生复制在数据库事务内调用媒体写入或复制，失败时由文件清理流程处理。把这些调用拆成多个 RPC 会把事务结果和文件所有权分到不同进程。现有项目包导入已经通过 Import Service 传输归档和解包结果，进一步迁移应先核对大项目的载荷和回滚机制。

同一份 Linux Release 桌面构建产生了 1,129,710,022 字节的 `liba4n_tauri_lib.a` 和 8,026,200 字节的 `liba4n_tauri_lib.so`。静态库中的 3,172 个目标文件包含 Host 装配、Control、Orchestrator、数据库和两个版本的 HTTP 客户端。桌面安装器未交付这两份构建产物，iOS 构建脚本需要其中的静态库。[构建产物清单](../../data/release-video-v35-20261220/desktop-library-artifacts.json)

在 debug 中已将桌面应用模块移到桌面二进制目标，库入口仅在移动端编译具体实现。桌面测试随入口移到对应二进制目标。Linux 开发测试构建的静态库为 21,848,574 字节，其中项目对象仅来自空的库入口，Host 装配、Control、Orchestrator 和数据库对象均已移出。桌面各目标编译、WebKit 启动设置和两项桌面更新恢复测试通过。Release 构建耗时、实际安装器和 iOS 构建待复验。[桌面目标验证](../../data/desktop-entry-boundary-20261220/verification.json)

### 2026-12-20 Linux 桌面程序按体积优化

同一份 v35 Linux x86_64 源码对比桌面 Host 的 `opt-level=3` 与 `opt-level=z`，使用同一批预编译组件、22 份可选归档和各安装格式原有的 XZ 参数。四组安装器的解包清单中，唯一变化的文件是桌面主程序，从 113,266,704 字节减至 67,402,368 字节。

| 安装器 | 默认配置（MiB） | 体积优化（MiB） | 降幅 |
| --- | ---: | ---: | ---: |
| Core DEB | 45.41 | 35.60 | 21.59% |
| Core RPM | 45.70 | 36.04 | 21.15% |
| 完整离线 DEB | 84.72 | 75.16 | 11.29% |
| 完整离线 RPM | 86.35 | 74.38 | 13.86% |

体积优化会保留 Tauri 用来比较安装格式的五个字符串，标记前缀因此出现六次。打包入口先确定位于原程序中的单一 `UNK` 标记，退出时恢复该位置。安装器检查以原始程序为参考，确认对应位置的格式正确，其他字节一致。四份优化后的临时签名安装器完成 76 项真实 WebKit 检查，验证了 DEB/RPM 格式识别、Core 启动、Video 单选、完整离线安装和视频后处理。

三轮交替执行同一条 Video 路径。登录中位时间为 6.43 和 6.70 秒，完成安装所选依赖为 8.03 和 8.42 秒，完成视频推送和后处理为 11.13 和 11.70 秒。以上为本机试验的端到端时间。debug 的 Linux x86_64 发布步骤已为桌面 Host 接入体积优化。[体积与实际运行对照](../../data/release-video-v35-20261220/comparison.json)

包含 HTTP 依赖统一、桌面二进制入口拆分和体积优化的 `978054e6`，Core DEB 和 RPM 为 35.30 和 35.74 MiB，完整离线包为 74.92 和 74.24 MiB。以 v35 默认 Release 为对照，完整离线包分别缩小 11.57% 和 14.02%。每种格式的 33 个 Core 文件与完整离线包逐项一致，完整离线包另带 22 个能力归档。Release 输出目录的 `deps/` 仍有空桌面库入口的产物，静态库为 21,850,640 字节，业务对象由桌面二进制目标编译。78 项真实 WebKit 检查覆盖 DEB 和 RPM 启动、HTTPS 签名更新下载、DEB 全量离线安装与 RPM 单选 Video。Core 在线选装 Video 实际下载 8 份归档，共 16,596,825 字节，并完成视频推送和后处理。安装器使用临时验收签名。[Linux 验收](../../data/release-978054e6/verification.json)

这版 Core 仍交付 32,103,576 字节的共享数据库库。库内可按 Manga 和 Galgame 命名空间分别归属 25 和 89 个导出代码地址，Core 随附程序没有对这些地址的直接动态引用。项目删除和重置会在库内部调用 Galgame 记录清理，需按运行时调用区分跨能力数据维护与选装能力专用仓储，验证拆分后旧项目仍可处理。导出符号统计用于定位，实际安装器减量由重建对照确定。[共享数据库符号与调用方](../../data/release-978054e6/core-database-export-usage.json)

macOS 的 v34 CI 已生成应用和 DMG。启动测试此前要求所有 Worker 链接 Core 数据库库，在检查 Agent Worker 时退出。测试现在读取发布构建组，检查 Core Worker 的动态依赖和加载路径，并拒绝选装 Worker 链接 Core 的 Rust 或数据库动态库。四项针对链接分类的夹具通过，macOS 实装待复验。[macOS CI](https://github.com/GTJasonMK/A4N/actions/runs/50574879779) [链接检查记录](../../data/desktop-entry-boundary-20261220/macos-worker-linkage-fixture.json)

远端 `master` 的 `17cf4f5ec` 已通过 29,146 项完整模型验收。Nightly 运行时缺少 FFprobe，并在备份测试 Worker 时耗尽磁盘。工作区测试配置已添加 FFmpeg 并去除调试段。隔离测试复核数据库启动门禁指向实际最后一项迁移，停用 Video 会停止专属 Worker，同时共享进程继续可用。桌面本地推理分别验证 Core 报告能力不可用，以及启用额外构建能力后可读取模型目录。Nightly 其余失败和整套复验待完成。[模型验收](../../data/hfd/data/a/model-full/report.json) [Nightly](https://github.com/GTJasonMK/A4N/actions/runs/50589698688)

### 2026-12-20 普通模型断点与拍摄剧本升级

漫画提示词优化、视频提示词优化和插入片段恢复原先调用数据库的默认断点入口。该入口处理拍摄剧本升级回执，使漫画和视频 Worker 都链接了相关校验。默认入口现在统一按指纹读取并解析普通模型断点，遇到拍摄剧本升级回执直接报错。拍摄剧本和逐镜头视频规划显式走升级入口，沿用回执校验和迁移前后请求匹配。两条路径共用查询和模型输出解码。

相同开发构建配置下，两个 Worker 的升级校验符号都从 6 个降至零，程序合计减少 1,962,376 字节。替换单个 Worker 后，漫画优化和视频插入分别沿用原工作流、断点及指纹。视频优化在发布事务失败后复用已校正输出。三条 CLI 路径的重试新增模型请求均为零，分别通过 36、46 和 20 项检查。[断点验收](../../data/llm-checkpoint-boundary-20261220/verification.json)

### 2026-12-20 Core 的 Galgame 仓储边界

Galgame 的剧本及素材读写、编辑、节点图与存档读取由 `galgame-storage` 控制，Galgame Worker 和需要验证项目包的 External Import 构建启用该特性。默认 Host 与共用数据库构建均排除该特性。项目删除、生成数据重置和创作文档失效继续在原事务内清理旧剧本及关联记录。项目删除和重置调用同一份剧本、场景、台词及选项清理，删去原项目删除中重复的级联查询。

与 `b1fe44cd` 相同配置的 Linux Release 组件对照，Core 的 `liba4n_db.so` 从 32,103,448 降到 31,794,736 字节。Galgame 导出代码区间从 89 个降至 1 个，剩余区间属于共用清理。Galgame 和 Import Review 的 Release Worker 均无 Core 数据库和 Rust 共享库依赖。隔离 PostgreSQL 在启用及关闭仓储特性的两种构建中均验证了来源同步和剧本重置、删除，保留原作章节。[Release 链接对照](../../data/galgame-storage-boundary-20261220/release-linkage.json)

从 Core 安装通过临时签名校验的 Galgame 能力包后，通过 140 项 CLI 检查。卸载时保留了 1 份剧本、2 个节点图修订和 1 个存档。卸载后，Core 仍可显式重置该项目、清理这些记录并删除派生项目，原作项目仍可读取。独立安装 External Import 的隔离运行通过 59 项检查，包括用导出的项目族包和统一项目包恢复 Galgame 历史。[Galgame CLI](../../data/galgame-storage-boundary-20261220/galgame-cli/report.json) [External Import CLI](../../data/galgame-storage-boundary-20261220/import-cli/report.json)

Linux x86_64 候选 `a111a4a8` 的临时签名安装器实测如下。`978054e6` 是上一份实测安装器，表中的整包差额包含两个提交之间的全部变化。

| 安装器 | `978054e6`（字节） | `a111a4a8`（字节） | 减少（字节） |
| --- | ---: | ---: | ---: |
| Core DEB | 37,014,828 | 36,934,576 | 80,252 |
| Core RPM | 37,474,897 | 37,398,725 | 76,172 |
| 完整离线 DEB | 78,560,304 | 78,451,012 | 109,292 |
| 完整离线 RPM | 77,848,105 | 77,665,989 | 182,116 |

同一格式的 33 个 Core 文件与完整离线包的对应文件哈希一致。完整离线包含 22 份能力归档和签名索引。59 项实际 WebKit 检查覆盖两份 Core 空装登录、完整 DEB 单选 Galgame 及完整 RPM 启用全部能力。单选 Galgame 运行六个选装进程，完整 RPM 运行 17 个选装进程。[安装器与 WebKit 验收](../../data/galgame-storage-boundary-20261220/verification.json)

### 2026-12-20 Core 的 Manga 仓储边界

`manga-storage` 将漫画页记录、参考图绑定、产物写入、任务登记和续跑选择限定在 Manga Worker 的仓储构建。Host 在改编工作区读取预处理产物与指纹，直接调用共用查询。创作文档删除沿用同一事务对漫画工作流加锁并使下游断点失效。单项读取与产物写入复用按作用域查找的查询，批量预处理查询直接生成按章节索引的结果。

Core 默认构建与选装 Worker 构建均通过编译，依赖门禁覆盖默认 Host 与发行版共用数据库库。无选装特性的 6 项隔离 PostgreSQL 检查包含删除改编计划、保留上游断点、连接池预算和千章批量读取。有 `manga-storage` 的 27 项检查覆盖漫画仓储与断线后的工作流登记。[Core 检查](../../data/manga-storage-boundary-20261220/core-database/command.log) [选装检查](../../data/manga-storage-boundary-20261220/optional-database/command.log)

同一 Linux Release 构建分组下，Core 的共用数据库库由 31,794,736 降至 31,220,152 字节，Manga 导出代码区间由 25 降至 6。独立构建的 Manga Worker 无 Core Rust 与数据库动态库依赖。从 `a111a4a8` 的 Core DEB 以临时签名选装 `294f3840` 的 Manga Worker，通过 15 项实际 WebKit 检查。安装只引入六份归档，启动五个选装进程，并核对已安装 Worker 与独立构建产物的 SHA-256。`294f3840` 另通过 29,146 项 `model-full` 检查，包括 21 组 CLI 与 6 组 Chromium，已推到 `master`。完整离线安装器的实测仍对应上列 Galgame 批次。[Release 链接对照](../../data/manga-storage-boundary-20261220/release-linkage.json) [旧版 Core 选装回执](../../data/manga-storage-boundary-20261220/previous-core-compatibility.json) [完整验收](../../data/ms1/data/a/model-full/report.json)

Nightly 的构建反馈自检曾在 Cargo 产出彩色日志时无法识别已编译的基线目标。测量命令明确关闭构建日志颜色，真实 Cargo 夹具主动带入 CI 的彩色环境，本地重跑通过。[失败复现](../../data/manga-storage-boundary-20261220/feedback-colored-before.log) [复验](../../data/manga-storage-boundary-20261220/feedback-colored-after.log)

### 2026-12-21 `294f3840` 的 Linux 安装器实测

同一内容树构建的五份临时签名安装器通过布局与运行检查。单选漫画的 DEB 使用正式发布入口的 `--offline-package-set manga`，只带六份能力归档及签名索引。与完整离线包和 Core 共用相同桌面程序及 33 个基础文件。

| 安装器 | 字节 | MiB |
| --- | ---: | ---: |
| Core DEB | 36,832,852 | 35.13 |
| Core RPM | 37,279,229 | 35.55 |
| Manga 离线 DEB | 43,209,604 | 41.21 |
| 完整离线 DEB | 77,849,060 | 74.24 |
| 完整离线 RPM | 77,567,061 | 73.97 |

五份安装器的签名均重新通过校验。74 项实际 WebKit 检查覆盖 Core 空装、完整包中单选漫画、完整 RPM 启用全部能力和单选漫画离线 DEB。完整包保留 22 份能力归档。完整 DEB 与 RPM 较 `a111a4a8` 分别减少 601,952 与 98,928 字节。[Linux 验收记录](../../data/release-294f3840/verification.json)

### 2026-12-21 Core 的 Video 专属仓储和帧图准入

`video-storage` 只为 Video Worker 构建时间线读写、片段规划草稿、素材专属投影以及视频提示词完整性校验与写入。Core 保留图片和视频通用记录、历史项目清理、生成任务与采用记录所需的共同查询。视频素材库直接返回领域记录，合并章节参考图的查询与提示词 metadata 的重复更新入口。

`video-record-v36` 将通用图片链路中的视频帧准入和边界连续性参考图计算合并至一次 `video.prompt.prepare_frame_image` RPC。Worker 核验请求者项目权限、提示词所属项目及章节，再基于同一份提示词完成生成检查与参考图排序。预览继续允许已有成图；执行仍拒绝运行中或已有成图的提示词。未安装或停用 Video 时，该视频帧专用请求无法通过 Worker 准入。默认 Core 无须编译这一套视频提示词写入和编辑规则。

macOS 上一批真实启动失败的原因已从 Worker 日志确认。配置读取 Worker 在启动时需要 `A4N_PROVIDER_CREDENTIAL_KEY`。隔离 Smoke 的 CI 步骤生成独立的 32 字节 Base64 主密钥并检查输入。Linux 使用发布 Worker 复现缺钥退出及有钥健康，macOS runner 的新一轮实装还需验收。[macOS 失败日志](../../data/video-storage-boundary-20261220/ci-macos-b1/artifacts/macos-tauri-smoke/launcher.log) [隔离 Worker 回执](../../data/video-storage-boundary-20261220/mac-config-key-worker-db/command.log)

`b72cdcfa` 的精确内容树通过 29,146 项 `model-full` 检查，覆盖 21 组 CLI 与 6 组 Chromium，已通过原有推送门禁快进至 `master`。默认 Core 和独立 Video Worker 构建、依赖图门禁及 67 项定向数据库和应用检查均已通过。最新整包体积仍以实际重建结果为准。[完整模型验收](../../data/vs6/data/a/model-full/report.json) [推送回执](../../data/video-storage-boundary-20261220/push.log)

以 `294f3840` 的实际 Linux Core 共享库为基线，采用同一 Release 构建分组，`liba4n_db.so` 从 31,220,152 减至 30,798,632 字节。Video 数据库命名导出代码区间由 132 个减至 73 个，代码区间合计由 122,433 减至 44,919 字节。独立 Video Worker 为 12,397,040 字节，无 Core Rust 或数据库共享库依赖。两份文件合计较基线少 366,184 字节。完整离线安装器的实际压缩体积待重建。[Release 链接对照](../../data/video-storage-boundary-20261220/release-linkage-v36.json)

### 2026-12-21 Canvas 仓储及节点运行合同

`canvas-storage` 将画布创建、图拓扑保存、引用校验、媒体资产登记及节点产物发布限定在 Canvas Worker 构建。Core 仍可读取图版本、维护漫画和画布共用文本素材、导入导出项目历史，并回收失败的生成记录。图创建和文本素材读写复用同一项目身份查询，来源模式沿用领域合同校验。

五类节点入口统一使用 `CanvasNodeApplicationInput` 和已有的 `CanvasNodeRun`。工作流和节点的图版本只保留一个来源，节点生命周期从同一目标身份计算断点键，并保存提交用户。图片、视频和编辑产物使用同一份生成规格登记、发布及一致性校验。删除 Runtime 到 Orchestrator 的重复运行参数和转换，无需调整公开命令、RPC 字段和数据库结构。

候选 `1453f188` 的默认 DB、Control、Server、CLI、Tauri 及单独 Canvas Worker 编译通过。无选装特性的 3 项数据库检查、90 项 Canvas 仓储和 Worker 检查、69 项 Orchestrator 检查通过。覆盖图版本冲突、节点取消、导入映射、图执行续跑、项目归档与删除。首轮 Orchestrator 整组测试超过 60 秒，保留超时报告，按现有测试名称分批复验全部通过。[Core 检查](../../data/canvas-storage-boundary-20261221/core-database/command.log) [仓储和 Worker 检查](../../data/canvas-storage-boundary-20261221/canvas-database/command.log) [Orchestrator 复验](../../data/canvas-storage-boundary-20261221/orchestrator-database/command.log)

同配置 Linux Release 组件中，Core 共享数据库库为 30,709,720 字节，较 Video v36 再减少 88,912 字节。以 `294f3840` 的实际 Core 库为基线，Canvas 数据库导出代码区间由 62 个减至 31 个。独立 Canvas Worker 为 8,647,072 字节，只链接系统 C、数学和 GCC 运行库。该批实际预编译程序及共享库通过 34 项空装 Core CLI 与 126 项临时签名选装 Canvas CLI。无 Video 包时正常生成和裁剪视频；登记、成片发布及音频导入的故障注入继续通过，恢复不增加供应商提交。[Release 对照](../../data/canvas-storage-boundary-20261221/release-linkage.json) [Core CLI](../../data/release-1453f188/cli-core/report.json) [Canvas CLI](../../data/release-1453f188/cli-canvas/report.json)

### 2026-12-21 进程程序名的唯一来源

全部 31 个 Worker 与 10 个 Service 均已由各自的 `binary` 声明独立启动。历史 `a4n-component-host` 仍是 workspace 成员，默认引用所有 Worker 和 Service，normal/build 依赖图包含 564 个包版本节点和 152 个 A4N crate，并保留三处启动分派和 41 个重复的 `launcher` 字段。删除该 crate、分派分支及字段后，程序定位、所有权、发布工具和测试夹具统一读取 `binary`。工作区成员由 219 个减至 218 个，原有进程组更新和回滚测试继续验证共用测试程序的监督行为。

Core、Canvas、Manga、Video、Full 五个集合的选取结果、Worker、Service 和工具清单共 20 份输出全部逐字节一致。53 项 catalog、45 项 ServiceManager、15 项 Worker 注册和服务配置、19 项 Server、65 项 CLI 单测以及 61 项 Python 创建夹具、部署和发布检查通过。ServiceManager 六项既有忽略用例尚未执行。包含本节与 Canvas 改造的候选相对 `b72cdcfa` 涉及 73 个文件，净减少 624 行，整包发布与实际 Server 删除恢复测试仍在验证。[源代码候选](../../data/process-binary-identity-20261221/candidate.commit) [清单和验证目录](../../data/process-binary-identity-20261221/)

### 2026-12-21 完整离线包的剩余载荷

`294f3840` 的实际 Core DEB 解包文件共 185,992,925 字节，其中桌面程序 66,181,880 字节，共享数据库库 31,220,152 字节，独立迁移器 9,711,368 字节。22 份在线能力 ZIP 合计 67,885,246 字节，Qdrant 本机程序包和本地 Embedding 运行库包分别为 21,716,873 字节与 9,165,994 字节，合计占在线选装归档的 45.5%。完整离线 DEB 相较 Core 实际增加 41,016,208 字节，包含全部能力及本机运行依赖，也利用了外层统一压缩的跨文件去重。此后继续缩减 Core 业务编排和共享仓储，完整离线收益需结合独立程序及本地运行库的交付成本测量。[Core 文件清单](../../data/release-294f3840/core-deb-files.json) [实际安装器验收](../../data/release-294f3840/verification.json)

### 2026-12-21 Canvas 选装与完整离线成品

基于 `1453f188` 的实际 Linux Release，五份临时签名安装器通过校验。完整离线继续交付全部 22 份能力归档。单选 Canvas 的 DEB 由正式构建入口选出七份依赖归档，包括生成视频所需的 Provider 和裁剪所需的媒体运行时。安装后启动六个选装进程，Video Record Worker 不在交付闭包。完整包内选择 Canvas 时，落盘归属与单选 Canvas 离线包一致。同格式的所有安装器共有 33 个逐项哈希相同的 Core 文件。

| 安装器 | 字节 | MiB |
| --- | ---: | ---: |
| Core DEB | 36,706,004 | 35.01 |
| Core RPM | 37,179,741 | 35.46 |
| Canvas 离线 DEB | 43,396,828 | 41.39 |
| 完整离线 DEB | 77,792,112 | 74.19 |
| 完整离线 RPM | 77,465,869 | 73.88 |

75 项实际 WebKit 检查通过，覆盖空装 Core、Canvas 依赖选取、签名前端模块加载和完整 RPM 启用全部能力。相较 `294f3840`，Core DEB 和 RPM 分别减少 126,848 和 99,488 字节，完整离线分别减少 56,948 和 101,192 字节。本批主要缩小 Core 的依赖和业务归属，完整包仍装入同一批独立能力。生产信任根和默认线上能力索引仍待发布。[Linux 成品与验收记录](../../data/release-1453f188/verification.json)

同一空装 Core DEB 连接本机临时签名仓库，管理员在线选择 Canvas 时只发出七次归档下载，共 14,043,687 字节。落盘归属、文件哈希、WebKit 模块和六个选装进程均通过核对，新增 16 项原生检查。对 Core 的 33 个文件和全部选装归档的 167 个文件逐一比对 SHA-256，未发现内容完全相同的文件。进一步缩小完整包需要针对各进程的链接代码和 Qdrant、ONNX Runtime 等载荷测量。[在线下载回执](../../data/release-1453f188/native-core-deb-online-canvas/registry-archives.json) [文件去重核对](../../data/release-1453f188/exact-duplicate-files.json)

### 2026-12-21 Import ZIP 编译闭包

文件、项目及主题导入均无密码输入。独立 Import Service 移除 ZIP 默认 AES 特性，保留现有非加密编解码。独立进程的 normal/build 依赖减少 10 个，Release 程序从 3,251,672 减至 3,239,992 字节。40 项导入测试与实际 Service 进程测试通过。新旧 Release 的六个归档输入响应逐项一致，其中 Stored、Deflate、Bzip2、Zstandard 成功，LZMA 对照夹具和密码 ZIP 保持原错误。XZ 另由导入测试覆盖。[Import 回执](../../data/import-zip-boundary-20261221/verification.json) [定向测试](../../data/import-zip-boundary-20261221/tests.log)

### 2026-12-21 能力排空和持久恢复

Host 重启后可从数据库恢复没有内存队列项的任务。持久终态已写入时，内存队列同步允许该项不存在；缺少执行者的取消通知返回未通知。用户取消和项目或功能包排空共用这一结果，预留任务取消，失去执行者的运行任务标为中断。15 项内存队列和 11 项隔离数据库检查通过，包含仅有持久快照的重启、预留、运行及工作流绑定。实际 Server 夹具可显式使用生产 Sidecar 配置与预编译程序目录，保留现行嵌入模式测试。[队列回执](../../data/generation-recovery-boundary-20261221/queue-tests.log) [数据库回执](../../data/generation-recovery-boundary-20261221/database/command.log)

新版 Server 在 Sidecar 模式通过实际删除排空及快照订阅恢复。旧 Release 在同一本机 Sidecar 复验也通过，原始失败来自 `b72cdcfa` 的 Nightly Workspace。构建反馈检查通过模拟夹具及真实 Cargo 构建，临时缓存清理失败会返回失败状态并保留子日志。`7ab06e48` 的精确内容树通过 29,146 项 `model-full`，包含 21 组 CLI 和 6 组 Chromium。按原门禁完成快进推送，并确认远端 `master` 提交。[Server 恢复回执](../../data/canvas-master-20261221/server-snapshot-fixed-db/command.log) [完整验收](../../data/ca1/data/a/model-full/report.json) [推送回执](../../data/canvas-master-20261221/push.log)

### 2026-12-21 Galgame 试玩执行归属

Galgame Worker 持有试玩初始化、分支条件运算、循环状态和推进。Core 继续共享图与存档的数据结构，以及读取已保存图时使用的结构校验。推进直接提交新状态，删去原先计算后被丢弃的可选边列表，响应基于实际保存的状态计算一次。运行时使用仓储已校验的图版本，存档继续使用原数据合同。

候选 `3d20002a` 通过 12 项定向 Rust 检查。独立构建的 Release Worker 与 `1453f188` 的实际 Release Core 配套通过 105 项 CLI 检查，涵盖存档、分支推进、停用、重新启用和 WebGAL 导出。首跑缺少冻结源码的 AJV 依赖，复用已装前端依赖后重新验收通过。Worker 的动态依赖仅含系统 C、数学和 GCC 运行库。[定向检查](../../data/galgame-story-execution-20261221/tests.log) [Release CLI](../../data/galgame-story-execution-20261221/cli-r2/report.json)

同配置 Core Release 中，`liba4n_db.so` 从 30,709,720 减到 30,654,760 字节，原有三个试玩方法的符号全部移除。Galgame Worker 从 8,768,400 增到 8,776,144 字节。两份文件合计少 47,216 字节，实际安装器增量待测。[Release 字节对照](../../data/galgame-story-execution-20261221/release-bytes.log)

### 2026-12-21 ZIP 组件升级对照

独立候选 `b338c3d5` 将项目自管 ZIP 统一到 9.10.0 的单一 Deflate 后端，Windows 更新器继续使用上游自带的 ZIP 4。71 项定向测试通过，实际 Import Service 可读取旧版拒绝的 LZMA 归档，其他五个对照输入的结果与旧版一致。桌面 Host 和独立 Import 的 normal/build 节点分别增加 3 和 2，Release Import 从 3,239,992 增至 3,459,256 字节。该升级保留在独立快照，便于继续验证旧归档和更新器兼容性。[测试记录](../../data/zip-backend-boundary-20261221/tests.log) [格式和体积对照](../../data/zip-backend-boundary-20261221/verification.json)

### 2026-12-21 Galgame 图结构校验归属

候选 `21dd3cac` 把节点图结构校验迁入 `galgame-storage` 仓储。读取保存的图、手工保存和自动发布都调用同一套规则。Worker 构造新图时省去重复校验和整图复制，WebGAL 使用仓储已校验的图。导出仍检查 WebGAL 能表示的节点及操作。写入结果从 PostgreSQL 返回值解码，剧本、页面关系和图版本在同一事务提交。

34 项 Rust 检查和 114 项实际 Release CLI 通过，包含无效入口回滚已写入的剧本替换、发布故障后续跑、存档恢复和 WebGAL 导出。新版 Worker 与 `1453f188` 的 Release Core 配套运行。比较 `3d20002a` 的同配置产物，Core 共享库少 18,224 字节，Galgame Worker 少 9,728 字节。默认 Core 共享库的 Galgame 图校验和推进符号均已归零。[数据库回执](../../data/galgame-graph-storage-20261221/db-test/command.log) [Release CLI](../../data/galgame-graph-storage-20261221/cli/report.json) [Release 字节对照](../../data/galgame-graph-storage-20261221/release-bytes.log)

### 2026-12-21 漫画页面校验归属

候选 `9ed24257` 将分页、页纲、页内容解析和产物合并迁入现有 Manga Core。页面改编和分镜解析由选装的 `manga-storage` 仓储持有，阶段编辑、生成和仓储写入共用这些解析规则。Core 和归档导入继续校验作者保存的旧页面计划。旧计划与新分页共用一处节拍覆盖校验，借用节拍标识，避免复制整组标识。

81 项定向 Rust 检查通过，另有 1 项既有用例忽略。实际旧版 Core `a111a4a8` 上的 15 项 WebKit 检查通过。签名索引只替换漫画条目，安装器提供漫画及依赖共六份归档，启动五个选装进程。安装的 0.1.1 Worker 哈希与本次独立 Release 构建一致，其动态依赖为系统 C、数学及 GCC 运行库。[测试回执](../../data/manga-page-boundary-20261221/db-tests/command.log) [旧 Core 实装回执](../../data/manga-page-boundary-20261221/previous-core-install.json)

与 `21dd3cac` 的同配置 Core 比较，共享库从 30,636,536 减到 30,539,128 字节，七个漫画专用解析及校验符号归零，旧页面计划解析仍可用。独立 Manga Worker 较 `1453f188` 增 16,824 字节。三个文件以 `1453f188` 为共同基线合计少 155,752 字节，包括本节与 Galgame 两批的变化。Linux 安装器体积待按新源码复测。[Release 字节对照](../../data/manga-page-boundary-20261221/release-bytes.log)

用 `a111a4a8` 的 Core，在隔离的本机签名仓库分别安装 Manga 和 Galgame 0.1.0，再升级到本批独立构建的 0.1.1。两个场景各通过 16 项真实 WebKit 检查。Manga 更新仅下载 3,198,942 字节，Galgame 更新仅下载 3,143,734 字节。两次回滚均复用原已安装归档。更新前后创建的两份漫画原稿、两个 Galgame 试玩存档分别可读，Core 33 个文件的哈希和共用供应商进程 ID 均一致。[漫画更新回滚](../../data/manga-page-boundary-20261221/live-update-manga/verification.json) [Galgame 更新回滚](../../data/galgame-graph-storage-20261221/live-update-galgame/verification.json)

### 2026-12-21 Video Worker 工作流行投影边界

片段规划发布原先把锁定的 SeaORM `workflow_run::Model` 传入 Video Worker 业务校验。现在由 `a4n-db::workflow::locked_workflow_run_summary_by_id` 在数据库适配层完成行锁和领域投影，Worker 只接收 `a4n_domain::workflow::WorkflowRunSummary`。锁语义不变，业务层不再依赖具体 ORM 行类型。

当前工作区的 Video Worker 65 项单元和数据库回归串行通过，Orchestrator Video 过滤测试通过，`check-core-host-graph.sh`、能力边界、Worker 归属和 ORM 边界门禁通过。三个含 `#[cfg(test)]` 内联夹具的文件已加入检查器的测试例外清单，测试导入不再被误判为生产 ORM 依赖。Release 产物已按本批统一参数重建，`a4n-control` 为 110,189,008 字节，`a4n-video-record-worker` 为 23,643,344 字节。该数字用于本批同参数基线，不与历史安装器体积直接比较。

### 2026-12-21 Video Worker 当前片段 recipe 归属

视频提示词生成准备阶段原先在 Core 读取章节正文、校验当前共享片段规划、解析目标片段编号并提取执行 recipe。新增 `video.prompt.resolve_recipe` RPC 后，这些数据库读取和领域校验统一由 Video Worker 完成。Core 只接收已校验的 `ResolvedVideoSegmentRecipe`，继续处理帧、Chat、参考媒体和最终提示词之间的阶段差异，并负责通用模型任务生命周期。

该变化删去 Core 对共享片段 metadata 和参考图权限的重复解析入口，保留源码版本、项目权限、当前规划身份、recipe 约束和参考图准入的单一来源。Worker 65 项串行数据库回归、片段卡片 Orchestrator 测试通过，核心依赖图、能力边界、ORM 边界和 Worker 归属门禁通过。

视频提示词正文读取也已通过 `video.prompt.prepare_source` 归入 Worker。生成入口只接收 Worker 返回的章节领域记录和正文材料，Core 不再直接访问该生成路径的章节数据库查询。Worker 仍在同一入口检查项目编辑权限、章节归属和可写状态。

视频提示词独占 workflow 的 claim 也已改由 `video.prompt.begin_workflow` 交给 Worker 持久化。Core 保留通用生成任务的 session、进度、模型调用和终态生命周期，Video Worker 负责自身 workflow 的数据库状态与排他性。

### 2026-12-21 Video Worker 提示词读取与源载荷收敛

片段卡片生成前的已存提示词读取现在复用 `video.prompt.list_by_chapter`，Core 不再直接查询视频提示词、执行章节来源校验或保留对应的 facade/application 读取方法。权限、章节来源、计划源同步和摘要投影由 Video Worker 的一个 owner 入口完成。`video.prompt.prepare_source` 同时删除了未被 Core 使用的完整 `ChapterRecord` 返回字段，避免正文、摘要和分析在 RPC 载荷中重复传输。

Video Worker 65 项串行数据库回归、Orchestrator 片段卡片测试、核心依赖图、能力边界、Worker 归属、ORM 边界和 Worker 隔离门禁通过。

### 2026-12-21 Video Worker 拍摄剧本来源准备

共享片段规划的来源准备原先在 Core 读取当前拍摄剧本、确认视觉编排、处理场景级断点并计算过时镜头。新增 `video.prompt.prepare_segment_plan_source` 后，这些读取、版本匹配、回退进度和场景范围校验迁入 Video Worker。Core 只接收 `PreparedVideoSegmentPlanSource`，继续负责模型请求、流式事件和通用断点。由于新增 RPC，Video Worker 合同由 `video-record-v36` 升为 `video-record-v37`，旧 Worker 会在握手阶段被拒绝。

Worker 回归、片段规划恢复测试、片段卡片测试和编译门禁通过。Core 删除该路径的拍摄剧本数据库读取及投影代码，保留通用拍摄剧本能力供其他用户流程使用。

### 2026-12-22 Video Worker 导入提示词准入

章节视频导入原先由 Core 直接读取 `chapter_video_prompt` 并执行项目、章节、提示词类型、运行状态和正文指纹校验。现在 Runtime 将 `user_id` 保留到章节视频导入 port，Host 通过 `video.record.import_chapter` 调用 Video Worker。Worker 统一校验提示词并创建 `generated_video` 记录，Core 只负责文件探测、复制和后续媒体处理。该 RPC 使 Video Worker 合同升至 `video-record-v39`。

### 2026-12-22 删除无消费者的导入准备 RPC

导入事务迁移完成后，`video.prompt.prepare_import` 只剩 Video Worker 的 `video.record.import_chapter` 内部调用。它同时存在于 Host-facing `VideoPreparationPort`、Host RPC、Worker 路由和合同输入，造成一次没有业务价值的跨进程往返，并让同一条导入规则看起来有两个入口。现已删除这条 RPC、`PrepareImportedChapterVideoPromptInput`、Host 适配方法和 Worker 路由。

导入校验保留在 `a4n-video-record-worker/src/imports.rs`，由创建导入记录的 RPC 直接调用。项目和章节权限、提示词归属、类型、运行状态及正文指纹仍在写入 `generated_video` 之前校验。Core 中只供旧 facade 单测调用的字段校验 helper 及其测试一并删除，避免把已迁移规则继续留在 Core。公开章节导入入口仍是 `video.record.import_chapter`，其载荷没有变化。Worker 合同随后因 Assembly 导入入口收口升至 `video-record-v40`。

这一步减少的是调用链和重复规则，不会改变最终用户可见的导入能力。验证包括受影响 crate 编译、Assembly 导入的隔离 PostgreSQL 回归、全仓格式检查、差异空白检查，以及确认旧操作名、Host 合同类型和测试 helper 不再存在。[Assembly 导入回归](../../data/video-worker-assembly-import-v40-20261222/database.json)

同一轮检查还发现 Core 的 `video/source.rs` 只服务于测试夹具，却未标记为测试模块。现已将来源查询和 `ProjectChapterVideoSource` 限定在 `cfg(test)`，生产 Orchestrator 不再编译这段无消费者的数据库读取代码。

Assembly 插入视频导入沿用了同一因果边界。原流程先通过 `video.assembly.prepare_insert` 在 Worker 做位置校验，再回到 Core 创建 `generated_video` 记录。现在 `video.record.import_assembly_insert` 在 Worker 内完成位置校验、metadata 编排和记录创建，Host 只转发文件事实，Core 不再持有这段写入逻辑。

视频裁剪也已收口到 Video Worker。Worker 通过 `video.record.prepare_trim` 读取源记录、检查编辑权限、时间范围、源文件规格和目标工作流，再通过 `video.record.create_trimmed` 按源记录重新校验并创建裁剪记录。Runtime 继续执行 FFmpeg、文件清理、缩略图和完成状态提交。合同升至 `video-record-v41`，Core 不再编译裁剪规则和 `generated_video` 裁剪写入。

Assembly 导入和裁剪的隔离 PostgreSQL 回归分别验证了 Worker 实际写入记录。[裁剪回归](../../data/video-worker-trim-v41-20261222/database.json)

v42 试验把 Canvas 视频导入也交给了 Video Worker。该批的数据库单测直接启动了 Video Worker，未覆盖 Canvas 的独立安装闭包。[Canvas 导入单测](../../data/video-worker-canvas-import-v42-20261222/database.json)

### 2026-12-22 只装 Canvas 时的视频导入和裁剪

用 v42 Control 和只选 Canvas 的运行闭包复现 `TrimVideoNode` 缺少 Video Worker。Canvas 的视频导入也走同一个未安装的 Worker。Canvas Worker 现在接收导入事实和用户身份，在已有画布事务内校验项目编辑权限、生命周期与独立画布归属，再创建视频记录。通用裁剪由两种能力共用的 Artifact Media Worker 执行记录校验与写入，并复用原有的媒体编辑权限检查。Runtime 负责文件探测、复制、FFmpeg 和完成状态提交。

Canvas 与 Video 的安装依赖保持独立。三个 Worker 的合同分别升至 `canvas-records-v12`、`video-record-v43` 和 `artifact-media-v3`。完整创作验收还在停用 Video 后实际导入一条 Canvas 视频并核对播放文件哈希。[v42 独立安装复现](../../data/v42-review.nfOV6C/repro-db/database.json)

完整门禁复现了另一条状态同步缺口。Video Worker 认领提示词工作流时已在同一事务绑定任务与 workflow，Host 里的生成会话仍持有旧身份和持久化版本，发布进度时拒绝写入，任务因此无法进入终态。Host 现在沿用已有的会话刷新入口，在认领后重新读取已绑定的快照和版本，之后发布首条业务进度并执行模型步骤。[原始断点失败](../../data/v43/data/acceptance/model-full/creation/checkpoints.log)

### 2026-12-22 v42 Release 字节测量

按同一 Release 参数重建当前工作树的 `a4n-control` 和 Video Worker 后，Core 控制程序从 110,189,008 字节降到 95,907,616 字节，减少 14,281,392 字节，降幅 12.96%。Video Worker 从 23,643,344 字节降到 21,464,240 字节，减少 2,179,104 字节，两个程序合计减少 16,460,496 字节，降幅 12.30%。共享 `liba4n_db.so` 当前为 78,029,048 字节。[Release 字节回执](../../data/release-video-v42-20261222/release-bytes.json)

能力发布回归的 7 项测试和包体统计测试通过，覆盖 Core manifest、单包 manifest、能力索引、签名校验和离线归档闭包。默认优化级别构建的 Linux x86_64 Native Core 临时签名安装器为 47,150,372 字节（DEB）和 47,487,209 字节（RPM）。这批 `a4n-tauri` 为 111,443,112 字节，不能直接与第 11 节使用 `opt-level=z` 的 67,402,368 字节样本比较。

此前 Linux x86_64 发布流水线单独为 Tauri 设置 `opt-level=z`，本地从同一个打包入口构建时会走 Cargo 的默认 `opt-level=3`。现在该目标的打包入口统一设置桌面程序的体积优化默认值。调用者仍可显式指定优化级别做对照，Core Worker 和可选组件由原发布构建组独立构建。

当前 Native 桌面程序通过 `a4n-host-assembly` 和 `a4n-control` 链接 Runtime、Orchestrator 与数据库实现，安装器另外交付基础 Worker 所用的 `liba4n_db.so`。后续减少这一重复成本时，须核对桌面仍调用的业务路径、共享库内部必须保留的数据库事务，以及同批完整离线安装器的净字节变化。

## 12. 实施优先级

按风险和收益排序：

1. 先切断 Server/Tauri 的全量 Worker 启动和 Host 的全量 Client 构造，验证逐 Worker 归属。
2. 修正安装状态语义并建立能力包 manifest，不改变业务处理。
3. 实现预编译能力包的下载、校验、安装锁和恢复。
4. 让 Tauri/Server bundle 按选定能力打包，立即减少最终用户包体。
5. 拆分 Host 的具体 provider 编译依赖和前端能力模块。
6. 最后接入能力包独立更新、回滚和离线组合归档。

第一阶段不应同时重写所有 Worker、命令合同和前端页面。现有 package lifecycle、工作排空、进程健康检查和 HTTP/RPC 合同应保留，并逐步接入真实安装状态和包仓库。

## 13. 可达到的最小边界和取舍

完成这份计划后，可以把当前由错误组合方式产生的冗余降到最低，但不能承诺绝对最小。原因是每条独立进程边界都会带来一部分不可共享成本：

- 每个独立 ELF 都需要自己的启动代码、动态链接、协议边界和部分通用运行时。
- 独立升级要求不同包之间不能随意共享不稳定的 Rust ABI。
- 独立故障恢复要求一个进程崩溃时不拖垮其他进程。
- 同一 provider 被多个能力使用时，至少需要一份经过校验的 provider 包和一份运行进程。

在保留这些约束的情况下，优化目标应定义为四个可测量的“最小”：

1. **用户交付最小**：core-only 只包含核心闭包；可选包只包含自己的依赖闭包。
2. **核心编译最小**：Core Host 的 crate graph 不包含可选 Package Runtime、provider implementation 和 Worker Client。
3. **运行时启动最小**：只为安装锁中 enabled 的包启动 Worker/Service，shared provider 只启动一份。
4. **维护重复最小**：包归属、进程归属、命令准入、任务 owner 和资源清单都从同一 manifest 生成。

“优雅”在这里有一个具体含义：一个变化只需要修改它的 owner manifest、owner 进程和对应合同；不需要同时编辑 package policy、Service 映射、Worker 启动列表、Host assembly 字段和前端硬编码列表。若一个新能力仍需要改五处静态映射，重构没有完成。

以下成本不能通过继续增加抽象层消除：

- 30 个 Worker 的独立进程开销。
- Tauri/WebView、系统 TLS 和平台运行库。
- 能力包的签名、哈希、迁移和恢复检查。
- 跨进程 RPC 的序列化和健康检查。

完整离线包仍可在保持能力和进程边界的前提下减少重复链接和归档冗余。第 11 节的解包清单将这类收益与删减交付内容的变化分开记录。调整共享运行库时，还须实测可选包能否用现有 Core 的库独立发布。压缩参数变化同时记录解包载荷和所需内存。

这也是本问题背后更关键的选择：**优化目标是“保持现有分布式约束下的最小实现”，还是“为了更小的包改变进程独立性和升级边界”？** 两者不能同时无限最大化。当前计划选择前者，并要求用 core-only、选定能力集合和 full-offline 三组真实产物验证剩余成本，而不是用抽象层数量或源码行数判断优雅程度。
