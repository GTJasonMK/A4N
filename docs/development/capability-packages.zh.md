# 能力包索引、归档与安装入口

本页面向维护发布流水线的开发者。最终用户通过设置页的“功能包”入口安装预编译归档，不需要这些命令或源码。整体重构的完成条件和剩余缺口见[设计计划](../design/end-user-capability-packaging-refactor.zh.md)。

桌面、便携部署和前端构建默认使用 `core`。开发预装完整服务集合时显式传入 `--package-set full`。

默认桌面安装器使用 Native Host。需要同时交付本机 HTTP Host 和 CLI 时，构建者显式传入 `--with-local-server`。`scripts/deploy.sh` 的便携桌面归档继续携带 CLI 和本机 HTTP 程序。

Native 支持用现有的三项 `A4N_BOOTSTRAP_ADMIN_*` 配置初始化空库首位管理员，使用和 Web Host 相同的初始化流程。

`--no-build-sidecars` 直接使用已准备的 `target/tauri-sidecars`。这保留同次构建的组件与共享运行库，避免从后来编译 Host 的 Cargo 目录重新取到同名库。便携归档的 Release 构建将 Host 工具和动态链接组件分别作为一次 Cargo 构建，组件使用同一个依赖解析结果。

Linux 桌面 Release 将迁移器和 Worker 放在同一次构建中，共用 `liba4n_db.so`。桌面、便携和云部署都按 Core 清单把基础 Service 与可选 Service 分开构建。Import Service 单独使用外部 ZIP 解码特性。发布迁移元数据时直接执行 `target/tauri-sidecars` 中的同批迁移器。Linux 的 `.deb` 与 `.rpm` 检查会验证解包程序的实际共享库路径及符号，选装归档继续记录并校验所依赖的 Core 库指纹。

便携包使用 `scripts/deploy.sh --offline-capabilities release-assets`，在 Core 发布清单同目录附带 `capabilities/`，输出 `-offline.tar.gz`。原生安装器使用 `scripts/dev/build-tauri-bundle.sh --offline-capabilities release-assets`。Linux 将能力目录放在 `usr/lib/A4N/capabilities`，Windows 放在 A4N 程序同目录，macOS 放在 `A4N.app/Contents/Resources` 内。

先构建一次 Core，再用 `scripts/dev/build-tauri-bundle.sh --bundle-only --offline-capabilities release-assets` 生成离线安装器。`--bundle-only` 复用当前目标与配置下已经构建的桌面程序及组件，换一个选装集合时只重新封装。

Linux 重复封装会重置桌面程序中的 Tauri 格式标记。安装器验收会核对 `.deb` 和 `.rpm` 中的标记，自动更新器据此选择对应格式。

Linux Core RPM 使用 XZ 6，正式发布的完整离线 RPM 使用 XZ 9。Debian 安装器在发布流程中重压缩为 XZ 9，再签署最终 `.deb` 文件。

两种打包入口均可加 `--offline-package-set video`，也接受逗号分隔的能力 ID。打包器保留索引及其签名，按 catalog 复制指定能力及依赖。省略参数时附带索引中的完整集合。Host 从签名索引核对所选归属，归档缺失或依赖未选齐会报错。用户在设置页选择已附带的能力进行安装。显式配置 `A4N_CAPABILITY_REGISTRY_URL` 时优先使用配置的索引。离线索引同样校验有效期。

## 发布归档

在线索引中的一个归档只归属一个 package ID。共享 provider 单独发布，安装器按 catalog 的依赖顺序安装，已安装且版本相同的依赖不再下载。归档目录只放对应 owner 的文件；manifest 生成器负责登记文件和哈希，不会替发布者删除错误放入目录的其他能力文件。

`release_capabilities.py seal` 使用 Python 3.14 的 Zstandard ZIP。归档继续使用 ZIP 容器，由 Host 现有解包器读取。发布签名和文件哈希以最终归档字节生成。

构建使用外层压缩的 Linux 离线安装器时，可在 `seal` 增加 `--store-for-installer`，将结果写入独立目录，再传给 `--offline-capabilities`。外层统一压缩的下载体积更小，安装器解包后的本地归档会占用更多磁盘。在线发布继续使用默认的 Zstandard 归档。

桌面发布流程对每个平台构建一次 Core，并发布独立的 `-offline.deb`、`-offline.rpm`、`-offline.msi` 或 `-offline.dmg`。三平台共用一次生成的前端模块。Windows 和 macOS 的完整离线安装器复用对应平台的在线签名 ZIP。用户打开应用后在设置页选装，Windows 仍使用系统 WebView2。发布检查解包核对全部归档、签名索引及实际交付的 Core 共享库哈希。

`latest.json` 指向签名的 Core MSI、macOS `.app.tar.gz`、DEB 和 RPM。所有平台都核验签名中绑定的版本。完整离线安装器单独签名供用户手动下载。

归档清单和索引使用 schema v2。`stage` 从每个程序及其共享 Rust 库读取实际链接依赖，记录该包需要的库名和 SHA-256。发布流程使用安装器完成签名后的配套文件，Linux 还在签署能力包前核对实际符号解析。纯前端包和未链接这些运行库的程序使用空清单。离线打包和在线安装校验所选包及依赖的运行库指纹，已安装的依赖以清单哈希确认身份。启用和回滚时会再次核对当前 Core。使用旧版清单的能力包须换成配套的 v2 归档。

先为能力包构建独立前端模块。模块只打包该 package-set 中由 catalog 声明且有独立路由的页面，React、ReactDOM 和 JSX 运行时复用核心前端暴露的同一实例：

```bash
node scripts/dev/build-capability-frontend-modules.mjs \
  --package-set video \
  --output target/capability-bundles/video
```

例如为已经准备好的 Video 程序目录生成 manifest：

```bash
ruby scripts/release_manifest.rb bundle-manifest \
  --package-root target/capability-bundles/video \
  --package-set video --capability-only --owned-package video \
  --require-frontend-modules \
  --required-core-libraries target/capability-payloads/video/required-core-libraries.json \
  --version 1.0.0 \
  --output target/capability-bundles/video/package-manifest.json
```

构建器和 Host 都读取 catalog 的 `frontend_modules` 声明，包括源码入口、导出名和路由；构建结果为单个 `module.js`，CSS 内联，React、ReactDOM 和 JSX runtime 使用 Core 前端实例。manifest 只登记该 package owner 的模块文件。catalog 中尚未声明为独立路由模块的设置页能力不会由这条构建命令生成。

每个 provider 目录同样生成自己的单 owner manifest。`--capability-only` 排除核心闭包的归属，`--owned-package` 进一步限定本归档的归属。核心 Platform、NovelManagement 和 Export 由核心应用 updater 更新，在线能力安装入口拒绝覆盖它们。

先使用受信任发布密钥签署 `package-manifest.json`，将原始 Minisign 签名保存为 `package-manifest.json.sig`，再创建包含 manifest、签名和程序文件的 ZIP。最后签署 ZIP，签名文件为 ZIP 路径追加 `.sig`。签名必须采用 Minisign 的预哈希格式；Host 使用固定公钥验证 manifest、索引及归档，没有运行时替换信任根的环境开关。

发布回执是 JSON 数组，路径可相对于回执文件：

```json
[
  {
    "manifest": "video/package-manifest.json",
    "archive": "video.zip",
    "url": "https://packages.example.invalid/1.0.0/linux/video.zip"
  }
]
```

完整回执还须列出该能力所需的其他可选用户包和 provider 归档。核心闭包中的依赖由核心应用提供。生成索引：

```bash
ruby scripts/release_manifest.rb capability-index \
  --manifest target/capability-bundles/receipts.json \
  --version 0.1.0 --target x86_64-unknown-linux-gnu \
  --expires-at 1800000000 \
  --output target/capability-bundles/index.json
```

`--version` 是可使用该索引的核心版本，每个归档的独立版本从其 manifest 读取。`--expires-at` 使用 UTC Unix 秒，必须晚于生成时间。生成器从 catalog 写入依赖，从实际归档计算 SHA-256，并读取归档签名；重复 owner、缺失依赖、凭据 URL 和缺失签名会失败。生成器不代替签名校验，也不负责校验 ZIP 内程序的平台。

官方 Core 从仓库的 `a4n-capability-registry` 分支读取 `v<Core>/capabilities-<target>.signed.json`。快照的 `index` 字符串保留索引的原始 UTF-8 字节，`signature` 保存原 Minisign 签名。Core 一次下载并核验这两个字段，归档继续从签名索引给出的 GitHub Release 地址下载。

托管自有索引时可配置 `A4N_CAPABILITY_REGISTRY_URL`。以 `.signed.json` 结尾的地址提供签名快照，其余地址提供索引，签名文件位于同路径追加 `.sig` 的地址。离线安装器继续附带索引和签名文件。索引和归档要求 HTTPS，本机隔离验证允许 loopback IP 的 HTTP。下载仅允许 GitHub Release URL 跳转一次到 `release-assets.githubusercontent.com`。索引 URL 拒绝内嵌凭据和 fragment。

发布报告 `delivery-sizes-<target>.json` 记录 Core 安装器文件及每个标准能力集合需要下载的 ZIP 总量。同一套 ZIP 供不同安装器和集合复用。`full_offline_installers` 记录各平台完整离线安装器的实测字节和 SHA-256，另有文件清单和解包字节。比较基线取最近带这类报告的同平台历史稳定发布。超过允许增量时，使用发布工作流的 `size_regression_reason` 记录原因。

Linux 发布将 Tauri 的 Debian 控制和数据 tar 改用 XZ 9 压缩。完整离线使用 `bash scripts/dev/recompress-deb.sh --full-offline <Tauri .deb> <输出 .deb>`，将数据成员的字典增至 128 MiB，使 XZ 能复用相隔较远的归档内容。解压该成员约需 129 MiB 内存。Core 使用同一脚本的两个路径参数，采用 64 MiB 字典。发布时用 Tauri CLI 的 `signer sign --app-version <版本> <输出 .deb>` 签署重压缩后的文件，再检查安装器布局。

Linux RPM 使用 `python scripts/dev/recompress-rpm.py <Tauri .rpm> <输出 .rpm>` 以单个 XZ 块压缩相同的 CPIO 负载。Core 使用 64 MiB 字典。完整离线传入 `--full-offline`，使用 96 MiB 字典，以满足 RPM 默认的 100 MiB 解码内存上限。脚本更新 RPM 的头部和负载摘要，保留文件、权限和安装脚本。发布使用 `rpm --checksig` 核对摘要，以 `rpm2cpio` 验证解码，再用 Tauri CLI 签署最终 RPM 文件。

## 更新单个在线能力包

以现有签名索引为基线。桌面和便携发行的可选 Worker、Service 随各自程序静态链接 Rust 依赖。由能力目录筛出的基础进程继续使用同批 Core 的共享库。独立构建时，暂存目录只放入该能力归属的发行程序和专用运行文件。`stage --owned-package` 从实际二进制读取链接依赖，再生成包清单。

更新前核对 Core 版本、Worker 或 Service 协议以及数据库迁移要求。旧签名归档中已声明的共享库指纹仍会校验，历史归档回滚时也使用原指纹。云端增量部署通过部署清单更新整机产物，沿用该部署版本配套的共享运行库。

```bash
target=x86_64-unknown-linux-gnu
repo=a4n/project
core_tag=v0.1.0
update_tag=capability-v0.1.0-video-0.1.1-linux
expires_at="$(( $(date +%s) + 86400 ))"
cargo build --locked --release --target "$target" --config 'profile.release.opt-level="z"' \
  -p a4n-video-record-worker
mkdir -p target/video-update-input
cp "${CARGO_TARGET_DIR:-target}/$target/release/a4n-video-record-worker" \
  "target/video-update-input/a4n-video-record-worker-$target"
curl --fail --silent --show-error \
  "https://raw.githubusercontent.com/$repo/refs/heads/a4n-capability-registry/$core_tag/capabilities-$target.signed.json" \
  --output target/video-base.signed.json
python3.14 scripts/release_capabilities.py --target "$target" --package-set video \
  stage --owned-package video --binaries-dir target/video-update-input \
  --output target/video-update-payload
python3.14 scripts/release_capabilities.py --target "$target" --package-set video \
  seal --owned-package video --package-version 0.1.1 \
  --base-index target/video-base.signed.json \
  --payloads target/video-update-payload --modules target/capability-modules \
  --output target/video-update-assets --expires-at "$expires_at" \
  --base-url "https://github.com/$repo/releases/download/$update_tag"
```

`seal` 验证基线签名、Core 版本、目标、协议、能力依赖和库指纹。更新归档以 SHA-256 命名，索引只替换该 owner 的条目。输出包含一个 ZIP、一份 ZIP 签名、新索引及其签名。维护者把四份文件装入同名 capability prerelease 草稿，再运行 Capability Registry 工作流。

```bash
gh release create "$update_tag" --repo "$repo" --draft --prerelease --latest=false \
  --title "Video 0.1.1" --notes "Video capability update for Core $core_tag" \
  target/video-update-assets/*
gh workflow run capability-registry.yml --repo "$repo" \
  -f core_tag="$core_tag" -f update_tag="$update_tag" -f target="$target"
```

工作流按 Core tag 的公钥和目录复核候选索引、归档与内部清单。验证通过后公开能力归档，再一次提交推进该 Core 和平台的快照。归档公开后若 Git 推送中断，旧快照仍然可读，重跑同一工作流即可接续。同一个 GitHub Release 的初始三平台快照由 Core 发布事件触发，也可在工作流中只填 `core_tag` 初始化。能力 prerelease 与 Core 安装器使用各自的发布标签，`latest` 继续由桌面发布管理。进程启动时复核 Worker 和 Service 的能力合同。

## 安装和恢复

管理员可在设置页点击“获取功能包”，再选择安装或更新。卡片显示下载进度，并支持取消及继续下载。更新、回滚和移除须先停用能力；移除会保留项目和创作内容。

停用 Canvas 会关闭新的整图运行、单节点运行和续跑。已开始的工作流可以继续保存节点结果，停用操作等待它结束。若 Host 在此期间中断，重启会接续停用操作。重新启用 Canvas 后，可从已有检查点续跑。

更新后的首次启用若无法启动进程或通过健康检查，Host 会清理该能力本次启动的进程，并在同一事务记录启用失败和待回滚操作。恢复流程重新应用旧锁并保留停用状态，管理员可以随后启用恢复的版本。

对应的 CLI 入口：

```bash
a4n package available --refresh
a4n package install video --version 1.0.0 --operation-id video-install-1 --yes
a4n package download-progress video-install-1
a4n package cancel-download video-install-1 --yes
a4n package install video --version 1.0.0 --operation-id video-install-1 --resume --yes
```

重试相同下载应复用 operation ID。第一次下载即绑定来源 URL、哈希和签名，不允许将同一未完成操作改绑到其他来源。归档下载和解包结果保存在工作树对应的 Runtime 临时目录，不写入用户项目。取消标记只能通过显式继续下载清除。

实际安装事实保存在数据目录下的 `packages/installed-packages.json`。核心自带条目使用 `builtin`，可选程序使用 `bundles/` 中的相对目录。回滚沿对应归属的版本记录执行，保留其他包后来发生的变更。移除能力时同步安装锁及备份，回收其已无用户包或回滚版本引用的程序及运行库。

启动时，Server、Tauri 和 Runtime 根据安装锁选择进程，并从已安装目录解析签名和哈希通过的二进制；内置程序继续由核心发布清单校验。PackageStore 的文件锁覆盖恢复、安装、移除和回滚，避免并发读取清理正在安装的 staging。

旧版 `vector-provider` 和 `embedding-provider` 的签名仍绑定旧归属。升级恢复安装锁时撤销这两个 owner 及仍依赖其文件或闭包的条目。独立安装的 RAG、已有模型配置、模型缓存和创作数据继续保留。管理员可从功能包页安装新的 Embedding 包。恢复流程根据操作记录与安装锁补写回滚终态。

## 基础保存与可选索引验收

`vector-rag` 负责存储和检索向量，可单独安装并接收客户端提供的向量。托管端需要从文本生成向量时，可在设置的功能包页选择 `embedding-api` 或 `embedding-local`，再选择匹配的默认模型。API Embedding 使用独立 HTTP 服务。本地 Embedding 包提供 FastEmbed、ONNX Runtime 和模型管理，模型文件按选用模型下载。

使用本机向量库时，在功能包页先安装并启用 `qdrant-local`，再启用 `vector-rag`。RAG 启动时校验 Qdrant 执行文件，分配本机端口并生成进程凭据。安装包内含官方程序和许可证。Linux 发布流程先验证上游归档哈希，再剥离非运行必需符号并对交付产物签名。停用 RAG 会停止 Qdrant，移除本机 Qdrant 包会回收程序并保留数据目录中的 `qdrant/storage` 和 `qdrant/snapshots`。已有外部向量库的部署用 `A4N_QDRANT_URL` 指定存储地址，只安装 `vector-rag` 即可。切换存储地址后可从项目原文重建索引。

未启用 RAG，或默认模型对应的 Embedding 包不可用时，正文与本地后处理可完成，章节索引保持 pending。清理计划和同步断点保存在数据库中。重新启用能力后可显式同步项目。向量写入成功且章节版本仍匹配时才确认索引完成。

使用已经构建的 debug 程序执行隔离验收，Rust 构建和测试仍须遵守工作树的构建锁约定：

```bash
python3 scripts/tests/run_with_test_database.py \
  --report-dir data/core-package-db --timeout 600 -- \
  python3 scripts/tests/run_core_package_cli_e2e.py \
  --binaries-dir target/debug --report-dir data/core-package-cli
```

增加 `--with-vector` 可验证 RAG 运行、API Embedding 启停、待处理索引补齐、实际检索和客户端向量上传。该模式要求 `vector-rag,embedding-api` 闭包程序及仓库指定的 Qdrant 版本。测试使用隔离数据库、独立 Qdrant 和本机 Mock Embedding，安装目录没有 ONNX。对 Release 程序添加 `--runtime-dir`，传入同次构建的共享库目录。

`--with-prompts` 可单独使用，也可与 `--with-vector` 一起使用。它验证独立 Prompt Service 和 LLM 网关的定义、预览、项目覆盖、资料绑定、试运行和请求历史。预装模式追加 `ai-workflow` 的程序和模板。启用 `--offline-capabilities` 时，从 Core 安装与 Host 测试公钥匹配的签名文字包。模型请求均调用本机 Mock。

给 `--with-galgame` 加上 `--galgame-publication-faults` 可验证剧本发布的事务和续跑。测试在临时 PostgreSQL 容器中分别拒绝完成断点和提交后的进度事件，核对剧本、场景和节点图的实际记录，以及续跑新增的模型调用数。此入口自 `galgame-record-v5` 起可用，需要合同匹配的 Host 和 Worker。

`--galgame-request-previews` 核对改编前和剧本生成后的请求预览、缺失前序阶段时的错误和素材阶段的空预览。测试将视觉规划预览的模型消息、输出合同及温度与 Mock 实际收到的请求对照，并核对预览期间没有新增模型请求或改变断点。预览入口从 `galgame-record-v6` 开始使用 Worker 准备请求，需要配套 Host。

为 `--with-vector` 传入 `--offline-capabilities` 时，夹具从 Core 启动，再从指定目录安装三种签名能力包。参与验收的 Host 必须信任该索引的发布公钥。测试验证 RAG 单独运行和预计算向量写入、API Embedding 独立启停、本地模型列表及移除后正文保留。

加入 `--managed-qdrant` 会改用同一索引中的 `qdrant-local`，验证缺包时 Core 仍可用、同一时刻仅有一个 Qdrant、RAG 与 Qdrant 进程故障恢复、停用和重新启用后仍可检索，以及移除后索引数据保留。托管模式下 `a4n local start` 只启动 Host，按功能包状态启动 Qdrant 的职责归 RAG。

Sidecar Host 不加载本地模板引擎，提示词元数据通过 `prompt-render-v15` 合同按名称查询。安装后的 prompts 目录按 Prompt Service 的 owner 解析并校验，只有该服务接收模板目录环境变量。Core、纯 Vector 和独立原始图像能力的 Tauri/portable 资源清单排除 prompts；Full/Minimal 开发 profile 保留显式进程内引擎。

包合同 v3 新增用户能力 `image-generation`。发布流水线选择 `ai-workflow` 时只交付 Prompt/LLM，选择 `image-generation` 时交付 Image Service；漫画、视频、Galgame、Canvas 依赖后者。前端已知包 ID 由 Rust 合同生成，不再手工复制字符串清单。原始图片请求直接携带最终提示词；需要角色、场景等上游模板或 LLM 构造提示词的流程，继续依赖对应文字能力。

原通用 `image_generation_request` 模板及其执行入口已移除，默认模板原本只转发 `{{ prompt }}`。新的执行和预览不再二次渲染或标记该模板，其自定义内容不再影响后续图片请求；历史生成结果和已保存的自定义记录不删除。升级须配套新的核心、包清单和 Prompt Service v15，旧安装锁未声明的图像能力不能冒充已安装。生产签名更新和旧安装状态迁移仍须按完整交付链验收。

本地 `data/image-capability-20261123/verification.json` 记录此批验证：281 项 Rust、12 项前端、1440/390 像素浏览器、7 项 Agent 与 22 项 Director CLI，以及五项打包回归通过。独立文字和原始图像安装集合均完成两轮任务和中间的停用、再启用；后者没有 Prompt/LLM 程序、模板目录或 ONNX。初始隐藏依赖的失败证据保留，最终当前源码与 40 个独立程序哈希绑定。该结果仍使用开发预装锁和 Mock，不证明生产升级、跨平台安装或完整包体积收益。

## 当前限制

Sidecar 模式的 Service 配置初始全部禁用，启用包时才配置地址、凭据和程序。ServiceManager 支持运行中重新配置停止的服务。停止成功后禁用对应配置；仍有其他启用包引用的 provider 会保留。长期持有的九类 provider 访问端口在每次调用前解析当前地址和凭据，不再持有启动时 Client；实际 HTTP Client 延迟创建，连接池继续复用。运行中的服务必须先停止才能替换配置，旧请求保留自己的不可变连接快照。外发权限与实际使用的连接快照绑定，地址切换不会把本地专用请求或 provider secret 转发到远端。

基础 Worker 由 Server 或 Native 的启动流程持有，可选 Worker 由 Host 的 `PackageWorkerRegistry` 唯一持有。包生命周期使用同一个 `PackageProcesses` 依赖集合控制 Service 和 Worker；可选 Worker 在健康检查通过后注册 RPC Client，停用排空后撤销注册并停止进程。Agent 回调凭据随进程轮换，退出保存期间保留，停止成功后撤销。启动恢复复用同一个功能包生命周期推进函数，不另存一份业务启停状态。

Host 按依赖顺序逐包启动。可选包启动失败时，通过既有生命周期记录关闭该包准入、保存具体错误并报告不健康；依赖它的包也关闭准入，其他包继续启动。所有失败包状态确定后再计算共享进程的保留集合，避免留下已无消费者的服务。系统发起的失败记录没有用户 ID，用户操作继续保留实际请求者。必装包失败、数据库无法记录失败或进程无法安全清理时，Host 仍明确中止启动。

`initialize_runtime` 只完成核心同步初始化。Control 绑定 HTTP、Native 注册回调并保存 AppState 后，必须执行一次 `complete_host_startup`，由 Host 监督其错误；该入口自身避免重复恢复。可选包在监听前持久化为 enabling，后台复用 enable 生命周期按依赖顺序恢复，未完成的安装、更新、停用操作不会被覆盖。恢复结束前 Agent 不领取任务，Core 的登录、正文保存及包状态读取保持可用。Control 的 HTTP 服务与恢复任务共同退出，致命恢复错误不能只写日志继续宣称启动成功。

本地 `data/host-startup-20261123/verification.json` 记录 32 项 Rust、64 项 Python、16 项 Core CLI、两组各 6 项 Agent 领域 CLI 及默认 Host 编译结果。40 程序组合和包含全部 44 程序的 full 组合均使用独立进程，验证 Image 初始化故障期间 Core 可用、失败记录与依赖隔离、原地修复、完整重启、初始化中途退出清理及断点恢复。所有数据与 Mock 请求均隔离，包锁为预装开发夹具；本批没有重跑浏览器，不代表生产签名安装或最终 Release 字节已验收。

启动隔离验收使用 `python3 scripts/tests/run_creation_e2e.py --stage inspiration --startup-isolation --browser-feature-flows`。它注入两个可选 Worker 的退出码 71，检查核心健康、登录、包管理、失败记录和写入准入，再通过正常启用操作修复，并核对 Control 进程未被替换。这仍是预装开发夹具，不证明生产签名交付已完成。

可选 Worker 的直接 Host 命令及用户包归属声明在 `worker-catalog.json.host_commands`，准入同时核对 Host 状态和当前 Worker 注册。排空期间保留读取和取消访问，停止 Worker 后关闭依赖它的命令；Core 处理的读取和维护继续可用。SourceSnapshot 命令明确属于 LineageView，不再通过 chapter 域推导。

`video-record-worker` 由 Video 交付。Canvas 通过 `video-provider` 使用视频模型，通过 Platform 的 `artifact-media-worker` 访问视频记录和参考图。Galgame 通过 `media-runtime` 导入音频，其安装闭包省去视频模型 Service。`--browser-feature-flows` 导入 Canvas 视频并停用 Video，检查导演 Worker 退出、媒体 Worker 继续服务及播放字节一致，随后重新启用 Video。

生命周期完成操作在取得包状态锁后再次检查终态，已完成的并发重试返回同一份结果；尚未完成的操作仍执行版本检查。确定性数据库用例先将两个推进者都阻塞在状态锁上，已复现旧实现的版本冲突，再验证修复后只更新一次状态。升级需应用 `package_system_operations` 迁移，保留已有用户操作并允许系统操作的请求者为空；存在系统记录时，降级迁移明确失败，不删除记录或伪造用户。

本批次最终回执为本地 `data/optional-start-isolation-final-v3-20261123/verification.json`，实际校验成功，验收时源码和当前工作区一致，绑定 35 个程序哈希。267 项 Rust 定向测试、32 项 Python 测试、39 项 Agent HTTP 检查、供应商/灵感/Agent CLI 及三个浏览器场景通过，覆盖两个 Worker 同时失败后的原地修复、共享视频 Worker 的真实播放和生命周期并发完成。旧版本的 Core 退出、共享播放失败、并发完成失败和中间构建失败均保留。测试只使用隔离 PostgreSQL 与 Mock 模型，自有进程和容器已清理；不代表生产签名、Release 体积或跨平台交付已完成。

随后删除 Host assembly 的 2025 行 `UnavailablePort` 占位实现，连同初始化检查与测试净减少 2007 行。缺失必装应用端口时直接拒绝 Host 初始化，可选进程是否可用继续由实时注册表表达。当前回执为 `data/host-port-assembly-20261123/verification.json`：8 项隔离媒体/装配、18 项 Server 和 4 项 Native 进程测试，以及默认 Control/Tauri 编译和边界门禁通过。这个小批次没有重跑此前的完整浏览器链，回执记录了相对前一冻结版本仅两个编译输入变化。

交付资源闭包已按实际能力选择修正：`core`、`novel`、`media` 等不含 `embedding` Service 的闭包跳过 ONNX，`vector-rag` 和 `full` 仍复制并校验 ONNX。`release_manifest.rb` 和 `a4n-service-manager` 只根据实际 `embedding` Service 决定运行库是否必需；Core manifest 的 runtime 文件只保留共享 Rust/数据库运行库。Tauri、deploy 和 prepare 脚本共用同一包集合判断，避免编译图已切开但发布层仍携带 ONNX。

Linux Release 运行库交付现在通过 `copy_release_runtime_library` 统一处理。发布机须具备支持目标 ELF 格式的 `objcopy`；复制后、生成文件哈希和签名前移除 `.rustc` 编译器元数据和调试段，链接目录及 Rust 工具链里的原库保持不变。其他目标目前按原字节复制。Tauri 的共享标准库按实际文件展开通配符，未找到标准库直接报错，禁止生成缺库但显示成功的发布物。

基础和可选 Worker 启动时都通过 `a4n-worker-runtime` 配置共享库搜索路径，包含程序所在包及 Host 的运行库目录，并保留显式的父环境路径；Sidecar 复用目录规则。共享库存在不等于系统加载器能发现它，Release 验证必须使用安装目录内的实际动态链接程序，不能以 debug 程序代替。当前 Linux Release 服务套件体积基线见[重构计划的测量章节](../design/end-user-capability-packaging-refactor.zh.md#11-体积收益边界和测量方式)；桌面完整包、生产签名和其他平台仍须单独验收。

本地 `data/release-size-20261124/verification.json` 已完成当前源码和 44 个 Release 程序的绑定。14 项 Rust 加载测试、4 项复制测试、5 项打包回归、6 项架构与发布清单门禁、Tauri 编译、独立文字和图像的停用再启用、7 项 Agent 与 22 项 Director CLI 检查通过。Full 服务套件的文件字节从 485.80 MiB 降至 430.35 MiB，确定性 gzip 归档从 183.43 MiB 降至 161.22 MiB；不含桌面主程序及原生安装器。Core、Novel 和 Media 的完整清单在该目录 `final/`，每份清单记录源文件哈希和实际归档字节。

发布检查现在覆盖 Core 多带 ONNX、Vector 缺少 ONNX 的 manifest，以及 Vector 缺少文件时拒绝生成清单。`test_capability_runtime_packaging.py` 检查五种集合的实际 Tauri 配置、Worker 集合和 dry-run 不删除已有运行库，并通过真实 `dpkg-deb` 夹具检查 Core、Vector 和 Full 的运行库要求。这里的夹具只验证打包规则，不代表正式安装程序已经构建或运行。

Linux 和 Windows 的布局检查默认验证 Native Core。其他集合须传入与构建一致的名称。包含本机 HTTP Host 的安装器须分别给 Linux 检查传入 `core --with-local-server`，或给 Windows 检查传入 `-WithLocalServer`。macOS 的运行检查入口为 `smoke-macos-tauri-bundle.sh`。便携包的运行检查直接读取归档的 manifest。

CLI 默认启动只检查 Core 必需的 Service，且不会为未安装 RAG 的环境启动或要求 Qdrant。ONNX 由 embedding 进程启用时准备，已安装运行库与该 Service 程序的 owner 一致并经过签名和文件哈希校验。可选运行库错误由包启动隔离处理，保留 Core 登录、编辑和包管理入口；显式 embedded/full 开发模式仍要求本机 embedding 运行库。

Core 保存链已拆开基础后处理与可选索引，未启用 RAG 时保存本地成果和待索引断点。后续显式启用并执行索引才补齐派生内容，版本不一致时拒绝读取旧索引。早先的 `capability disabled: rag` 失败回执保留；随后无 prompts、ONNX 和可选 RAG 程序的 Core CLI 路径已通过，证据见本地 `data/core-prompt-boundary-20261123/verification.json`。该回执对应当时冻结的源码，不能代表后续工作区全部变更已验收。

可选 Worker 的程序更新通过停用、替换程序和启用生效。当前监督循环负责退出恢复，不监视开发二进制文件的变化；仅重新编译可选 Worker 不会自动替换正在运行的进程。

Agent 的 Worker 本地存储操作不再保留重复 Host HTTP 回调。Core 的内部 Agent 回调从 52 条收敛为 14 条，只覆盖实际的领取准入、上下文、Host 命令、模型调用、编辑器和跨领域任务协作；对应的无消费者访问器已移除，Host 不再绑定全量 Worker 数据端口。`run_creation_e2e.py` 会实际检查 38 条旧回调返回 404，以及保留的包状态回调在无凭据时返回 401；启用 `--browser-feature-flows` 时还会运行真实 Agent 委派 CLI 流程。

Agent Worker 合同版本来自编译进程序的 catalog。此前 v4 批次删除旧 Host 回调并拒绝 v3，回执位于本地 `data/agent-host-boundary-v4-e2e-20261123/`，130 项 Rust、39 项 HTTP 检查、Agent CLI 与三个浏览器场景通过。该结果对应当时冻结源码。

当前合同为 `agent-worker-v11`，旧 v10 须配套升级。模型预占和回执继续使用 `agent.model.prepare` 与 `agent.model.record`，生成任务标识携带 attempt。新内部请求 `agent.host.state` 需要当前 Worker 凭据与 Host service principal。Agent Worker 持有领取、租约授权、上下文和编辑器状态的应用实现。Starting 阶段关闭准入，Stopping 阶段保留已准入任务需要的回执和取消，进程退出后撤销旧凭据。默认 Core 的生产依赖图已排除 AgentApplication。

Agent 的运行快照、请求和内部消息由 `a4n-agent-runtime-contract` 导出，完整运行信封使用同一 crate 的 `validate_agent_run(&request)` 校验。通用 `a4n-worker-contract` 不再导出 Agent 业务类型，也不再依赖 API/Domain。通用错误库对 Domain 的依赖已删除，领域错误转换由 Domain 自己维护；Worker client 的传递依赖因此也不再带入业务模型。类型迁移保持原 JSON、schema 6 和 Agent v10，调用方须更新 Rust import，无须迁移数据库或安装锁。基础传输的完整 normal/build 依赖闭包由 `scripts/checks/check-core-host-graph.sh` 校验。

该迁移的冻结验收见本地 `data/agent-wire-owner-20261124/verification.json`：755 项 Rust、七项架构/发布门禁、三项门禁行为检查、Tauri 编译、7 项 Agent 和 22 项 Director CLI 通过；普通 Canvas/优化在无 Agent 表时通过，独立文字/图片完成两轮任务和启停。六项既有 Rust 忽略项未运行；两次最初的 Control 监听超时和格式整理前的源码指纹单独保留。当前程序来源、未变化的交付集合及所有 Mock 调用均由回执区分，不把这些结果外推为生产签名安装、Release 体积或 Core 业务物理拆分完成。

命令运行策略的查询使用同一命令声明在编译期生成的独立标量数组，避免为读取策略保留全部 Schema 工厂。需要 JSON Schema 的消费者继续使用完整命令描述。该变化保持生成合同不变，173 项 API/Agent 合同回归通过；链接探针的同参数对比见本地 `data/command-policy-link-20261124/verification.json`，其字节差不能直接计入完整交付包收益。

Core 的普通内容优化任务使用核心来源，原生内容优化 Agent 通过独立 Worker 运行。恢复历史 Agent 来源的普通优化任务会记录失败，已保存内容与断点保留，用户须重新发起优化。Core 排空继续使用原 Run 树取消事务，Host 项目权限、资源写入和运行配置边界继续由原入口核对。

恢复旧 Agent 来源优化任务时，generation 和其已绑定 workflow 会一起进入失败终态；如果 workflow 终态写入失败，错误会附加到 generation 错误中，不隐藏一致性故障。相关回执和限制见 `data/core-optimization-owner-20261124/verification.json`。

生成任务的调用来源存放在核心 checkpoint，在创建时保存并禁止改绑，不能用查不到 Agent owner 表示普通任务。旧明确关联按 task ID 和 attempt 回填；父子任务、重试与幂等复用均检查来源一致。普通优化可在全部 Agent 表被移除后执行，明确来自 Agent 却缺少归属时直接失败。两个 Director 生成入口先在 reservation 写 Agent 来源，再通过 Worker 核对租约、审批和原输入并绑定父执行，成功后才后台派发；失败仅清理本次新建任务，并同步账本与队列。来源与绑定的历史验收见本地 `data/agent-generation-binding-20261123/verification.json`。

Director 镜头描述的模型调用现接入 Canvas 共用的 Worker 账本。新调用先原子预留父 Agent 的模型次数和 token 预算，再以持久请求调用模型；成功回执恢复不读取当前模型配置或重复调用，核心只补齐尚未保存的文本。结果不明的调用禁止自动重发。流已返回的真实 usage 在后续断流或发布事件失败时仍保存到 Agent 回执，缺少必要 usage 时明确失败并保留预算预占。图片和其他媒体尚未完成对应的预算覆盖，不能据文本链路推断媒体费用已经受控。本地 `data/agent-model-accounting-20261123/verification.json` 绑定当前源码和 40 个独立程序：121 项 Rust、7 项 Agent CLI、22 项 Director CLI、普通路径隔离、默认 Host 编译及五项架构门禁通过，一个既有手动性能用例未执行。详细证据与剩余工作见[重构计划](../design/end-user-capability-packaging-refactor.zh.md)。

取消扫描只有 Agent Worker 一处实现，用户取消立即调用同一协调过程，恢复扫描继续处理尚未成功的取消。Core 保留实际生成任务、工作流取消和资源权限检查；取消前通过实时 RPC 按任务 ID、attempt 或工作流 ID 精确读取持久归属，不再扫描第一页判断单项权限。等待读取仍核对持久 Run、Execution、用户、scope、工具和参数，随后才读取核心领域结果。快照复用原 Worker wire 合同，删除重复结构及逐字段转换；Worker 本地分页和唤醒归独立的协调端口，不在 Host 聚合中注册。Core 的本地 Agent 聚合现为 14 项，取消与等待三个端口归 Agent 包注册。

进程能力声明直接来自 catalog。v7 的历史回执为本地 `data/agent-task-boundary-20261123/verification.json`；该结果使用预装开发夹具，不表示生产安装或整体重构已完成。

`data/agent-workflow-port-20261123/verification.json` 绑定当前批次源码和 40 个程序，记录 79 项 Rust、6 项 Agent 领域 CLI，以及没有 Agent Worker、ONNX 和 Qdrant 的普通 Canvas 文本节点验收；一个既有模型向量夹具未执行。预算及请求恢复的唯一实现归 AgentApplication，准备已有调用不要求读取当前模型上限。该结果使用预装开发锁、隔离数据库和 Mock，不包含生产签名、浏览器或跨平台发布验收。

Canvas 通过核心工作流的 `initiator_package_id` 选择调用方适配器。普通节点和文本生成不再读取 Agent 表；Agent 来源缺少持久执行关联时明确失败。Core 在创建工作流的同一事务中写入来源，之后 Worker 才验证并保存具体 Agent 执行关联；RPC 之前退出也不能丢失来源。Worker 不修改工作流表，来源恢复时保留且不能清除，项目导入不继承源主机的运行归属。升级须先执行 `workflow_initiator_package` 迁移，再启动新程序；迁移允许 Core 数据库没有 Agent 表。该改造尚未移除 Core 对 AgentApplication 的编译依赖，优化任务的归属路径也仍待迁移。

v6 绑定批次的 `data/agent-workflow-bind-20261123/verification.json` 绑定同一源码与 40 个独立程序，记录 73 项 Rust、6 项 Agent 领域 CLI、无 Agent 的普通 Canvas、默认 Host 编译及边界门禁。Core 的 Agent 聚合端口已缩为 17 项；绑定端口只注册在 Agent 包，通过实时 RPC 访问。该结果继续使用预装开发锁和 Mock，不证明生产安装或最终发布体积。

本地 `data/canvas-origin-20261123/verification.json` 记录 Canvas 来源边界的 22 项 Rust、16 项 Core CLI 和 6 项 Agent 领域 CLI 检查。该历史批次的完整预装首次启动仍有 30 秒 Control 监听超时，原失败保留；随后已拆开 Core 与可选初始化，新的启动验收单独记录，不覆盖旧回执。

包版本用于安装锁和回滚，核心兼容版本用于签名索引筛选，协议版本和能力合同版本用于 IPC 健康检查。Service 的程序版本可以独立于核心更新；本地程序身份继续由发布清单或能力包签名、文件哈希保护。健康检查继续拒绝错误服务身份、不兼容协议和不兼容能力合同。

安装入口接通不等于全部重构完成：本轮可选 Worker 动态进程与 RPC 注册已通过六类真实子进程、Sidecar、隔离数据库和 Server/Native 定向回归；Core 已改从安装清单动态加载五类页面模块。签名归档安装后的浏览器加载、任务排空与进程恢复仍需在同一条验收链中核对。

`run_creation_e2e.py` 现在从 process catalog 选择独立 Control、Edge 和 Worker 程序，按同一安装锁夹具装配测试环境。它的 full 开发 profile 使用已校验构建回执和预装夹具，不验证生产包签名，不能替代签名归档安装验收。

2026-12-01 的当前源码 Release 体积回执在 `data/release-size-current2-20261201/verification.json`。44 个 Linux 程序重新构建后，Core/Novel/Media/Full offline 的文件体积分别减少 58,142,136 字节，归档缩减 17.09%、17.09%、14.48%、12.19%。差异集中在共享 Rust/数据库运行库的编译器元数据和调试段；程序、前端和提示词没有被重复计入。该回执不包含桌面安装器、生产签名和跨平台安装。

`/meta/frontend-modules` 的 schema v3 返回已安装且启用包声明的模块和安装锁中的 `manifest_sha256`。前端用该哈希选择模块和缓存组件，同版本更新后会加载新组件。认证接口 `/capability-modules/{module}?manifest_sha256=...` 只提供当前清单对应的模块，校验清单签名、包归属和文件哈希。桌面本地 IPC 使用同一读取入口，Tauri 远程模式用固定公钥复核同一清单身份。`build-capability-frontend-modules.mjs` 按 catalog 构建独立 JS，`bundle-manifest --require-frontend-modules` 核对包内文件归属并将文件哈希写入签名清单。生产签名归档安装后的浏览器与桌面交付仍需跨平台验收。

本轮 Linux 隔离验收已实际构建 35 个独立程序，通过供应商访问、灵感 CLI、生成页面、完整项目和功能包启停浏览器场景。回执位于本地 `data/capability-runtime-e2e-20261123/`。冻结快照的 `matches_current_worktree=false` 保持原样。此后服务与 Worker 增加共用关停检查，防止后台启用重试重新启动进程，并通过当前工作区 85 项定向回归。最新来源差异、程序哈希和验证范围记录在 `current-runtime-validation.json`，早先的格式对比记录仍保留，未把冻结回执改写成最新工作区全量通过。

本地检查覆盖 catalog、依赖顺序、哈希篡改、签名拒绝、HTTP 续传、下载取消、并发安装、按包回滚、发布索引生成及设置页交互。临时签名 Linux Native 已实际解包并在原生设置页安装漫画能力、启动 Worker、读取签名前端模块。生产信任根签名归档、其他平台安装和断电恢复仍需补齐。
