# 模型调用链路与输入输出

[文档首页](../README.md) · [设计与接口](README.md) · [模型合同与验收](../development/model-call-reliability.zh.md)

核对日期：2026-11-12。业务源码基线：`26e62d756fd219b189323f530a9eb3c9cfb07177`；文档目录沿用 `74e37afac` 的整理结果。本页在原 `787e8e87b` 调用核对基础上，已同步全书篇幅目标退役后的灵感、蓝图、大纲与反推合同。

本页回答四个问题：谁发起模型调用，模型实际收到什么，模型应当返回什么，结果如何变成后续步骤的输入。覆盖以 [业务合同登记](../../scripts/tests/model_calls.json)、[工作区 AST 调用基线](../../scripts/tests/model_call_sites.json)、请求构造器和生产 validator 交叉核对。登记表包含 **64 个结构化业务 ID、7 个自由文本业务 ID**；同一 ID 的不同调用路径分别说明，媒体、Embedding、搜索与配置测试另外列出。AST 中的共享执行器、转发、查询与删除不另算业务模型任务。

这里的字段结构来自源码，不是某次线上请求样本。项目数据、用户指令、自定义提示模板、模型配置和上下文预算会改变最终内容；查看一笔真实调用时，应同时读取请求快照、上下文选择记录和原始响应。

## 阅读顺序

1. [通用调用链和数据边界](#shared)：先理解业务参数、上下文、HTTP 请求和落库结果的区别。
2. [灵感与蓝图](#planning)、[大纲与正文](#writing)：理解故事如何生成。
3. [章节分析与资料同步](#analysis)：理解正文如何变成事实和后续写作上下文。
4. [反推与写作优化](#optimization)：理解候选、补丁与 Agent 决策。
5. [改编与漫画](#manga)、[Galgame](#galgame)、[导演与视频提示词](#video)：理解跨媒介产物的依赖。
6. [人物图像与画布](#assets)、[通用 Agent](#agent)、[图片与视频 Provider](#media)、[Embedding 与搜索](#retrieval)、[配置测试](#probes)。
7. [调用次数、恢复与定位](#observability)、[完整性核对](#coverage)：对照一次具体执行查漏。

字段记法：`T[]` 是数组，`{名称:T}` 是动态字典，`JSON` 是业务允许的 JSON 值；`?` 表示字段可缺省，`|null` 表示允许显式空值，两者分别说明。动态属性字典的键由故事决定，不能在静态文档中列完；其固定外层字段和约束仍需核对。

<a id="shared"></a>

## 1. 通用调用链和数据边界

```mermaid
flowchart TD
  entry[界面、CLI 或 Agent 工具] --> host[Host 合同解析与权限校验]
  host --> business[业务编排：读取来源和前序产物]
  business --> request[提示词装配、输出合同、ChatRequest]
  request --> restore{有效调用断点可复用？}
  restore -->|可以| adopted[重验已保存结果]
  restore -->|不可以| runtime[选择模型、适配 Schema、规划上下文预算]
  runtime --> provider[排队、计量、Sidecar 或嵌入式 Provider]
  provider --> wire[供应商 HTTP 请求与响应流]
  wire --> validation[终态检查、Schema 与业务校验]
  validation -->|可纠正的输出错误| correction[最多一次完整输出纠正]
  correction --> validation
  validation -->|通过| adopted
  adopted --> save[保存调用断点和业务产物]
  save --> next[下一阶段、资料同步或用户采纳]
```

图中的纠正只允许追加一次请求，第二次失败直接结束；它不表示可以循环纠正。正文等自由文本、Agent 工具回合和媒体任务各有自己的完成与恢复规则，不能统一按 JSON 纠正处理。

### 1.1 必须分开的四层输入输出

| 层次 | 内容 | 不能据此推断什么 |
| --- | --- | --- |
| Host 业务参数 | `project_id`、章节/页面/镜头 ID、用户指令、版本、模型配置 ID、任务元信息等。 | 参数结构不会原样全部发送给模型。权限、任务句柄和版本校验字段通常留在服务端。 |
| 模型可见任务 | system 提示词、选中的上下文、当前指令、历史消息、工具定义、实际图片。 | 素材 ID、文件路径或图片文字说明不等于图片像素已经发送。 |
| Provider 请求与响应 | 模型名、实际 HTTP body、认证头、流式事件、usage、原始文本或媒体结果。 | 应用的 `ChatRequest` 不是所有供应商通用的 HTTP JSON。 |
| 采用后的业务结果 | 已校验 JSON、系统补充的身份/证据/路径、数据库记录、候选、断点和下游失效状态。 | 接口返回的完整记录不一定全由模型生成，候选也不一定已写入正式作品。 |

### 1.2 文本调用的统一请求

请求定义见 [ChatRequest](../../crates/llm/a4n-llm-provider-contract/src/provider/request.rs)，消息、图片、工具和响应定义见 [contracts.rs](../../crates/llm/a4n-llm-provider-contract/src/provider/contracts.rs)。以下字段是应用层完整请求外层；业务章节只展开各自的消息内容。

| 字段 | 类型与用途 |
| --- | --- |
| `messages` | `ChatMessage[]`，每项为 `role`、`content`、可选 `tool_calls` 和 `tool_call_id`。角色为 `system/user/assistant/tool`。 |
| `vision_images` | `{media_type:string,data_base64:string}[]`，实际图像字节；无视觉输入时为空。 |
| `temperature` | `number\|null`，调用指定的采样温度。 |
| `max_tokens` | `integer\|null`，请求输出预算；运行时结合模型配置和上下文预算确定最终值。 |
| `response_format` | 可选的 `json_object` 或 `json_schema`；后者携带 `json_schema:{name,schema,strict}`。 |
| `stream_include_usage` | 是否请求流尾 usage；普通动态 LLM 执行会启用。 |
| `cache_scope_key` | 可选缓存作用域键。 |
| `cache_breakpoints` | `{message_index,byte_offset}[]`，消息内缓存分界。 |
| `cache_mode` | 可选 `explicit/implicit` 缓存模式。 |
| `tools` | 可选工具定义 JSON 数组；通用 Agent 的原生工具模式使用。 |
| `tool_choice` | 可选工具选择策略。 |
| `stop_sequences` | 可选停止序列，是否可传受协议限制。 |
| `trace_context` | 内部追踪：`project_id,root_project_id,workflow,step_key,generation_run_id,workflow_run_id,call_key,input_fingerprint_sha256,context_plan_json,context_pack_refs_json`。不作为同名字段发送到供应商。 |
| `context_manifest_json` | 内部上下文候选清单，预算层从中选择并渲染文本；不直接透传供应商。 |
| `prompt_assembly_key` | 内部提示词装配入口标识，不透传供应商。 |

工具调用 `ToolCall` 的字段为 `id,name,arguments,stream_index?,provider_metadata?`。`arguments` 是 JSON 值；`stream_index` 用于流式片段归并，`provider_metadata` 保留协议所需的推理或签名回放信息。工具的实际执行另经权限、预算、审批及业务校验。

### 1.3 上下文如何进入实际消息

`LlmContextManifest` 的固定外层为 `schema_version,packs,dynamic_user_content,output_contract?`。每个 pack 包含 `scope_kind,pack_kind,source_refs_json?,config_hash,required,stable_prefix,variants[]`；每个 variant 包含 `compression_level,canonical_content_json`。

处理顺序见 [请求准备](../../crates/host/a4n-runtime/src/dynamic_llm/provider/preparation.rs)、[预算与追踪](../../crates/host/a4n-runtime/src/dynamic_llm/trace/preparation.rs)、[上下文渲染](../../crates/llm/a4n-llm-context/src/manifest/render.rs)和[消息重写](../../crates/llm/a4n-llm-context/src/request/rewrite.rs)：

1. 业务读取原文、规划或资料，构造 pack、动态任务和输出合同。`source_refs_json`、hash、版本等用于追踪，不会因存在于 manifest 就自动成为模型文本。
2. 运行时解析实际模型配置，先处理该协议的 Schema 表达，再计入 system、动态消息、工具和 Schema 的开销，并预留输出 token。
3. 每个 pack 最多选择一个能放入窗口的变体。可选 pack 可以被丢弃；必需 pack 的最小变体仍放不下时显式失败，不偷偷删掉约束。
4. 选中内容依次渲染为 `[稳定上下文]`、`[输出契约]`、`[可变上下文]`、`[当前任务]`，空部分省略。只重写首条非 system 的 user 消息；后续历史、assistant 和 tool 消息保留。
5. 最终选择写入 `context_plan_json` 和 `context_pack_refs_json`；缓存分界按实际渲染内容更新。只有 `full_raw` 变体的包不会自动产生另一份模型摘要。

提示词装配可以使用项目配置覆盖默认模板，但字段 Schema 和 `[A4N_OUTPUT_CONTRACT]` 保护块仍由共享合同约束。业务参数、准备阶段的消息快照、manifest 候选包、最终模型消息和实际 HTTP body，应分别核对。

### 1.4 文本供应商协议

| 协议 | 对应 Provider 预设 | 输入如何编码 | 返回如何还原 |
| --- | --- | --- | --- |
| Chat Completions | `openai,deepseek,qwen,moonshot,zhipu,doubao,siliconflow,ollama,custom-chat-completions` | `model,messages,n,stream`；按需发送温度、输出上限、Schema、工具、缓存和停止序列。图像附到 user 的 content parts，工具参数编码为 JSON 字符串。 | `choices[].delta` 合并为正文、reasoning、工具调用与终态；usage 单独归并。 |
| Responses | `openai-responses,custom-responses` | `input[]`、`max_output_tokens`、`text.format`；工具调用/结果为 `function_call/function_call_output`，图片为 `input_image`，保留协议要求的 reasoning 回放信息。 | 解析 Responses 事件，映射到统一正文、工具、usage 和完成原因。 |
| Anthropic Messages | `anthropic,custom-anthropic` | system 放顶层，其余消息使用 content blocks；工具为 `tool_use/tool_result`，图像为 base64 source。严格输出能力与普通提示词 Schema 模式分别处理。 | text/thinking/tool-use 流映射到统一 chunk，保留必要的签名回放信息。 |
| Gemini GenerateContent | `gemini,custom-gemini` | `systemInstruction,contents[].parts,generationConfig`；工具为 `functionCall/functionResponse`，图片为 `inlineData`，结构化输出使用对应 Schema 字段。 | 候选 parts、完成原因和用量映射到统一 chunk。 |

实现入口：[Chat 请求](../../crates/llm/a4n-llm-http/src/provider/request.rs)、[Responses](../../crates/llm/a4n-llm-http/src/native/responses.rs)、[Anthropic](../../crates/llm/a4n-llm-http/src/anthropic.rs)、[Gemini](../../crates/llm/a4n-llm-http/src/native/gemini.rs)、[Schema 适配](../../crates/llm/a4n-llm-http/src/output_format.rs)。这是本项目适配器的行为，供应商未声明的能力不会通过请求失败后的静默换协议来补足。

### 1.5 统一响应和采用边界

| 对象 | 字段与作用 |
| --- | --- |
| `ChatChunk` | `content,reasoning_content,tool_calls,finish_reason,index,usage`，均由流式事件逐步填充。 |
| `ChatResponse` | `message,usage,finish_reason,reasoning_content?`；`message` 使用同一 `ChatMessage` 结构。 |
| `UsageInfo` | `prompt_tokens,completion_tokens,total_tokens,prompt_cache_hit_tokens?,prompt_cache_miss_tokens?,prompt_cache_write_tokens?`。 |
| generation 文本结果 | `content,usage,finish_reason,content_sha256`；正文与校验后的结构化结果分别使用相应流发布。 |
| 已完成调用断点 | `parsed_output,response_content,usage,finish_reason,artifacts_json?`，另由记录保存 `workflow_run_id,call_key,call_order,input_fingerprint_json` 等身份。 |

普通结构化业务的响应包装器主要消费正文、usage 和 finish reason；它不等于通用 Agent 的原生工具收集器。JSON 解析通过后，仍须检查来源 ID、范围、版本、引用、数量和跨字段规则；只有通过完整校验的结果才能保存为已完成断点并供后续阶段采用。

来源通常有两种表示：`source_span_ids` 等字符串来源身份经过 `SourceMarkerMap` 编成模型可选择的十进制短标记，采用时再解码；人物、物品、场景发现使用的 `evidence_anchor_id(s)` 是实际正整数正文锚点身份。两者都必须来自请求提供的候选集合，不能相互替换或让模型编造。

### 1.6 进程间封套与模型输入的区别

默认 Sidecar 路径使用 `ServiceRequest<T>`：`request_id,trace_context:{trace_id,parent_span_id?},schema_version,user_id?,project_id?,root_project_id?,runtime_config_snapshot?,secret_policy,capability_version,payload`。它负责合同版本、范围、配置快照和凭证转发，不是模型需要阅读的一份上下文。

LLM 的 payload 为 `{provider:{provider,base_url,model,api_key,timeout_secs,extra_body_json},request:LlmChatRequest}`；request 使用第 1.2 节的可传输字段，不含 `trace_context/context_manifest_json/prompt_assembly_key` 三个应用内部字段。图片、视频、Embedding 的 payload 在各自章节列出。

普通服务响应为 `status,trace_id?,usage?,artifact_refs[],payload?,error?`，error 为 `code,message,retryable?`。能力流使用 `CapabilityTaskEvent:{task_id,event_kind,sequence,error?,payload?}`，类型为 `progress/chunk/completed/failed`。它和面向界面的 generation 事件属于不同传输边界；心跳 progress 不等于又产生一笔模型请求。

源码：[请求封套](../../crates/process/a4n-service-protocol/src/request/envelope.rs)、[服务响应](../../crates/process/a4n-service-protocol/src/response.rs)、[能力流](../../crates/process/a4n-service-protocol/src/events/capability.rs)、[LLM payload](../../crates/llm/a4n-llm-sidecar-contract/src/lib.rs)、[应用请求到 wire 的转换](../../crates/llm/a4n-llm-provider-contract/src/provider/wire.rs)。

### 1.7 两条可沿函数名阅读的实际链路

**章节正文**：`run_chapter_generation_task` → `prepare_chapter_generation_application` 读取和选择来源 → `build_chapter_generation_request` 生成 system、写作包和任务 → `execute_llm_generation` 调用注入的 `LlmProvider.chat_stream` → Runtime/Sidecar 发送请求 → `validate_generated_chapter_for_checkpoint` 校验正文 → 重验来源指纹 → 保存断点和正文产物。中间的任务进度、流式增量和断点写入共用这笔模型流，不因发出一条事件就新增一次模型请求。

**章节改编计划**：`generate_adaptation_plan` → `run_workflow_llm_once_with_stream_reporter` → `prepare_workflow_llm_once` 构造指纹 → `restore_workflow_llm_once` 尝试复用 → 未命中时 `execute_workflow_llm_once` → `stream_complete_llm_with_sink` → 共享流驱动 → `validate_llm_response` 执行业务校验及适用的一次纠正 → 保存完成调用断点 → 外层保存改编文档。通用执行器不替代各业务的来源与采用规则。

Runtime 的 `DynamicLlmProvider` 在发送前解析实际模型配置，优先使用当前请求的配置快照；显式配置 ID 不在已声明快照范围内时报错。系统默认模板路径使用当前用户的凭证；只有允许 Host 配置的运行范围才继续解析 Host 配置，不静默借用服务器凭证。随后 `prepare_request/prepare_call` 完成 Schema、输出预算、上下文、缓存、计量和排队，再进入 Sidecar 或已显式编译的嵌入式 Provider。

阅读入口：[正文业务链](../../crates/host/a4n-orchestrator/src/chapter_generation/application/generation.rs)、[流驱动](../../crates/host/a4n-orchestrator/src/generation/stream.rs)、[改编入口](../../crates/host/a4n-orchestrator/src/media_authoring.rs)、[单次执行器](../../crates/host/a4n-orchestrator/src/workflow/llm_once.rs)、[单次调用与保存](../../crates/host/a4n-orchestrator/src/workflow/llm_once/execution.rs)、[编排 Provider 接口](../../crates/host/a4n-orchestrator/src/context/providers.rs)、[动态 Provider](../../crates/host/a4n-runtime/src/dynamic_llm/llm_provider.rs)、[模型解析](../../crates/host/a4n-runtime/src/dynamic_llm/provider/resolution.rs)。

<a id="planning"></a>

## 2. 灵感与蓝图

### 2.1 灵感对话

登记 ID：`inspiration`。每轮用户消息触发一次调用。

- **业务输入**：项目身份、本轮 `message`。服务读取历史对话和项目上下文，不要求界面重复提交整个项目。
- **模型输入**：system 为 `inspiration`；稳定包 `inspiration_project_context` 包含项目事实保护规则和 `project_context`。后者包含 `project:{title,description,project_type,status,current_chapter}`，存在时附蓝图及人物/关系，最近有内容的章节投影为 `chapter_number,title,summary,word_count`。其后保留历史 user/assistant 消息，再追加本轮用户文本。
- **模型输出**：`ai_message:string,next_question:string|null,progress_summary:string|null,ui_control,conversation_state:JSON对象,is_complete:boolean`。`ui_control` 包含 `type`、可选 `options[]` 和 `placeholder`；类型为 `single_choice/text_input/info_display/inspired_options`。每个 option 为 `id,label,description,key_elements:string[]`，其中 key elements 为 2–3 项。`next_question` 与 `progress_summary` 可为 null，但不得省略。
- **采用与下游**：严格校验后保存本轮用户/助手对话。`conversation_state`、已确认意图和历史可进入蓝图 seed；未完成状态可以继续对话。完成态要求 `conversation_state.genre`；任何状态均禁止在 conversation_state 中返回已退役的 `chapter_count,target_chapters,total_chapters,target_length`。

源码：[请求与历史](../../crates/host/a4n-orchestrator/src/inspiration/request.rs)、[项目投影](../../crates/host/a4n-orchestrator/src/inspiration/context.rs)、[输出合同](../../crates/platform/a4n-domain/src/inspiration.rs)、[采用流程](../../crates/host/a4n-orchestrator/src/inspiration/application.rs)。

### 2.2 蓝图四阶段

共同输入为 `novel_title,genre`，以及调用方提供的 `inspiration_transcript,generation_instruction,conversation_state,progress_summary,next_question,project`。各阶段接收共同 seed、当前阶段任务/Schema 和已完成的前序阶段输出，不再注入全书目标章数。它们分别调用模型，不能把界面上的一次蓝图生成当成一次请求。

| 登记 ID | 本次新增输入依赖 | 模型输出外层字段 | 下一步用途 |
| --- | --- | --- | --- |
| `blueprint_story_core` | 共同 seed。 | `title,target_audience,genre,style,tone,one_sentence_summary,full_synopsis`，均为字符串。 | 约束世界观、人物和关系生成。 |
| `blueprint_world` | 共同 seed及已完成的故事核心。 | `world_setting`，字段展开如下。 | 给人物和关系提供世界限制。 |
| `blueprint_characters` | 共同 seed及已完成的故事/世界结果。 | `characters[]`，字段展开如下。 | 建立关系引用的人物集合。 |
| `blueprint_relationships` | 共同 seed及已完成的人物等前序结果。 | `relationships[]`，字段展开如下。 | 与前三阶段合并为完整蓝图。 |

`world_setting` 的固定字段为：

| 字段 | 结构 |
| --- | --- |
| `premise,core_rules` | 字符串。 |
| `technology_or_magic` | `source:string,rules:string[],limits:string[],costs:string[]`。 |
| `key_locations[]` | `name,description,story_function`。 |
| `factions[]` | `name,description,agenda,representative_characters:string[]`。 |
| `history_timeline[]` | `period,event,impact`。 |
| `culture_and_society` | `values,class_structure,daily_life`。 |
| `conflict_sources[]` | `name,description,stakes`。 |
| `mysteries_and_foreshadowing[]` | `mystery,early_clues:string[],payoff_direction`。 |
| `genre_promises` | 字符串数组。 |

每个蓝图人物包含 `name,character_type,gender,age,appearance,personality,background,motivation,arc_summary,relationship_to_protagonist,arc_stages`。`character_type` 为 `protagonist/antagonist/supporting/minor`；`arc_stages` 包含 `start,core_wound,desire,need,secret,voice_style,turning_point,end`。

每条蓝图关系包含 `relationship_type,character_a,character_b,description,strength,evolution`；关系类型为 `family/friend/enemy/lover/rival/mentor/other`。`evolution` 包含 `start,tension,turning_points:string[],hidden_truth,story_function,end`。

阶段结果分别校验并保存调用断点；全部完成后由事务保存正式蓝图、蓝图人物与关系，再执行相应资料同步。分部号、数据库 ID、版本、实际章数和进度字段不由这四份模型 JSON 任意决定。

源码：[seed 构造](../../crates/platform/a4n-domain/src/project/blueprint.rs)、[阶段请求](../../crates/prompt/a4n-prompt/src/blueprint_generation)、[阶段顺序](../../crates/host/a4n-orchestrator/src/blueprint/generation/contracts/stage_specs.rs)、[完整输出 Schema](../../crates/platform/a4n-domain/src/project/output_contract.rs)、[完成事务](../../crates/host/a4n-orchestrator/src/blueprint/generation/completion.rs)。

### 2.3 蓝图优化

登记 ID：`blueprint_optimization`。

- **模型输入**：用户 `focus`，已有蓝图及其人物/关系投影，灵感对话 `messages[{role,content}]`。两类材料分别置于 `existing_blueprint_context` 和 `inspiration_conversation_context` 包。读取过其他资料，不表示它们已自动加入此请求。
- **模型输出**：非空 JSON 对象，只允许 `style,full_synopsis,world_setting,characters,relationships`；字段可缺省或按合同为 null。嵌套结构沿用上述蓝图定义，不返回整套无关项目记录。
- **采用与下游**：解析允许的变更字段，按优化流程保存蓝图新结果/版本并同步相关资料；优化入口不会因为返回了文本就直接改写已有章节正文。

源码：[优化上下文](../../crates/prompt/a4n-prompt/src/blueprint_generation/refine/context.rs)、[调用与校验](../../crates/host/a4n-orchestrator/src/blueprint/refine/execution/call.rs)、[持久化](../../crates/host/a4n-orchestrator/src/blueprint/refine/execution/persistence.rs)。

<a id="writing"></a>

## 3. 大纲与正文

### 3.1 分部与章节大纲

共同规划包包含蓝图或项目基础信息、蓝图人物/关系，以及正式人物、物品、场景和未结束伏笔的投影。全部分部投影包含 `part_number,title,start_chapter,end_chapter,summary,theme,key_events,character_focus`。来源快照用于指纹和保存校验，不会作为同名 DTO 整体透传。

有蓝图时，公共规划投影保留 `title,genre,style,tone,target_audience,one_sentence_summary,full_synopsis,world_setting`，另写入 `blueprint_available,chapters_per_part,characters,relationships,formal_materials`。`chapters_per_part` 来自本次任务或已有分部范围；不再发送全书章数、自动分部需求或蓝图每部分章数目标。没有蓝图时，故事基础改用 `title,project_type,project_description`。人物和关系结构见第 2 节；蓝图人物的 `gender,age,appearance,background,personality` 与同名正式档案完全相同时，从蓝图人物投影中省略重复值。

`formal_materials` 的实际候选字段如下，空字符串和不含有效值的 JSON 会省略：

| 类别 | 模型可见字段与选择条件 |
| --- | --- |
| `character_profiles[]` | `name,gender?,age?,appearance?,background?,personality?,current_state,base_attributes?,character_arc?,voice_fingerprint?,last_synced_chapter?`；base_attributes 仅在与 current_state 不同时发送，last_synced_chapter 仅在大于 0 时发送。 |
| `objects[]` | `name,aliases,object_type,importance,visual_description,material_and_state,story_usage,location_context?,observed_chapter_range?`。 |
| `scenes[]` | `name,aliases,scene_type,importance,base_description,visual_description,spatial_layout,atmosphere,entry_points,rules,current_state,observed_chapter_range?`。 |
| `foreshadowing[]` | `description,setup_chapter,payoff_chapter,status,related_characters,importance`；排除状态为 resolved/abandoned 的条目。 |

物品与场景的 `observed_chapter_range:{first,last}` 仅在存在有效证据时发送。资料的数据库 ID、创建时间和整份证据记录不在这份投影中。

| 登记 ID及路径 | 本次模型输入 | 模型输出 | 保存与下游 |
| --- | --- | --- | --- |
| `part_outline_single` | system `part_outline_single`；蓝图包、已生成前序分部；动态 `generation_request:{chapters_per_part,requested_part_count,part_number,start_chapter,end_chapter}`。 | `title:string,summary:string,theme:string,key_events:JSON[],character_focus:JSON对象`，关键事件至少 3 项。 | 系统补分部号和章节范围；增量保存或按重生成范围替换。每部调用一次。 |
| `outline`，普通生成/续写/重生成 | system `outline`；蓝图包、分部包、当前目标分部引用；动态 `wait_to_generate:{start_chapter,num_chapters,end_chapter}`。普通序列逐章请求，`num_chapters=1`。 | `{chapters:[ChapterOutline]}`，本路径必须恰好一项。 | 系统补章节号，按请求范围保存正式章纲，供正文生成使用。 |
| `outline`，节拍映射 | 相同公共包，增加目标分部、整份 `beat_sheet` 和目标章节数量。 | 同一章纲结构，但数组数量必须匹配本批目标。 | 一次模型请求返回该批章纲；不能套用普通逐章路径的次数。 |

`ChapterOutline` 必需字段为 `title:string,summary:string`；可选字段为 `beats:JSON[],key_scenes:JSON[],pacing_score:number|null,foreshadowing_setup:JSON[],foreshadowing_payoff:JSON[],characters_involved:JSON[],word_count_target:positive integer|null`。不允许输出未登记的额外字段；章节号由系统按顺序补齐。

源码：[规划上下文投影](../../crates/host/a4n-orchestrator/src/outline/context/projections.rs)、[分部请求](../../crates/host/a4n-orchestrator/src/outline/parts/requests/request.rs)、[章纲请求](../../crates/host/a4n-orchestrator/src/outline/chapters/requests/request.rs)、[节拍映射](../../crates/host/a4n-orchestrator/src/outline/chapters/beat_mapping/request.rs)、[输出 Schema](../../crates/platform/a4n-domain/src/chapter/model_output.rs)。

### 3.2 章节正文

登记 ID：`chapter_generation`。

- **业务输入**：目标项目/章节、章纲或写作指令、前情覆盖、字数与 RAG 等生成设置。服务读取蓝图、正式资料及前文，准备请求。
- **模型输入**：system 为 `writing`；当前任务使用 `writing_chapter_outline`，合并本章章纲、用户指令、字数要求、关键参考和 RAG 结果；`writing_context_before` 包含已确认世界事实、人物状态、物品/场景资料、分层摘要、最近章节结构化线索和紧邻正文结尾。显式 `context_before` 非空时会替代自动前情，不是自动追加。
- **模型输出**：纯正文字符串。文本完成原因、非空、禁止伪装成 JSON/代码围栏等由文本 validator 检查；不是 `{content:...}` 的模型 JSON。
- **采用与下游**：通过 generation 流发布正文，保存与任务/来源版本校验关联；正文内容同步会撤回失效派生数据并维护一致性。完整分析属于下节独立流程，不能把普通保存和四阶段分析混为一次调用。

两个写作包的内容分别为 `{kind:"chapter_outline",chapter_outline:string}` 和 `{kind:"context_before",context_before:string}`；后者只在前情非空时建立，一旦建立就是必需包。动态 user 内容为 `task:{name:"chapter_generation",instruction},context_refs:{chapter_outline,context_before},output_contract:{format:"plain_text",content,start_rule,wrapper_rule}`；context_refs 引用包名，没有前情时该引用为 null。章纲与前情正文存放在对应包中。

该基线的自动前情会取最近 12 章的结构化线索、上一章末尾最多 600 字符；角色状态行、物品和场景投影分别最多 8 条。正文已存在的前文章节缺少有效结构化分析时，生成准备会拒绝，不能用一份空分析假装前情已齐全。显式覆盖和默认自动选择的具体字段仍以准备结果与最终消息为准。

源码：[生成准备与调用](../../crates/host/a4n-orchestrator/src/chapter_generation/application/generation.rs)、[实际请求](../../crates/prompt/a4n-prompt/src/chapter_generation/request.rs)、[动态消息](../../crates/prompt/a4n-prompt/src/chapter_generation/message.rs)、[人物与参考选择](../../crates/host/a4n-orchestrator/src/chapter_generation/preparation/reference_context)、[前情覆盖](../../crates/host/a4n-orchestrator/src/chapter_generation/context_before/resolution.rs)、[写作模板](../../prompts/novel/04_writing/writing.md)。

### 3.3 场景正文

登记 ID：`chapter_scene_generation`。这里生成的是章节中的一段场景正文，和场景档案发现不是同一任务。

- **模型输入**：稳定包 `chapter_scene_generation_context`，包含 `chapter:{chapter_number,title,summary}` 和 `available_context`。后者按现有数据包含 `chapter_content`、`chapter_outline`、除目标外的 `existing_scenes[]` 和已有目标 `existing_target_scene`；场景投影包含 `scene_number,title,summary,scene_type,characters_present,location,timeline_position,content`。动态目标为 `scene:{scene_number,prompt}`。
- **模型输出**：不含标题、编号或解释的场景正文字符串。
- **采用与下游**：文本校验后保存或返回目标场景结果，保持来源与目标场景身份；不会自动把所有独立场景拼成一份新的全章分析。

源码：[请求](../../crates/host/a4n-orchestrator/src/chapter_scene/request.rs)、[上下文](../../crates/host/a4n-orchestrator/src/chapter_scene/context.rs)、[执行与采用](../../crates/host/a4n-orchestrator/src/chapter_scene/execution.rs)。

<a id="analysis"></a>

## 4. 章节分析与资料同步

完整入口的实际依赖顺序如下；“回顾章纲”和“索引”节点还包含确定性处理，不能按节点数量直接计算文本模型请求。

```mermaid
flowchart TD
  body[本章正文与来源版本] --> facts[事实抽取]
  facts --> summary[摘要综合]
  summary --> state[角色结束状态]
  state --> threads[伏笔与关键事件]
  threads --> analysis[组装并保存 analysis_data]
  analysis --> outline[回顾章纲、分析输出与伏笔同步]
  outline --> objects[物品发现]
  objects --> characters[角色发现]
  characters --> scenes[场景四阶段同步]
  scenes --> profiles[匹配角色逐人执行五阶段同步]
  profiles --> behavior[按需逐条行为分类和逐属性复审]
  behavior --> feedback[记录事实来源并按条件归纳]
  feedback --> index[增量索引与项目状态]
```

主编排见 [sync_project_state_after_chapter_analysis](../../crates/host/a4n-orchestrator/src/chapter_analysis/application/analysis.rs)。事实未变化且已有有效阶段记录时会保留已同步资料；恢复只补未完成或失效部分。重新分析旧章时，人物同步可能覆盖从该章开始的重算范围，不能始终理解为只读取单章。

### 4.1 章节结构化分析四次调用

四阶段共用 `chapter_analysis_session` system 和带来源标记的本章正文包。阶段模板放入当前 user 的阶段指令，重复正文从动态输入中移除。后面三阶段按自己的职责接收 facts 的不同投影。

| 登记 ID | 本次额外输入 | 模型输出 |
| --- | --- | --- |
| `chapter_fact_extraction` | 本章标题及共享正文，来源候选。 | `characters,locations,items,event_candidates,foreshadowing_candidates,world_facts`。 |
| `chapter_summary_synthesis` | 事实阶段完整 `facts`。 | `metadata_additions:{tags:string[],tone:string\|null,timeline_marker:string\|null}` 和 `summaries:{compressed:string,one_line:string,keywords:string[]}`。 |
| `chapter_character_state` | facts 中的 `characters,event_candidates`。 | `character_states:{角色名:{location:string\|null,status:string\|null,changes:string[],emotional_state:string\|null}}`。空值字段仍须输出。 |
| `chapter_foreshadowing_events` | facts 中的事件/伏笔候选，及按章号筛选的既有伏笔 `id,description,setup_chapter,payoff_chapter,status,importance,related_characters`。 | `foreshadowing:{planted,resolved,tensions,progressed?}` 和 `key_events[]`。既有伏笔候选不只包含未解决状态。 |

事实阶段和最终伏笔/事件的子结构：

| 类型 | 字段 |
| --- | --- |
| `characters/locations/items` 的实体项 | `name:string,source_span_ids:string[]`。 |
| `event_candidates[]` | `event_ref,type,description,importance,involved_characters:string[],source_span_ids:string[]`。 |
| `foreshadowing_candidates[]` | `foreshadowing_ref,description,category,priority,related_entities:string[],original_text_span_id`。 |
| `world_facts[]` | `field,subject,statement,assertion,source_span_ids:string[],evidence?:string[]`；采用时根据合法来源回填证据原文。 |
| `foreshadowing.planted[]` | `id?:string\|null,description,original_text_span_id,category,priority,related_entities:string[]`。 |
| `foreshadowing.resolved[]` | `id,resolution,source_span_ids:string[]`，ID 必须来自既有伏笔候选。 |
| `foreshadowing.progressed[]` | `id,resolution,source_span_ids:string[],status`，状态为 `partially_revealed/abandoned`。未提供此数组时按合同处理为空。 |
| `foreshadowing.tensions` | 字符串数组。 |
| `key_events[]` | `type,description,importance,involved_characters:string[],source_span_ids:string[]`。 |

事件类型为 `battle/revelation/relationship/discovery/decision/death/arrival/departure`；重要性为 `high/medium/low`；伏笔类别为 `character_secret/plot_twist/item_mystery/world_rule`。世界事实的 `field` 对应蓝图世界观字段，`assertion` 为 `observed/inferred/reported/hypothetical/recollection`，用于区分亲见、推断、传闻、假设和回忆。

最终 `analysis_data` 由代码合并为 `metadata,summaries,character_states,foreshadowing,key_events,world_facts`；`metadata` 合并实体、标签、基调和时间标记，随后按当前章节补齐规范信息、还原来源原文。它不是第五次模型综合。

源码：[四阶段执行](../../crates/host/a4n-orchestrator/src/chapter_analysis/execution/run.rs)、[各阶段输入](../../crates/host/a4n-orchestrator/src/chapter_analysis/owner/requests/stages)、[共享正文包](../../crates/host/a4n-orchestrator/src/chapter_analysis/owner/requests/context.rs)、[完整输出类型](../../crates/chapter/a4n-chapter-analysis/src/model_output.rs)、[最终组装](../../crates/host/a4n-orchestrator/src/chapter_analysis/owner/assembly/build.rs)。

### 4.2 角色与物品发现

| 登记 ID | 模型输入 | 模型输出 | 系统补充与保存 |
| --- | --- | --- | --- |
| `character_discovery` | 本次所选 `chapters[{chapter_number,content}]`，正文内带真实锚点；已有档案用于身份匹配，包含 `name,aliases,gender,age,appearance,background,personality,base_explicit_attributes,current_explicit_attributes,last_synced_chapter,attribute_counts`。 | `{characters:[{name,aliases:string[],importance,role,explicit_attributes:JSON对象,implicit_attributes:JSON对象,social_attributes:JSON对象,evidence_anchor_id:正整数}]}`。 | 后端判定已有/新人物，按证据推导首次/最近出场章、证据文本与外貌/背景/性格摘要，创建或匹配正式档案。不是让模型返回数据库完整人物记录。 |
| `object_discovery` | 同样的带锚点章节；已有物品的 `name,aliases,object_type,importance,visual_description,material_and_state,story_usage,visual_usage,generation_usage,location_context,first_seen_chapter,last_seen_chapter`。 | `{objects:[{name,aliases:string[],object_type,importance,visual_description,material_and_state,story_usage,visual_usage,generation_usage,location_context,evidence_anchor_ids:正整数[]}]}`。 | 后端归并身份、验证锚点、推导章号、证据和图片提示词种子，写入正式物品档案。 |

人物的 `attribute_counts` 为 `{explicit,implicit,social}` 三类属性数量。`importance` 为 `primary/secondary/minor`。物品类型为 `prop/tool/weapon/token/vehicle/clothing/location_object/environment_object/other`。物品请求的字段 Schema 将 `location_context` 列为必填非空字符串；其提示规则文字同时提到无法判断时为 null，这两处声明存在差异，不能因为存储字段可空就把模型输入合同理解为已经允许 null。

源码：[角色请求](../../crates/host/a4n-orchestrator/src/character/discovery/request.rs)、[身份投影](../../crates/host/a4n-orchestrator/src/character/discovery/identity.rs)、[角色采用](../../crates/host/a4n-orchestrator/src/character/discovery/execution.rs)、[物品请求](../../crates/host/a4n-orchestrator/src/object_discovery/request.rs)、[物品上下文](../../crates/host/a4n-orchestrator/src/object_discovery/context.rs)、[物品保存](../../crates/host/a4n-orchestrator/src/object_discovery/persistence.rs)。

### 4.3 场景档案四阶段

共同输入包为 `existing_scene_profiles,available_characters,available_object_profiles,chapter`。已有场景投影包含 `id,name,aliases,scene_type,importance,base_description,visual_description,spatial_layout,atmosphere,current_state,first_seen_chapter,last_seen_chapter`；人物投影为 `profile_id,name,appearance`；物品投影为 `object_profile_id,name,object_type,visual_description,material_and_state,location_context,last_seen_chapter`；本章为 `chapter_number,chapter_title,content`，正文带锚点。

| 登记 ID | 前序依赖 | 模型输出 |
| --- | --- | --- |
| `scene_profile_candidates` | 共同输入，无前序阶段。 | `{scenes:[{scene_ref,name,aliases,scene_type,importance,base_description,visual_description,spatial_layout,atmosphere,entry_points:JSON[],rules:JSON[],evidence_anchor_ids:正整数[],scene_profile_id?:正整数\|null,parent_scene_id?:正整数\|null}]}`。 |
| `scene_occurrence_extraction` | 已确认 `scenes`。 | `{occurrences:[{occurrence_ref,scene_ref,summary,characters:[{profile_id,role}],objects:[{object_profile_id,role}],key_events:string[],entry_state:JSON对象,exit_state:JSON对象,source_anchor_ids:正整数[],timeline_position?:string\|null,mood?:string\|null,weather_or_lighting?:string\|null}]}`。 |
| `scene_transition_extraction` | `scenes,occurrences`。 | `{transitions:[{to_scene_ref,movement_type,route_description,participants:正整数[],object_refs:正整数[],source_anchor_ids:正整数[],from_scene_ref?:string\|null,occurrence_ref?:string\|null,time_cost?:string\|null,distance_hint?:string\|null}]}`。 |
| `scene_entity_state_extraction` | `scenes,occurrences` 及已知引用集合。 | `{entity_states:[{scene_ref,occurrence_ref,entity_type,state_key,state_before:JSON对象,state_after:JSON对象,action_description,source_anchor_ids:正整数[],entity_id?:正整数\|null,position_description?:string\|null}]}`。 |

`scene_ref/occurrence_ref` 是本次响应链中的引用，不是数据库 ID。场景类型为 `room/building/street/city/wilderness/route/landmark/other`；移动类型为 `enter/leave/travel/chase/teleport/hidden_passage/cutaway`；实体类型为 `character/object/event`；状态键为 `position/possession/condition/action/relation/event_progress`。

四次分别校验和保存调用断点；全部阶段组装通过后，按当前章保存场景档案、出场、转场、实体状态及来源证据。`entry_state/exit_state` 即使没有内容也必须输出对象，不得缺失或用 null 代替。后续人物/物品 ID 和前序引用都要来自本次输入允许的集合。

源码：[共同上下文](../../crates/host/a4n-orchestrator/src/scene_profile/application/context.rs)、[请求](../../crates/host/a4n-orchestrator/src/scene_profile/application/stages/request.rs)、[四阶段及其 Schema](../../crates/host/a4n-orchestrator/src/scene_profile/application/stages/orchestration)、[阶段复用与采用](../../crates/host/a4n-orchestrator/src/scene_profile/application/stages/execution.rs)、[枚举](../../crates/host/a4n-orchestrator/src/scene_profile/contracts.rs)。

### 4.4 每个角色的五阶段同步

共同模型输入为带锚点的 `chapters[{chapter_number,content}]` 和角色包：`character:{profile_name},sync_range:{start_chapter,target_chapter,input_chapter_numbers},baseline_state`。`baseline_state` 是本次范围开始前的角色属性基线。每阶段只接收声明需要的前序结果，不能把它误写成所有阶段总是接收全部历史输出。

| 登记 ID | 额外前序输入 | 模型输出 |
| --- | --- | --- |
| `character_sync_evidence_events` | 无。 | `{events:[{chapter_number,event_type,summary,evidence_anchor_id,related_characters:string[]}]}`。 |
| `character_sync_attribute_changes` | `character_sync_evidence_events`。 | `{attribute_changes:[{chapter_number,category,key,operation,new_value:非null JSON,change_description,event_cause,evidence_anchor_id,assertion}]}`。 |
| `character_sync_chapter_states` | 事件和属性变化。 | `{chapter_states:[{chapter_number,state_summary,current_location:string\|null,current_goal:string\|null,emotional_state:string\|null}]}`；覆盖本次每个章节且不重复。 |
| `character_sync_behavior_records` | 事件。 | `{behaviors:[{chapter_number,behavior_type,behavior_description,original_text_anchor_id,behavior_tags:string[],related_characters:string[],impact_analysis}]}`。 |
| `character_sync_deletion_candidates` | 事件和属性变化。 | `{deletion_candidates:[{chapter_number,category,key,reason,evidence_anchor_id}]}`。 |

`category` 为 `explicit/implicit/social`，分别对应 baseline 的 `explicit_attributes/implicit_attributes/social_attributes`；`key` 为该对象的顶层键，不是点路径。属性变更 `operation` 只允许 `add/modify`，`assertion` 只允许 `observed/inferred`。模型不输出旧值、最终属性快照或直接执行 delete。行为原文由 `original_text_anchor_id` 解析，分类结果由下一类调用产生。

系统在采用时投影属性变化、处理受保护属性与合法删除决策，保存属性事件、行为、分章状态和快照，再同步检索资料。外层按本章分析/发现的人物匹配正式档案；实际需要同步的每个角色各执行这五次，不是全体角色合用五次。

源码：[请求、依赖投影和完整 Schema](../../crates/host/a4n-orchestrator/src/character/profile_sync/stages/request.rs)、[阶段执行](../../crates/host/a4n-orchestrator/src/character/profile_sync/stages/execution.rs)、[人物批次](../../crates/host/a4n-orchestrator/src/character/profile_sync/batch.rs)、[采用及后续分类](../../crates/host/a4n-orchestrator/src/character/profile_sync/execution.rs)。

### 4.5 行为分类与隐性属性复审

| 登记 ID | 模型输入 | 模型输出 | 触发及采用 |
| --- | --- | --- | --- |
| `implicit_classification` | 角色名、当前隐性属性字典，以及单条行为的 `chapter_number,behavior_type,behavior_description,behavior_tags,original_text`。 | `classifications:{已有属性键:conform或non-conform},reasoning:string,suggested_new_attributes:[{key,value:非null JSON}]`。 | 有待分类行为且存在隐性属性时逐条调用；不是每个属性都调用一次。系统校验键集合并将分类回写行为、收集新属性建议。 |
| `implicit_update` | `profile_name,attribute_key,current_value`；`review_window:{window_chapters,non_conform_threshold}`；`statistics:{total,conform_count,non_conform_count,conform_rate,threshold_reached}`；`evidence[{behavior_id,chapter_number,behavior_type,behavior_description,original_text,behavior_tags,classification}]`。 | `decision:keep或modify或delete,reasoning:string,new_value:JSON,supporting_behavior_ids:正整数[]`。 | 自动路径按达到阈值且未排除的属性逐项调用；也有手动复审入口。keep/delete 时 new_value 必须为 null，modify 时必须非 null。证据摘要由系统按真实行为 ID 补齐。 |

分类与复审不是第六、第七个固定角色阶段；次数随行为和触发属性数变化。它们的有效完成断点同样可以复用。

源码：[分类请求](../../crates/host/a4n-orchestrator/src/character/implicit_classification/request.rs)、[逐条分类](../../crates/host/a4n-orchestrator/src/character/implicit_classification/execution.rs)、[复审请求与输出合同](../../crates/host/a4n-orchestrator/src/character/implicit_review/request.rs)、[自动复审循环](../../crates/host/a4n-orchestrator/src/character/implicit_review/execution.rs)。

### 4.6 角色冲突检查

登记 ID：`character_conflict_check`。

- **模型输入**：角色规范名、检查章节范围、角色属性、带可选来源身份的章节上下文、角色状态时间线和属性事件；固定包字段为 `character_name,chapter_scope,character_profile,chapter_context,character_state_timeline,attribute_events`。
- **模型输出**：JSON 数组，每项为 `chapter_number,field,expected:JSON,actual:JSON,expected_source_id,actual_source_id,severity`；严重度为 `minor/moderate/major`。没有冲突返回 `[]`。
- **采用与下游**：两个 source ID 都必须来自输入候选，结果用于展示冲突和后续人工/优化处理；检查本身不自动改写人物档案或正文。

源码：[请求](../../crates/host/a4n-orchestrator/src/character/conflict/request.rs)、[输出类型](../../crates/host/a4n-api-contract/src/character.rs)、[来源校验](../../crates/host/a4n-orchestrator/src/character/conflict/output_rules.rs)。

### 4.7 项目事实归纳

登记 ID：`project_fact_consolidation`。

- **触发**：累计待归纳章节达到配置间隔、分部结束、出现需立即复核的规则、来源被移除，或用户强制归纳。默认间隔为 5 个不同章节；不是每次保存正文都调用。
- **模型输入**：`current_materials` 包含当前蓝图 `id,version,full_synopsis,world_setting`，角色 `id,name,current_state,voice_fingerprint,character_arc`，分部 `part_number,start_chapter,end_chapter,summary,character_focus,key_events` 和规划限制；`body_fact_sources` 包含选中章节的 `id,chapter_number,title,content,world_facts`。有待归纳来源时选待处理章节，否则按准备规则使用当前来源。
- **模型输出**：`{changes:[{material_kind,target_id?:integer|null,path,operation,before:JSON,after:JSON,reason,source_span_ids:string[]}]}`。`material_kind` 为 `world_setting/blueprint_synopsis/character_voice/character_arc_progress/planning`；`operation` 为 `add/replace/remove`。没有变化返回空数组。
- **采用与下游**：校验来源版本、合法路径、目标和 before 值；允许的事实变更按规则落库，未来剧情与人物终点只形成 planning 建议，再同步索引。归纳失败保留已保存的逐章事实，并明确报告“项目归纳未完成”；取消继续向上传播。

源码：[触发与输入](../../crates/host/a4n-orchestrator/src/fact_feedback/request.rs)、[输出合同](../../crates/platform/a4n-domain/src/fact_feedback/contracts.rs)、[采用流程](../../crates/host/a4n-orchestrator/src/fact_feedback/run.rs)、[章节同步中的失败边界](../../crates/host/a4n-orchestrator/src/chapter_analysis/application/analysis.rs)。

<a id="optimization"></a>

## 5. 反推与写作优化

### 5.1 导入反推的三类目标

共同输入先整理成 `source_artifact`：样本能解析为 JSON 时包装为 `{source_context:JSON}`，否则包装为 `{source_text:string}`。动态任务携带目标、指令和目标输出合同。手动样本与自动项目上下文可以组合，但反推不能假定看到了完整项目或样本之外的正文。

| 登记 ID | 自动上下文的主要字段 | 模型输出 |
| --- | --- | --- |
| `reverse_blueprint` | `novel_title,project_type,project_description,available_chapter_count,sampled_chapters_count,chapter_summaries,chapter_outlines,part_outlines,sample_chapters,extracted_characters,extracted_foreshadowing,formal_materials,existing_relationships,existing_blueprint`；有手动补充时增加 `user_supplied_sample`。available_chapter_count 为实际可用章节数。 | 蓝图的十个外层字段 `title,genre,style,tone,target_audience,one_sentence_summary,full_synopsis,world_setting,characters,relationships`，嵌套世界观/人物/关系见第 2 节。该反推路径的人物 `arc_stages` 和关系 `evolution` 可缺省；不允许输出已退役的全书章数和自动分部目标。 |
| `reverse_outline` | 项目标题、实际来源章号及 `summaries` 等章节材料，按显式 context limit 选取。 | `{outlines:[{chapter_number,title,summary,word_count_target?:正整数}]}`；数量须匹配来源摘要，不能误返回普通章纲生成的 `chapters`。 |
| `reverse_part_outline` | `novel_title,total_chapters,chapter_outlines,existing_part_outlines`；没有章纲时可由正文构造来源条目。 | `{parts:[{part_number,title,start_chapter,end_chapter,summary,theme,key_events,character_focus}]}`；章节范围须连续、无重叠和遗漏。 |

调用通过校验后保存带 workflow 身份和来源指纹的反推候选；正式采用另走候选应用入口，再更新目标资料及其索引。候选外层的 `workflow_run_id,target,state,warnings,applied` 等是服务结果，不是要求模型再生成的字段。仅导入或解析文件不等于已经运行这三个模型任务。

源码：[自动上下文](../../crates/host/a4n-orchestrator/src/import_reverse/context)、[样本包装](../../crates/host/a4n-orchestrator/src/import_reverse/request/payload/source_artifact.rs)、[请求上下文](../../crates/host/a4n-orchestrator/src/import_reverse/request/context.rs)、[输出 Schema 与文字合同](../../crates/host/a4n-orchestrator/src/import_reverse/request/output_contract.rs)、[调用](../../crates/host/a4n-orchestrator/src/import_reverse/execution/call.rs)、[候选与采用](../../crates/host/a4n-orchestrator/src/import_reverse/application/apply)。

### 5.2 写作优化 Agent 的每一轮

登记 ID：`content_optimization_agent_loop`、`content_optimization_chat_agent_loop`。两者共用决策执行器，final 的业务产物不同。

- **模型输入**：本轮 system 提示、权限允许的基础任务 `optimization_agent_base_task`、完成策略 `optimization_agent_rules`、按序追加且不重写的 `loop_observation` user 消息，以及 `loop_state:{step,progress:{observation_count},observations_ref}`。需要的项目正文、蓝图、人物等材料可由被授予的读取工具取得，其真实结果加入后续观察；不凭数据库可读取就宣称模型已看到。
- **每轮模型输出外层**：`thought:string,public_update?:string|null,action:think或run_tool或final,arguments:JSON对象`。非 final 回合必须有非空 public_update。
- **次数**：每个决策 step 一次模型调用，最多 32 个决策 step；工具内部若调用模型，需要另计。有效决策断点可以复用。

| action 与入口 | `arguments` 的完整外层 | 后续处理 |
| --- | --- | --- |
| `think` | `focus:string,known_facts:string[],information_gaps:string[],next_step:string`。 | 保存结构化思考观察，下一步仍由模型决策。 |
| `run_tool` | `tool:string,arguments:JSON对象`。内层参数必须符合实际授予工具的合同。 | 执行通过权限/预算校验的工具，将成功或失败 observation 追加到下一轮。模型输出工具名不等于工具已执行。 |
| `final`，分析入口 | `{issues:[{id:string,tool:string,arguments:JSON对象,description:string,severity:info或minor或major或critical}]}`，不允许额外字段；证据引用须来自本次读到的正文来源。 | 校验并物化证据，保存规范问题列表和分析回复；不能直接把不存在的原文片段当作问题证据。 |
| `final`，聊天入口 | `{reply:string}`。 | 保存最终对话回复，保留本轮工具与事件记录。 |

源码：[决策消息和 Schema](../../crates/host/a4n-orchestrator/src/optimize/agent_loop/request/envelope.rs)、[step 与完成策略](../../crates/host/a4n-orchestrator/src/optimize/agent_loop/request/step.rs)、[各 action 校验](../../crates/host/a4n-orchestrator/src/optimize/agent_loop/observations.rs)、[问题证据采用](../../crates/host/a4n-orchestrator/src/optimize/agent_loop/executor/analysis/finalization.rs)、[实际循环](../../crates/host/a4n-orchestrator/src/optimize/agent_loop/executor/analysis/execution.rs)。

### 5.3 局部正文补丁

登记 ID：`content_optimization_patch`。

- **模型输入**：完整当前正文及 hash、选中的优化问题/用户要求、权限内项目上下文；正文单独放 `optimization_patch_chapter_content` 包，项目包删除重复正文。完整正文用于原文锚点定位，不应被误认为自动只发送问题附近的几句。
- **模型输出**：`{summary:string,patches:[{patch_id,issue_id?:string|null,operation,old_text,new_text,reason,risk?:string|null}]}`。`operation` 为 `replace/delete/insert_before/insert_after`。
- **校验与采用**：检查 old_text 在原正文中的合法、唯一位置以及各操作约束，剥离已知来源标记后构造提案。返回提案时补充 `session_id,project_id,chapter_id,base_content_hash`。补丁进入 pending confirmation 不等于正式正文已修改；正式应用还要校验原文 hash 和用户/权限允许的写回动作。

源码：[输入分包](../../crates/host/a4n-orchestrator/src/optimize/patch/request.rs)、[响应与提案](../../crates/host/a4n-orchestrator/src/optimize/patch/response.rs)、[补丁字段](../../crates/host/a4n-api-contract/src/optimize.rs)、[正文匹配校验](../../crates/host/a4n-orchestrator/src/optimize/patch/validation.rs)、[应用](../../crates/host/a4n-orchestrator/src/optimize/patch/apply.rs)。

<a id="manga"></a>

## 6. 通用改编与漫画

### 6.1 章节媒介改编计划

登记 ID：`chapter_media_adaptation_plan`，共享执行器为 `WorkflowLlmOnce`。

- **模型输入**：`target,instruction,source,chapter:{number,title,content},video_reference,manga_preprocessing,previous_plan`。正文带来源短标记。漫画目标必须先有当前有效预处理，并把该产物传入；Galgame 目标不需要漫画预处理。`previous_plan` 是已有计划或 null，支持在原计划基础上更新。
- **模型输出**：`AdaptationPlanV1`，字段为 `schema_version,target,page_count?,intention,decisions[],units[]`。`schema_version` 为 `adaptation_plan_v1`；当前 `target` 类型只接受 `manga/galgame`。漫画还必须提供符合规则的页数。
- **采用与下游**：校验目标媒介、来源和所有节拍引用，保存草稿或采用文档及 revision。已采用且匹配来源的计划可以直接复用。漫画的分页、Galgame 的场景投影均依赖它；保存与采用是否同一步取决于显式入口或一键流程。

输入 `source[]` 每项为 `root_project_id,source_chapter_id,source_snapshot_id,source_snapshot_chapter_id,content_sha256`。`video_reference` 可为空；存在时为 `video_project_id?,project_title,source:同上单条来源引用,script_id,script_revision,script_sha256,units:AdaptationUnit[]`，引用已有视频剧本快照。两者都是模型读取的来源，不属于本次改编计划输出，也不代表 target 支持 video。

输出子结构：

| 类型 | 字段 |
| --- | --- |
| `decisions[]` | `description,reason,source_span_ids:string[]`。 |
| `units[]` | `id,origin,title,location?:string\|null,participants:string[],dramatic_question,objective,obstacle,entry_state,exit_state,source_span_ids:string[],beats[]`。 |
| `beats[]` | `id,kind,is_climax:boolean,origin,importance,action,reaction?:string\|null,dialogue_intent?:string\|null,entry_state,exit_state,source_span_ids:string[]`。 |
| `origin` | `source/adapted/added/historical`。 |
| `kind` | `action/dialogue/reaction/revelation/transition`。 |
| `importance` | `required/important/supporting`。 |

登记表的分支描述仍含 `video`，但当前 `AdaptationTarget` 已无该值。不能据此给章节视频增加一轮不存在的通用改编调用；当前导演和拍摄链路见第 8 节。

源码：[请求与采用](../../crates/host/a4n-orchestrator/src/media_authoring.rs)、[实际目标与完整类型](../../crates/platform/a4n-domain/src/media_authoring/contracts.rs)、[共享执行器](../../crates/host/a4n-orchestrator/src/workflow/llm_once/execution.rs)。

### 6.2 漫画原文预处理四次调用

预处理先事实抽取，再并行执行对白和视觉抽取，最后综合。并行减少等待，不减少调用次数。

| 登记 ID | 模型输入 | 模型输出 |
| --- | --- | --- |
| `manga_preprocessing_facts` | `chapter:{content:带来源标记正文},reference_assets`。 | `source_events:{events:[{event_id,type,description,participants:string[],source_span_ids:string[]}]}`；`characters:{角色键:角色定义}`。 |
| `manga_preprocessing_speech` | 同一正文、已校验 `facts`。 | `speech:{dialogues:[Dialogue],narrations:[Narration]}`。 |
| `manga_preprocessing_visuals` | 同一正文、已校验 `facts`。 | `visual_anchors:{scenes:[Scene]}` 和 `items:{items:[Item]}`。 |
| `manga_preprocessing_synthesis` | `source_events`、人物名称集合、已抽取 speech、场景的 `location,source_event_ids`、物品的 `name,first_appearance_source_event_id`。 | `comic_synthesis:{chapter_summary:string,mood_progression:string[]}`，情绪进程为 3–6 项。 |

预处理输出的完整子字段：

| 类型 | 字段 |
| --- | --- |
| 角色定义 | `name,appearance,personality,role,gender,age_description,source_span_ids:string[]`；role 为 `protagonist/antagonist/supporting/minor/background`，gender 为 `male/female/unknown`。 |
| `Dialogue` | `index,speaker,content,source_event_id,emotion,target:string\|null,is_internal:boolean,bubble_type:normal或thought`。 |
| `Narration` | `index,content,source_event_id,narration_type,position`。 |
| `Scene` | `index,location,location_en,time_of_day,atmosphere,weather:string\|null,lighting,indoor_outdoor:indoor或outdoor,description,source_event_ids:string[],source_span_ids:string[]`。 |
| `Item` | `name,description,description_en,importance,first_appearance_source_event_id,visual_features,source_span_ids:string[]`。 |

各步骤验证来源和同一事件索引。系统最终组装 `MangaPreprocessingV3:{schema_version,source_events,characters,speech,visual_anchors,items,comic_synthesis}`，没有额外的第五次综合模型调用。预处理不生成页数、改编 unit/beat 或分页；这些属于后续改编与页纲。

源码：[分阶段输入](../../crates/host/a4n-orchestrator/src/manga/pipeline/prompt/messages/preprocessing.rs)、[四阶段执行与断点](../../crates/host/a4n-orchestrator/src/manga/pipeline/run/preprocessing.rs)、[阶段类型](../../crates/platform/a4n-domain/src/manga/contracts/pipeline/preprocessing_steps.rs)、[嵌套输出 Schema](../../crates/platform/a4n-domain/src/manga/contracts/pipeline/preprocessing_schema.rs)。

### 6.3 页纲与逐页剧情内容

| 登记 ID | 模型输入 | 模型输出 | 系统负责的部分 |
| --- | --- | --- | --- |
| `manga_page_outline` | `extraction_summary:{source_events,comic_synthesis}`、已采用的 `adaptation_plan` 与固定页数。 | `schema_version:manga_page_outline_v1,opening_state:string,pages:[{page_number,goal,source_span_ids:string[],beat_refs:[{unit_id,beat_id}],exit_state}]`。 | 校验页数、页码、来源与节拍覆盖；页纲唯一持有每页分配与边界状态。 |
| `manga_page_content` | `page_number,total_pages,page_outline,entry_state,previous_page_outline,next_page_outline,adaptation_plan,chapter_summary,source_context`。source_context 按本页来源选择原文、事件及对白/旁白。 | `page_number,summary,action,reaction:string\|null,dialogue_intent:string\|null`，两个空值字段必须显式出现。 | 从页纲补入 `source_span_ids,beat_refs,entry_state,exit_state`，组成 `MangaPageContentV1`；模型不重复生成这些归属。 |

整章分页正常为 `1＋页数` 次文本调用。每页独立校验、纠正、保存断点；至多两页并发，失败时保留在途成功断点，完整分页通过后才发布最终产物。

源码：[请求](../../crates/host/a4n-orchestrator/src/manga/pipeline/prompt/messages/page_planning.rs)、[来源范围投影](../../crates/host/a4n-orchestrator/src/manga/pipeline/prompt/messages/inputs.rs)、[页纲与草稿类型](../../crates/platform/a4n-domain/src/manga/contracts/pipeline/page_planning.rs)、[分页执行](../../crates/host/a4n-orchestrator/src/manga/pipeline/run/page_slots.rs)。

### 6.4 单页改编、分镜、参考发现与绘图提示词

| 登记 ID | 模型输入 | 模型输出 |
| --- | --- | --- |
| `manga_page_adaptation_plan` | `page_number,total_pages,page_content,adaptation_beats,previous_page_content,next_page_content`。 | `visual_intent,continuity_requirements:string[],retained_details:string[],omitted_details:string[],beat_refs[]`。 |
| `manga_page_storyboard` | 本页内容、页面改编、对应改编节拍、相邻页内容、人物定义、按本页来源选择的原文/事件/对白、相关参考资产描述。 | `MangaPageV4`，完整字段见下表。 |
| `manga_page_reference_discovery` | `page_number,page_content,page_adaptation,current_page,characters,available_assets`；characters 只取本页人物定义，available_assets 为当前可用素材候选。 | `schema_version:manga_page_reference_discovery_v1,page_number,requirements:[{target_kind,target_name,description,usage}],references:[{target_kind,target_name,asset_kind,asset_id,usage}]`。 |
| `manga_page_drawing_prompt` | `current_page,page_context:{characters},reference_assets,reference_requirements,reference_images,page_content,page_adaptation`。reference_images 描述实际绑定/系统选图的槽位与用途；文本模型输入中的素材文字不自动构成视觉图片附件。 | `schema_version:manga_page_drawing_prompt_v2,page_number,image_prompt:string`。 |
| `manga_prompt_optimization` | `current_prompt:{prompt_id,page_number,dialogue_text,image_prompt}` 和用户 `instruction`。 | `{image_prompt:string}`；校验后更新目标提示词并按既有依赖规则使下游失效。 |

分镜的嵌套输出字段：

| 类型 | 字段 |
| --- | --- |
| `MangaPageV4` | `page_number,beat_refs,role,pacing,importance,reading_flow,page_goal,visual_thesis,entry_state,exit_state,dominant_panel_number,panels[]`。 |
| `panels[]` | `panel_number,beat_refs,function,size,shot_scale,camera_angle,participants:string[],composition,observable_action,reaction?:string\|null,spatial_relationship,continuity_from_previous?:string\|null,text_layers[]`。 |
| `text_layers[]` | `layer_index,kind,speaker?:string\|null,text,placement,avoid_covering:string[]`。dialogue/thought 的 speaker 必须是稳定人物名，narration/sfx 必须为 null。 |
| `beat_refs[]` | `unit_id,beat_id`，只能引用本页已分配节拍。 |
| `placement` | `top_left/top_right/upper_center/center_left/center_right/bottom_left/bottom_right/lower_center`，别名不自动改写为规范值。 |

参考需求类型为 `character/scene/object/style`。需求识别独立于素材是否存在：候选为空仍可以返回有依据的文字需求。原始 references 只选候选中的素材类型和 ID；后端补充真实图片路径、描述等，形成持久化 `MangaPageReferenceDiscoveryV1`，不会让模型编造路径。当前候选窗口最多 48 项；每目标最多两张、每页最多十二张引用。

单页绘图提示词通过后，图片生成才把实际提示词、尺寸和合法参考图送给图片 Provider。参考发现本身不生图；用户另行点击“生成参考图”直接复用图片任务，不额外调用文本模型。分镜、参考绑定、绘图提示词和成图各有版本及依赖，删除/修改上游会影响下游，不以当前图片仍存在就视为适配新计划。

运行前检查和请求预览由漫画 Worker 读取已采用的来源、阶段产物和持久断点。Worker 通过同一个认证连接提交阶段上下文，Host 使用当前请求的配置渲染模板并返回请求与指纹。模型调用和提示词设置共用同一输出合同。 [预览调度](../../crates/manga/a4n-manga-record-worker/src/manga.rs) [请求封装](../../crates/host/a4n-host-assembly/src/rpc/manga/pipeline/model_request.rs) [模型输出合同](../../crates/platform/a4n-domain/src/manga/model_output.rs)

生成与预览共用页面输入、分镜类型和候选校验。 [页面输入与绘图投影](../../crates/manga/a4n-manga-core/src/pipeline/prompt/messages) [分镜类型与枚举](../../crates/platform/a4n-domain/src/manga/contracts) [原始参考选择与路径补充](../../crates/manga/a4n-manga-core/src/pipeline/reference_discovery.rs) [逐页阶段编排](../../crates/manga/a4n-manga-record-worker/src/manga/pipeline/run/page.rs) [优化请求](../../crates/host/a4n-orchestrator/src/manga/prompt_optimization/request.rs) [参考图操作说明](manga-reference-generation.zh.md)

<a id="galgame"></a>

## 7. Galgame

### 7.1 共同来源和会话

完整流水线先为缺少当前有效改编计划的来源章节调用第 6.1 节，再由代码把计划投影为场景。场景投影不是额外一次“场景抽取”模型调用。

投影的每个场景包含 `index,origin,title,location,time_of_day,participants,summary,source_span_ids,adaptation_plan_id,adaptation_plan_revision,source_chapter_id,source_snapshot_chapter_id,chapter_number,unit_id,beats`。剧本所用章节包含 `source_snapshot_chapter_id,source_chapter_id,chapter_number,title,summary,content_hash,content,source_spans`；span 为 `id,text_anchor_id,source_snapshot_chapter_id,paragraph_index,start_offset,end_offset,text`，正文与来源经短标记编码。

完整流水线四阶段使用 system `galgame_pipeline_session`，再用独立 system 消息承载冻结的 `shared_context.adaptation_projection`；当前 user 消息包含阶段模板、输出合同和本阶段输入。共享投影作为数据使用，不应被理解为多轮工具历史，也不能把指纹里用于审计的完整 user_prompt 当成重复发送的一份消息。

### 7.2 四个模型阶段

| 登记 ID | 本次输入依赖 | 模型输出外层 | 下一步用途 |
| --- | --- | --- | --- |
| `galgame_branch_design` | 共享场景/节拍投影。 | `{choices:[Choice]}`；可以为空。 | 保存/采用分支计划，为主线与真实支线生成约束。 |
| `galgame_script_adaptation` | 带来源标记的章节，投影和 `branch_design`。 | `{scene_lines:[{scene_index,lines:[Line]}],branch_scene_lines:[{branch_id,lines:[Line]}]}`。 | 为角色演出提供全部主线/支线台词。 |
| `galgame_character_staging` | `script_adaptation` 和当前允许的 `speaker_profiles[{id,name}]`，同时保留共享投影。 | 相同主线/支线包装，行替换为 `StagedLine`。 | 绑定说话人并给每行生成在场角色状态。 |
| `galgame_visual_planning` | 场景投影和 `character_staging`。 | `{backgrounds:[{scene_index,background_note,scene_profile_id?:integer\|null,source_span_ids}],event_cgs:[{scene_index,line_index,cg_note,importance,source_span_ids}]}`。 | 系统构造正式脚本、背景和事件 CG 需求；importance 为 `normal/high/critical`。 |

关键子结构：

| 类型 | 字段与约束 |
| --- | --- |
| `Choice` | `after_beat_ref:{source_chapter_id,unit_id,beat_id},question,options:[ChoiceOption]`；每个选择点为 2–3 个选项。 |
| `ChoiceOption` | `branch_id,option_text,branch_title,branch_objective,dramatic_action,reaction,player_knowledge:string[],returns_to:{source_chapter_id,unit_id}`；返回目标必须是选择点之后的合法主线单元。 |
| `Line` | `index,origin,beat_ref:{source_chapter_id,unit_id,beat_id},line_type,speaker_name?:string\|null,text,source_span_ids:string[]`。 |
| `StagedLine` | 保留 Line 的全部字段，增加 `speaker_profile_id?:integer\|null,presentation`；不得改写上一阶段文本、支线身份或来源。 |
| `presentation` | `schema_version:galgame_line_presentation_v2,visible_cast:[VisibleCast],enter:integer[],exit:integer[],focus_character_profile_id:integer\|null,hold:boolean,player_knowledge:string[]`；focus 字段必须显式输出。 |
| `VisibleCast` | `character_profile_id,expression,pose,position,facing,layer`；position 为 `left/center/right`，facing 为 `left/right/front`，layer 为 `back/middle/front`。 |

`line_type` 为 `dialogue/narration/monologue/stage_direction`。`visible_cast` 表示该行结束后的完整在场状态，不只是本行变化；enter/focus 必须引用在场角色，exit 中的角色不能仍在 visible_cast。`origin` 沿用 source/adapted/added/historical，新增内容不能伪造正文来源。

正式保存的行文档会额外组合 CG、转场、分支和返回节点等字段；`galgame_line_presentation_v3` 的数据库文档外层不是本次演出模型要求的 `presentation_v2` JSON。最后的 `PersistScript` 和 `AssetGeneration` 阶段分别保存脚本、登记资产生成意图；登记意图不等于已调用图片模型。

源码：[流水线](../../crates/host/a4n-orchestrator/src/galgame/pipeline/run/pipeline/orchestration.rs)、[计划准备](../../crates/host/a4n-orchestrator/src/galgame/pipeline/run/pipeline/preparation.rs)、[场景投影](../../crates/host/a4n-orchestrator/src/galgame/pipeline/run/pipeline/early_stages/scene.rs)、[会话消息](../../crates/host/a4n-orchestrator/src/galgame/pipeline/run/llm/stage/preparation.rs)、[各阶段输入](../../crates/host/a4n-orchestrator/src/galgame/pipeline/prompt/messages.rs)、[响应类型](../../crates/host/a4n-orchestrator/src/galgame/pipeline/json/contracts)、[演出与持久文档类型](../../crates/platform/a4n-domain/src/galgame/presentation.rs)。

### 7.3 来源变化后的单场重生成

这是共享三个业务 ID 的另一条调用路径，不能从完整流水线的公共 system 会话直接推断它的输入范围：

1. `galgame_script_adaptation` 通过 `WorkflowLlmOnce` 接收目标场对应章节、场景/节拍投影和保留的分支约束，结果必须只覆盖目标场。
2. `galgame_character_staging` 接收该场的新剧本和允许人物档案，补齐说话人与逐行演出。
3. `galgame_visual_planning` 接收该场投影和新演出结果，生成对应背景/CG 规划。

三个调用键分别带 `source_sync.scene.<scene_id>.script_adaptation/character_staging/visual_planning`，各自保存断点。采用时校验目标场、来源和现有脚本关系，不能把未选其他场景一并覆盖。分支设计的合法既有结果可复用，不固定追加第四次调用。

源码：[单场重生成请求和校验](../../crates/host/a4n-orchestrator/src/galgame/pipeline/run/regeneration/stages)、[共享单次执行器](../../crates/host/a4n-orchestrator/src/workflow/llm_once/execution.rs)。

<a id="video"></a>

## 8. 导演、拍摄剧本与视频提示词

### 8.1 导演镜头段变化描述

登记 ID：`chapter_visual_plan`，实际模板为 `director_segment_prompt`。这是为已有镜头段生成一份文字候选，不会由一次调用生成整份导演时间线。

- **模型输入**：稳定包 `director_scene_context` 的 `chapter_title,chapter_summary,scenes`；当前镜头包的 `duration_ms,existing_prompt,scene_binding,keyframes[{relative_at_ms,label,description}],explicit_end_frame:{relative_at_ms,description}|null,user_description`。existing_prompt 仅在与本次描述不同时提供，尾帧约束按该段是否显式使用终点图片决定。
- **模型输出**：纯文本变化描述，不是 JSON 方案；拒绝空文本和超过 100,000 字符的结果。
- **采用与下游**：保存候选的 `record_id,source_chapter_id,plan_revision,plan_sha256,segment_id,prompt,user_description,model`，并继续受方案版本和用户采纳约束。手工/Agent 编辑方案、校验和正式确认是确定性业务操作，不额外默认调用该文本模型。

源码：[输入与候选保存](../../crates/host/a4n-orchestrator/src/chapter_visual_plan/generation.rs)、[导演编辑行为](director-native-editing.md)。

### 8.2 拍摄剧本的单元与逐镜头调用

前置输入为当前来源正文、已确认导演计划及其投影、相关场景档案和可复用旧剧本。系统先从 confirmed 计划生成全章骨架，锁定单元/镜头身份、顺序、时长、关键帧和场景绑定；骨架生成没有额外模型调用。

三个模型阶段共用章节号/标题/摘要/导演意图、当前单元来源片段和相关场景资料；每次另外发送以下专属包：

| 登记 ID | 本次专属输入 | 模型输出 |
| --- | --- | --- |
| `chapter_screenplay_layout_unit` | `shooting_layout_skeleton`：骨架、当前 `locked_visual_unit`、`previous_unit_end,next_unit_start`；指令限定目标 `narrative_unit_index`。 | `schema_version,narrative_unit_index,source_span_ids,transition_contracts,title,slugline,participants,dramatic_question,scene_objective,scene_obstacle,entry_state,exit_state`。 |
| `chapter_screenplay_unit_adaptation` | `shooting_screenplay_layout_unit:{unit,locked_visual_unit,allowed_source_span_ids,allowed_user_addition_ids}`。 | `schema_version,narrative_unit_index,performance_facts:[PerformanceFact]`。 |
| `chapter_shooting_design_unit` | `shooting_visual_design_input:{screenplay_plan_unit,locked_visual_unit,target_shot,required_performance_facts}`，只取当前镜头的事实。 | 一份 `ShootingSceneV2`，其中 `shots` 必须且只能包含目标镜头一项。不是一次调用生成整个单元的所有镜头。 |

`PerformanceFact` 包含 `fact_index,shot_id,source_span_ids,user_addition_ids,actor?,objective,obstacle,visible_action,reaction?,dialogue_intent?,entry_state,exit_state,required:boolean`。正文来源与导演新增事实 `director:<segment_id>` 分开校验，至少有一种合法依据，不能互相冒充。

最终镜头设计输出的完整结构：

| 类型 | 字段 |
| --- | --- |
| `ShootingSceneV2` | `scene_index,scene_identity,sequence_index,narrative_unit_index,timeline_position,intercut_group_id?,editing_mode,transition_contracts,title,slugline,location?,time_of_day?,participants,focal_character?,source_span_ids,visual_narrative_unit_id?,user_addition_ids,dramatic_question,scene_objective,scene_obstacle,relationship_before,relationship_after,audience_knowledge_before,audience_knowledge_after,withheld_information,viewpoint,spatial_continuity,sound_strategy,entry_state,exit_state,shots`。 |
| `transition_contracts[]` | `to_narrative_unit_index,transition_type,preserved_action?,preserved_sound?,preserved_knowledge:string[],required_cut_point?`。 |
| `viewpoint` | `mode,anchor_character?,information_strategy`。 |
| `spatial_continuity` | `continuity_intent,primary_axis?,screen_direction?,reorientation_strategy?`。 |
| `shots[]` | `shot_index,shot_id,title,source_span_ids,visual_shot_id?,planned_start_ms?,planned_end_ms?,user_addition_ids,visual_constraints?,coverage,narrative_purpose,subject,shot_size,camera_angle,camera_height,lens_intent,camera_movement,composition,spatial_anchors:string[],blocking,performance_beats,dialogue_cues,sound,camera_start_state,camera_end_state,start_state,end_state,transition_in,transition_out,continuity_requirements:string[]`。 |
| `blocking` | `start,movement,end`。 |
| `performance_beats[]` | `beat_index,beat_id,source_span_ids,user_addition_ids,actor?,objective,obstacle,visible_action,reaction?,expression?,gaze?,pose_or_movement?,dialogue_intent?,audience_question,answer_or_delay,knowledge_delta:string[],relationship_delta?,spatial_change?,entry_state,exit_state,required:boolean`。 |
| `dialogue_cues[]` | `beat_id,speaker,line_or_intent,listener_reaction?`。 |
| `sound` | `dialogue,environment,effects,music,silence`，均为字符串数组。 |
| `visual_constraints` | 与已确认导演镜头投影一致的 `VisualSegmentProjectionV3:{frame:{width,height},segment_id,title,start_ms,end_ms,prompt,scene_binding,keyframes,end_frame?}`；keyframe 为 `id,at_ms,label,image_id?,description,reference_image_ids`。不是模型可以任意重写的一套镜头时间线。 |

`scene_binding` 为 `{kind:"scene",scene_profile_id}` 或 `{kind:"transition",from_scene_profile_id,to_scene_profile_id}`，分别约束单场景和跨场景镜头。

局部重生成可以复用有效布局；完成单元增量保存后才继续。整章从零生成正常为 `2×单元数＋镜头数` 次，系统合并镜头与场景、补锁定身份和剧本引用，不再调用一次整章“总装模型”。

源码：[公共上下文](../../crates/host/a4n-orchestrator/src/shooting_script/context.rs)、[布局](../../crates/host/a4n-orchestrator/src/shooting_script/generation/screenplay/layout.rs)、[表演事实](../../crates/host/a4n-orchestrator/src/shooting_script/generation/screenplay/adaptation.rs)、[逐镜头设计](../../crates/host/a4n-orchestrator/src/shooting_script/generation/design.rs)、[阶段输出](../../crates/host/a4n-orchestrator/src/shooting_script/contracts.rs)、[剧本完整类型和枚举](../../crates/platform/a4n-domain/src/shooting_script/contracts.rs)、[导演约束投影](../../crates/platform/a4n-domain/src/chapter_visual_plan/contracts_v3.rs)。

### 8.3 共享视频片段规划

登记 ID：`chapter_video_segment_plan`。输入来自当前有效拍摄剧本的执行投影，不直接用一句故事梗概代替镜头设计。

- **模型输入**：当前导演镜头、相关原文片段、剧本执行投影中的场景/人物/空间/表演节拍/镜头/声音约束、项目上下文、风格和输出语言。按目标镜头限定 source_shot_id、可覆盖节拍和来源，不将所有已完成镜头重新要求模型规划。
- **模型输出**：`{segments:[{source_shot_id,covered_beat_ids:string[],title,scene_summary,blocking_summary,spatial_anchors,emotion_action_goals,video_intent,emotional_arc,performance_plan,material_coverage}]}`。当前逐镜头合同要求本次对应的有效目标项。
- **采用与下游**：代码根据锁定导演信息补充片段身份、序号、时间、画幅、参考图片和来源，形成共享 `VideoSegmentPlanV2`；帧提示词与最终视频提示词读取同一计划，不能各自重新分段。

模型输出中的嵌套结构：

| 字段 | 子字段 |
| --- | --- |
| `spatial_anchors[]` | `anchor,usage`。 |
| `emotion_action_goals[]` | `character,emotion,visible_action`。 |
| `video_intent` | `hook,audience_effect,rhythm,visual_priority`。 |
| `emotional_arc` | `start,turn,end,function`。 |
| `performance_plan` | `movement_path,body_performance,gaze_and_hands,pause_or_reaction,camera_relationship,time_blocks,action_script`。 |
| `time_blocks[]` | `start_sec,end_sec,camera,subject_action,continuity_target`。 |
| `action_script[]` | `character,body,movement,hands,gaze,timing`。 |
| `material_coverage` | `required_entities:string[],missing_or_weak_references:string[],risk_note`。 |

持久化片段额外包含 `director_constraints,schema_version,segment_number,segment_index_in_shot,shot_segment_count,transition_to_next,source_span_ids,duration_secs,aspect_ratio,reference_image_ids`；转场结构为 `transition_type,editing_mode,preserved_action?,preserved_sound?,required_cut_point?`。这些额外字段不能误列为本轮模型必须全部输出的字段。

源码：[逐镜头规划](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/staged_segment_plan/shots.rs)、[原始响应类型](../../crates/host/a4n-orchestrator/src/video/prompts/json/contracts.rs)、[共享执行与片段合同](../../crates/video/a4n-video-contract/src/contracts.rs)。

### 8.4 帧、分镜和最终视频提示词

共同输入来自选定共享片段及执行配方，包含当前片段/镜头约束、来源、风格、提示词输出语言、时长与画幅、合法参考素材和当前模式需要的帧资料。原文按目标范围提供，具体前后边界按模式单独处理。

规划及帧阶段可附带 `video_project_context`，包含蓝图、人物及人物选择范围。最终四种视频提示词调用改用精简任务：manifest 的 `project_context=None,previous_outputs=[]`，保留正文来源包，在动态 user 中仅携带当前需要的计划和前序结果。

最终任务的共同外层为 `task,chapter,previous_steps:{focused_chapter_video_segment_plan,previous_completed_shot},current_segment,reference_asset_summaries,constraints,output_contract`。边界帧、首帧和 Chat-video 模式另带 `input_frames`，分镜视频模式另带 `storyboard_frame`。其中 chapter 是轻量章节投影，不能理解为重新附加全部项目记录。

这份最终任务还经过公共字段投影，递归删除 `source_span_id,source_span_ids,key_source_span_ids,source_span_range,reference_image_ids,reference_binding,image_id,asset_id,source_id,candidate_label,source_display_label,display_label,display_order,project_id,profile_id`；`dialogue_beats` 改名 `dialogue_cues`，每项只保留 `speaker,line,delivery,visible_action,listener_reaction,timing`。删除仅针对这份任务 JSON 的上述字段，其他包仍按各自构造器提供来源；`source_shot_id` 等未列入删除集合的身份不会因此消失。

| 登记 ID | 本次特有输入和次数 | 模型原始输出 |
| --- | --- | --- |
| `chapter_video_frame_prompts` | 边界帧模式，以及显式请求的 Chat-video 首尾帧：当前待生成边界帧号、共享计划、此前边界帧描述及对应图片状态。每个待生成边界帧一轮。 | `{frames:[StaticFrame]}`。 |
| `chapter_video_first_frame_prompts` | 初始首帧提示词：选定计划首个片段的相关原文、片段规划、章节摘要/分析、素材、风格、语言和画幅；以 first_frame 批次执行。 | `{frames:[StaticFrame]}`。 |
| `chapter_video_storyboard_prompts` | 当前视频单元、共享片段、分镜规格与参考素材；逐单元生成一份分镜。 | `{frames:[StoryboardFrame]}`。 |
| `chapter_video_prompt` | 边界帧模式：目标片段、相应起止帧、连续性、导演约束和参考素材。每个目标片段一轮。 | `{shots:[VideoShotDraft]}`。 |
| `chapter_video_first_frame_video_prompt` | 首帧链的当前片段、首帧及适用的连续性来源，不能忽略前段尾帧依赖。 | `{shots:[VideoShotDraft]}`。 |
| `chapter_video_storyboard_video_prompt` | 当前片段、对应分镜图描述/分格与执行约束。 | `{shots:[VideoShotDraft]}`。 |
| `chapter_video_chat_prompt` | Chat-video 模式：当前共享片段和允许的多图参考及其用途，不要求先执行边界帧生成。 | `{shots:[{title,scene_summary,chat_prompt,negative_prompt}]}`。 |

原始输出子结构：

| 类型 | 模型必须输出的字段 |
| --- | --- |
| `StaticFrame` | `title,scene_summary,frame_prompt,blocking_state:非空JSON,lighting_state:非空JSON,negative_prompt`。 |
| `StoryboardFrame` | StaticFrame 的全部字段，加 `storyboard_panels:[{panel_index,moment,visual_goal,composition,continuity_note}]`。 |
| `VideoShotDraft` | `title,scene_summary,visual_prompt,motion_prompt,negative_prompt,dialogue_cues:[{speaker,line,delivery,visible_action,listener_reaction,timing}]`；每个对白字段须满足对应非空合同。 |

帧号、片段号、时长、画幅、segment_numbers 和真实 reference_image_ids 由当前执行目标/共享计划补齐。最终持久化视频提示词还会从共享计划派生 `self_contained_context,start_state,end_state,transition_in,blocking_plan,lighting_plan,emotion_action_beats,dialogue_beats,cinematography_plan,temporal_beats,reference_binding,continuity_check` 等结构；这些是代码投影，不代表模型又输出或又审查了一遍。

每个阶段保存独立调用断点及已发布产物。恢复或预览读取有效结果时不请求模型；新增帧/片段只补对应目标。先生成文本提示词，也不表示图片或视频媒体已生成。

源码：[模式规格](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/generation_spec.rs)、[边界帧循环](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/frame_chain/boundary_workflow/execution.rs)、[首帧](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/frame_chain/first_frame_workflow.rs)、[逐单元分镜](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/frame_chain/storyboard_workflow/generation.rs)、[最终提示词调用](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/video_chain/unit_execution/draft.rs)、[最终上下文装配](../../crates/host/a4n-orchestrator/src/video/prompts/context/ledger/manifest.rs)、[任务公共字段投影](../../crates/host/a4n-orchestrator/src/video/prompts/context/public_context.rs)、[原始输出](../../crates/host/a4n-orchestrator/src/video/prompts/json/contracts.rs)、[Chat-video 原始输出](../../crates/host/a4n-orchestrator/src/video/prompts/json/chat_prompts/contracts.rs)、[派生字段](../../crates/host/a4n-orchestrator/src/video/prompts/json/derived_fields)。

### 8.5 插入片段草稿与提示词优化

| 登记 ID | 模型输入 | 模型输出及采用 |
| --- | --- | --- |
| `chapter_video_inserted_segment` | 章节摘要/原文摘录、时间线 ID/revision 和插入位置、前后条目、用户要求、风格、输出语言、所选与允许时长、画幅、guidance mode、连续性视频和参考图、配方约束。 | `title,scene_summary,visual_prompt,motion_prompt,negative_prompt`；校验并保存插入片段候选/调用断点，受时间线版本与前后条目约束，不允许请求期间变化后覆盖旧位置。 |
| `chapter_video_prompt_optimization` | 原提示词记录、`prompt_kind,prompt_output_language`、用户优化指令及目标类型的输出规则。 | `visual_prompt:string,motion_prompt:string\|null,negative_prompt:string\|null`，三键都必须存在；各 prompt kind 再检查可空规则，保存前继续校验下游依赖和来源版本。 |

插入片段的实现与恢复路径保留在该基线；当前界面/命令是否展示相应入口还取决于调用合同和时间线状态，不能把“登记了该模型任务”当成所有项目都必经此步。

源码：[插入片段调用](../../crates/host/a4n-orchestrator/src/video/prompts/generation/frame_prompts/inserted_segment.rs)、[草稿类型](../../crates/host/a4n-orchestrator/src/video/prompts/json/contracts.rs)、[优化与类型校验](../../crates/host/a4n-orchestrator/src/video/prompts/optimization.rs)。

<a id="assets"></a>

## 9. 人物图像、图片评估与画布文本

### 9.1 立绘提示词的两个调用入口

登记 ID：`portrait_prompt`。初始人物图像工作流和独立提示词生成复用相同 builder，但各有实际调用与断点入口，不能因为登记表只列一个 owner 就漏掉另一条路径。

| 路径 | 模型输入 | 模型输出与下游 |
| --- | --- | --- |
| 初始人物三视图/拆解图 | system `character_portrait_generation`；稳定包 `portrait_profile_project_context` 的 `profile_name,appearance,gender,age,personality,background,profile_context,project_context`；动态类型/风格/表情及图片布局要求。该入口使用 FullBody，用户 style/pose 按工作流合并。 | 纯文本绘图提示词，经校验与断点保存后，交给图片 Provider 生成初始立绘。 |
| 独立或后续提示词生成 | 相同公共包；动态 `character_name,portrait_type,profile_context,project_context,art_style,expression,existing_portrait_count`，并包含 `image_goal,required_views,breakdown_sections,layout_spec,detail_focus,composition_constraints,detail_policy,negative_constraints` 等设定图约束。 | 同样为纯文本，独立返回或保存提示词；是否随后生图由外层操作决定。 |

`portrait_type` 支持 FullBody/HalfBody/Face/Chibi 对应的类型描述。`profile_context` 和 `project_context` 在动态任务中引用稳定包，避免重复发送。已有立绘数量不等于发送了已有图像像素；真正的参考图附件属于后续图片请求。

`profile_context` 只投影有内容的 `base_attributes,current_state,character_arc,voice_fingerprint`。`project_context` 来自蓝图的 `title,genre,style,tone,target_audience,one_sentence_summary,world_setting`，空值省略；没有蓝图时为空对象。初始按人物名生成的入口传入 FullBody、合并后的 style/pose、表情和已有立绘数；独立按档案生成提示词的入口传入所选 portrait_type，art_style/expression/existing_portrait_count 均为空。

提示词拒绝空白、JSON/数组、Markdown 标题/围栏和残留 think 内容。已有提示词或有效完成断点可直接使用；重生立绘、年龄变体等操作不能一概算成“文本＋图片”两次，须看外层是否要求生成新提示词。

源码：[共同请求](../../crates/host/a4n-orchestrator/src/portrait/prompt_generation/request.rs)、[动态 payload](../../crates/host/a4n-orchestrator/src/portrait/prompt_generation/payload.rs)、[两个入口的参数准备](../../crates/host/a4n-orchestrator/src/portrait/application/request.rs)、[人物投影与布局约束](../../crates/platform/a4n-domain/src/character/portrait.rs)、[项目投影](../../crates/platform/a4n-db/src/character/portrait/prompt_context.rs)、[初始入口](../../crates/host/a4n-orchestrator/src/portrait/application/workflow.rs)、[独立入口](../../crates/host/a4n-orchestrator/src/portrait.rs)、[外层图像操作](../../crates/host/a4n-orchestrator/src/portrait/application/execution.rs)。

### 9.2 图片视觉评估

登记 ID：`image_analysis`，运行追踪 workflow 为 `agent_image_read`。

- **业务输入**：`project_id,image_ids[],chapter_id?,instruction?`。一次最多 4 张；先校验权限、项目/章节归属、数据目录路径、图片扩展名与真实字节格式。单图不超过 8 MiB，总量不超过 16 MiB。
- **模型输入**：视觉质量检查 system、用户指令或默认构图/主体/生成缺陷/连续性评估要求，以及真实 `vision_images[{media_type,data_base64}]`。本调用有实际像素，区别于只发送素材 ID/提示词的业务阶段；没有自动附带整份剧本或相邻片段。
- **模型输出**：文字分析，经过终态与文本校验后截取最多 20,000 字符。应用返回 `{project_id,image_ids,analysis}`，不是模型再生成这些身份字段。
- **副作用**：评估本身不重生图片或修改绑定；Agent 若决定重生成，需另外调用生成工具。

源码：[读取与模型请求](../../crates/host/a4n-runtime/src/actions/image_records/reading.rs)、[边界合同](../../crates/host/a4n-api-contract/src/image_read.rs)。

### 9.3 画布文本素材 AI 草稿

登记 ID：`canvas_text_asset_draft`。

- **业务输入**：项目身份、可选 `llm_config_id`、`instruction`，以及成对提供的 `source_asset_id/source_version`。有来源时按确切版本读取素材正文，不使用“最新版本”偷偷替换。
- **模型输入**：固定媒体文本助手 system；user 为“指令＋可选参考素材正文＋只返回正文”。没有额外的大纲、蓝图或全画布自动读取。
- **模型输出**：纯文本；应用校验后返回 `{content}` 草稿。是否保存为正式文本素材另由用户操作决定。

源码：[请求、预览和返回](../../crates/host/a4n-runtime/src/actions/canvas_workflow/text_asset_draft.rs)。

### 9.4 画布 LLM 文本节点

登记 ID：`canvas_text_generation`。

- **业务输入**：图/节点/工作流身份，上游已连接文本或明确素材版本，节点 `instruction,output_kind,temperature?,max_tokens?,llm_config_id?`。
- **模型输入**：固定文本转换 system；`canvas_upstream_text:{text}`、`canvas_node_config:LlmTextNode:{output_kind,instruction}` 两个必需包；动态任务只引用这两个包并要求输出可直接交给下游的纯文本。其他未连接节点不自动进入请求。
- **模型输出**：转换后的纯文本，经过文本校验后作为 `transformed_text` 等调用结果/断点保存。外层再创建文本生成规格、提示词产物并更新节点 artifact，供下游节点读取；数据库产物 ID 不由模型生成。
- **确定性相邻节点**：`RenderTextNode` 只是模板替换 `{{context}}`，不是 LLM 节点；裁剪、拼接、抽帧、导出也不因此额外调用文本模型。画布生图/视频节点使用下一节相同媒体 Provider。

源码：[节点输入与模板节点区别](../../crates/host/a4n-orchestrator/src/canvas/text_generation/input.rs)、[实际请求](../../crates/host/a4n-orchestrator/src/canvas/text_generation/request.rs)、[执行、断点与产物](../../crates/host/a4n-orchestrator/src/canvas/text_generation/execution.rs)。

<a id="agent"></a>

## 10. 通用 Agent

### 10.1 每个主回合的模型输入

主调用在 [engine/loop.rs](../../crates/agent/a4n-agent-runtime/src/engine/loop.rs)。同一循环支持原生工具协议和 JSON 兼容协议；登记 ID `agent_json_compat` 只标识后者的结构化合同，不代表前者不存在。

| 输入部分 | 实际内容 |
| --- | --- |
| system | 当前角色/能力域、资源 scope、执行模式、协议规则、工具使用与完成约束、Skill 元数据目录；根据运行事实补充未结束委派、在途执行和当前阶段。 |
| 已有摘要 | 经过验证的 `AgentContextSummary`，明确 covered watermark；不能把摘要覆盖后的原始历史重复算作另一份自动完整上下文。 |
| 消息历史 | 当前用户请求、未被摘要覆盖的 user/assistant/tool 消息、完整工具调用及其结果；按完整调用/结果批次预算拟合，保留当前任务与最新纠正。 |
| 工具目录 | 当前实际授予并完成 schema 构造的工具；原生模式放 `tools[]`，兼容模式放协议 system 文本中。工具发现/读取返回的后续结果才进入对话。 |
| 预算与控制事实 | 本 run 的步骤、token、时长等预算及当前需要完成的真实任务状态；不是让模型自行决定已经获得某项权限。 |

主回合 `ChatRequest.context_manifest_json=None`，历史由 Agent Runtime 自己投影，避免普通单 user manifest 再覆盖旧用户指令。业务资料、项目记忆和 Skill 正文通过工具按需读取；存在于系统数据库不表示每轮自动全量发送。

### 10.2 两种输出协议

| 协议 | 模型输出 | 后续输入与执行 |
| --- | --- | --- |
| `native_tool_calling` | 正常非空最终文本，或 `tool_calls[{id,name,arguments:对象,stream_index?,provider_metadata?}]`，可伴随说明文本。原生调用 ID 必须非空且唯一。 | Runtime 校验并执行工具，持久化 assistant 调用和对应 tool 结果；下一轮把结果送回。模型的 tool call 不是工具执行回执。 |
| `json_compat`，登记 ID `agent_json_compat` | 严格 JSON `{action,arguments}`。think 的 arguments 为 `{thought,public_update}`；run_tool 为 `{tool,arguments:对象}`；final 为 `{reply}`。 | 解析为统一决策，使用同一权限、预算、审批、执行和事件链；禁止响应同时混入原生 tool_calls。 |

通用 Agent 的兼容协议没有写作优化 Agent 外层的 `thought/action/public_update/arguments` 结构，不能把两份 JSON 合同混用。原生工具回合允许的真实参数由授予工具的 schema 决定，不是对所有工具使用一个通用参数对象。

委派会产生子 run 及其自身模型回合，消耗对应预算；审批、读取控制面和接受/要求修订本身不自动增加一个“审核模型调用”。主 Agent 完成文本也不代替子任务真实产物的显式验收。恢复已经成功的 execution 时可以复用持久结果。

源码：[system 组装](../../crates/agent/a4n-agent-runtime/src/engine/prompt.rs)、[历史投影](../../crates/agent/a4n-agent-runtime/src/engine/history.rs)、[协议配置与解析](../../crates/agent/a4n-agent-runtime-contract/src/protocol.rs)、[执行与预算主循环](../../crates/agent/a4n-agent-runtime/src/engine/loop.rs)。

### 10.3 历史压缩

登记 ID：`agent_context_summary`。

- **触发**：历史无法完整放入主回合预算等需要压缩的情况；不能固定算成每轮 Agent 都有一次。
- **模型输入**：专用摘要 system 和 JSON `{previous_summary,current_request:[{message_id,content}],messages:[{message_id,message,execution_id}],covered_through_sequence}`。message 仍是包含角色/工具关联的 `ChatMessage`；只选择尚未覆盖、能按完整工具批次放入预算的连续历史前缀，保留最近批次给主回合。
- **模型输出**：`schema_version:2,current_goal:string,constraints:string[],decisions:string[],facts_resources:string[],completed:string[],pending:string[],tool_state:string[],covered_through_sequence:integer`。每个数组最多 64 项，每项最多 4,000 字符；watermark 必须等于本次输入边界。
- **采用与下游**：校验后保存摘要与覆盖位置，下一回合使用新摘要和未覆盖历史。摘要失败保留原始消息，不把未知/失败改写为已完成；摘要 execution 的成功回放也可以省去新请求。

源码：[摘要输入批次](../../crates/agent/a4n-agent-runtime/src/engine/history.rs)、[模型调用与采用](../../crates/agent/a4n-agent-runtime/src/engine/context.rs)、[完整输出类型](../../crates/agent/a4n-agent-runtime-contract/src/snapshots.rs)。

<a id="media"></a>

## 11. 图片与视频的实际模型调用

这些调用使用媒体生成合同。即使某个后端也请求 `/chat/completions`，它仍是图片或视频生成，不应再次计入上面的聊天业务 ID。

### 11.1 图片业务如何汇聚到同一请求

| 业务入口 | prompt 与参考资料来源 | 图片成功后的用途 |
| --- | --- | --- |
| 普通场景图/直接生图 | 用户已有 prompt、尺寸和模型配置。 | 保存通用图片素材。 |
| 漫画页面成图 | 当前有效页面 `image_prompt`，系统/用户已保存参考绑定。 | 保存图片并关联目标页面；不覆盖错误版本的页面。 |
| 漫画需求参考图 | 已保存需求的名称、描述、用途和合法参考图，代码组合 prompt。 | 保存 `chapter_reference`，校验页面版本和容量后绑定；不再调用文本模型。 |
| 导演图片点 | 当前点描述、所属镜头/场景、画幅、用户描述和参考图，代码组合 prompt。 | 保存导演候选/素材，继续受方案 revision/hash 约束。 |
| 物品/场景档案图 | 当前正式档案的视觉、材质/空间、风格模板及用户样式要求，确定性组装。 | 保存档案相关图片。模板渲染本身不是模型推理。 |
| 人物立绘与变体 | 第 9.1 节产出的提示词或已有合法提示词，按操作附加参考图/年龄等约束。 | 保存 portrait 及主图等关联；文本调用与图片调用分别计量。 |
| Galgame 背景/CG/表情 | 已保存视觉需求、相关模板/参数和允许素材。背景/CG 模板渲染后直接生图；人物操作复用人物图像链路。 | 回写目标 generation spec、素材和脚本绑定。 |
| 画布图片节点 | 当前连接的提示词、节点尺寸和允许参考图。 | 更新该节点 artifact，供下游读取。 |
| 批量图片 | 对每个已校验 item 执行相应生成路径。 | 逐项保存成功结果与失败状态，不因某项成功就宣称全部成功。 |

统一 `ImageGenerationRequest` 的完整字段为 `prompt:string,width:positive integer,height:positive integer,model:string,reference_images:[{label:string,data_uri:string}]`。尺寸、模型、参考图身份与真实字节在请求边界验证；没有独立通用 negative_prompt 字段，需要的负面约束已在 prompt 中。

**所有六种图片后端：**

| 后端 ID | 实际请求编码 | 原始结果如何采用 |
| --- | --- | --- |
| `openai-compatible-image` | `/images/generations` JSON：`model,prompt,n:1,size`；不接受参考图。 | 解析图片 URL 或 base64，下载/解码并验证实际图片字节。 |
| `openai-compatible-image-edit` | 有参考图时 `/images/edits` multipart：`model,prompt,size` 与一个或多个真实图片文件，提示词保留参考标签和顺序；无参考图时使用文字生图接口。 | 同一图片结果合同。 |
| `openai-chat-image` | `/chat/completions`：`model,stream:false,modalities:[image,text],n:1,size,messages`；user 包含 prompt/尺寸说明和按序 image_url parts。 | 从消息图片内容解析 URL/base64，再验证字节，不能把纯文本回复当图片。 |
| `cliproxy-image` | 无参考时生成 JSON，含 `model,prompt,n,size,response_format,resolution,aspect_ratio?`；有参考时 `/images/edits` JSON，发送 `image` 或 `images[]` 数据 URL。最多 3 张编辑参考。 | 解析真实图片结果并校验；模型返回的 URL 仍要下载为有效媒体。 |
| `stable-diffusion` | `/sdapi/v1/txt2img`：`prompt,width,height,steps:20,batch_size:1,n_iter:1,seed:-1,sampler_name`；有模型时使用 checkpoint override。拒绝参考图。 | 读取 `images[0]` base64 并验证格式。 |
| `comfyui` | 提交 `{client_id,prompt:workflow}`：checkpoint、正向 prompt、空负向编码、latent 尺寸、KSampler、VAE decode、SaveImage；使用内置文本生图工作流，拒绝参考图。 | 依 prompt_id 等待 history，读取输出图片信息并取得真实字节。轮询不是另一轮图片生成。 |

进程内结果为 `ImageGenerationResult:{bytes,format,model}`，Sidecar 对应 `ImageGenerationOutput:{bytes_base64,format,model}`。业务层校验媒体后保存文件、尺寸和身份记录，再提交页面/档案/节点关联。上传图片复用媒体与归属校验，但没有生成模型请求。

源码：[图片 Host 操作](../../crates/host/a4n-api-contract/src/image_generation.rs)、[图片统一请求/Sidecar 输出](../../crates/image/a4n-image-contract/src/lib.rs)、[Provider 结果](../../crates/image/a4n-image-provider-contract/src/lib.rs)、[六个适配器](../../crates/image/a4n-image-providers/src)、[业务执行与保存](../../crates/host/a4n-orchestrator/src/media/image/generation/execution.rs)、[Galgame 资产 Host](../../crates/host/a4n-runtime/src/actions/galgame_records/asset_generation/mod.rs)。

### 11.2 视频模型请求的完整合同

章节视频、参考媒体视频和画布视频最后汇聚为：

```text
VideoGenerationRequest {
  prompt: string,
  negative_prompt: string | null,
  width: positive integer,
  height: positive integer,
  duration_secs: positive integer,
  fps: positive integer,
  model: string,
  media: VideoMediaInput
}

VideoMediaInput =
  {type: "none"}
  | {type: "frames", first: Source, last: Source | null, references: Source[]}
  | {type: "references", images: Source[], videos: string[], audio: string[]}
```

进程内适配时 Source 为实际可用的字符串来源；Sidecar 入口还支持 `{source:"url",url}` 或 `{source:"artifact",artifact}`。Host 图片 artifact 携带项目/用户归属、hash、大小和受控本地路径，Sidecar 按合同读取或转换后才送往 Provider；不是把本机文件路径当成供应商能读取的公网 URL。

输入来自当前 prompt record、执行配方、允许时长/尺寸和真实绑定媒体。首帧、尾帧、参考图、参考视频/音频的组合必须被后端能力支持；尾帧不能脱离首帧存在。首帧串联所需的前段尾帧由已完成视频读取/抽取，抽帧本身不是新的生成模型调用。

### 11.3 所有六种视频后端

| 后端 ID | 实际请求的主要字段与编码 | 支持边界 |
| --- | --- | --- |
| `openai-compatible-video` | JSON `model,prompt,negative_prompt,width,height,duration_secs,fps,reference_image_urls,response_format:b64_json`，有首尾帧时另带 `image:{url},last_frame:{url}`。 | 异步任务；支持尾帧及所声明图片输入，fps 参数有效。 |
| `newapi-video` | JSON `model,prompt,duration,size,aspect_ratio?,negative_prompt?,image?`。 | 异步任务；单个 image 仅作首帧，不接受尾帧或素材参考图。 |
| `gemini-veo-video` | `instances:[{prompt,image?,lastFrame?,referenceImages?}],parameters:{sampleCount:1,durationSeconds,resolution,aspectRatio?,negativePrompt?}`，图片转换为该协议所需形式。 | 长运行 operation；最多 3 张素材参考图，支持首尾帧，不支持参考视频/音频。 |
| `seedance2-video` | `model,prompt,seconds,size`，可增加 `first_frame_image,last_frame_image,input_reference[]`；负面约束并入 prompt。参考图/视频/音频按该模式输入。 | 异步任务；后端时长为 4–15 秒，支持参考视频和音频。 |
| `cliproxy-openai-video` | 根据已选择路由使用 `seconds` 或 `duration`、`size?`、`aspect_ratio?,resolution`，首帧用 `input_reference:{image_url}` 或 `image:{url}`，素材图用 `reference_images:[{url}]`；负面约束并入 prompt。 | 异步任务；不支持尾帧，首帧与素材参考图不能同时传；最多 7 张素材图，带素材图时最多 10 秒；含负面约束的最终 prompt 最多 4096 个 UTF-8 字节。 |
| `openai-chat-video` | `/chat/completions` 的 `model,modalities:[video,text],n:1,size,duration_secs,fps,negative_prompt,reference_image_urls,image?,last_frame?,messages`，user 为合成视频生成指令。 | 同步媒体结果，没有独立 status-query 能力；不能把普通聊天文本当作完成视频。 |

后端选择、模型、输入配方、尺寸和时长先校验，不在失败后偷偷换后端或丢弃必要参考。Source 的实际传输可能是公网 URL、内联数据或临时上传；临时上传是媒体传输，不是另一轮生成。

### 11.4 视频响应、轮询与落库

- Provider 生成结果为 `bytes,format,provider_job_id?,metadata`，Sidecar 对应 `bytes_base64,format,provider_job_id?,metadata`。
- 异步 submit 返回供应商 job 身份，后续 poll 的 `VideoJobOutput` 为 `pending/running/completed{result}/failed{message}`。独立状态查询的 `VideoStatusOutput` 还包括 `cancelled/not_found`，不携带完成文件字节。
- HTTP 200、拿到 task ID、pending 响应中附带 URL，都不单独等于视频生成完成。只有完成状态及媒体校验通过，才保存正式视频、来源、提示词/片段/画布节点关联。
- 后端轮询、视频下载、FFprobe、抽帧、拼接、混音、封装和导出不按文本/视频生成次数重复计数；恢复已有已提交任务先查状态，不能当作新任务盲目再提交。
- 当前独立能力目录没有另外的 TTS/ASR 生成阶段；Galgame 音频导入和普通媒体处理不应被描述成已执行语音模型。

源码：[完整媒体输入和响应](../../crates/video/a4n-video-sidecar-contract/src/lib.rs)、[能力与校验](../../crates/video/a4n-video-provider-contract/src/lib.rs)、[六个 Provider](../../crates/video/a4n-video-providers/src)、[任务执行与恢复](../../crates/host/a4n-orchestrator/src/video/provider/execution.rs)、[章节视频生成](../../crates/host/a4n-orchestrator/src/video/chapter_video_generation)、[画布视频](../../crates/host/a4n-orchestrator/src/canvas/video_generation.rs)。

<a id="retrieval"></a>

## 12. Embedding、RAG 与联网搜索

### 12.1 Embedding 的三种后端

固定输入为文本数组、实际模型身份、维度和批量上限；输出为与输入一一对应的浮点向量。它不返回故事正文或 JSON 事实，不应计入 71 个聊天业务 ID。

| 后端 | 模型/算法输入 | 输出与采用 |
| --- | --- | --- |
| `api` | 按 batch_size 拆分，POST `/embeddings`，body 仅为 `model,input:string[]`，凭证走认证头。 | 读取 `data[].index,embedding`，校验数量、重复/缺失索引、维度、有限数值后按输入顺序还原向量。 |
| `fastembed` | 同一文本数组及所选本地 ONNX 模型，使用本地模型目录和批次参数。 | 本地模型输出向量，不发外部 Embedding HTTP；模型实际维度必须与配置一致。 |
| `local_hash` | 文本与配置维度。 | 确定性哈希向量，显式开发/离线后端，不是真实语义模型，也不应把其成功结果当成语义检索质量证明。 |

Sidecar 输入为 `EmbedTextsPayload {identity,base_url?,api_key?,model,dimension,batch_size,texts}`，其中 `identity.adapter` 指定后端。宿主将 API 请求发给 `embedding`，将 FastEmbed 请求发给本机 `embedding-local`。两个进程共用向量合同，分别编译和交付。输出为 `{identity:{backend,model,dimension},embeddings:number[][]}`。输出身份与向量来自同一次解析的模型配置。RAG 可以接收客户端预计算的向量。

### 12.2 什么时候会额外运行 Embedding

| 触发链路 | 本次文本输入 | 后续作用 |
| --- | --- | --- |
| 章节正文索引 | 根据正文分块得到的索引文本。 | 保存向量与项目/章节/来源/模型身份，删除过期分块。 |
| 蓝图、章纲、分部、伏笔及正式资料同步 | 各自 owner 投影得到的检索记录文本，包含相应事实/摘要/人物或场景资料。 | 增量更新资料索引；有效且未变化的记录可避免重复处理。 |
| 外部文档/上传资料入库 | 解析、清理、分块后的文本。 | 建立受上传和项目范围约束的检索记录。文件解析不自动等于 LLM 抽取。 |
| 普通 RAG 查询 | 用户/业务形成的查询字符串。 | 用查询向量和检索过滤条件查询向量库，再将选中结果交给写作等调用。 |
| 增强 RAG | 基础查询及按人物、伏笔、场景规则构造的多个 query，批量嵌入。 | 多路检索后按代码权重融合、过滤和截取 top-k；当前 query expansion 本身没有另调 LLM。 |
| 语义 DP 切分 | 长文本切出的句子数组。 | 先嵌入句子，再用相似度矩阵和动态规划确定切点。索引分块的实际向量写入仍按对应流程计数，不能漏掉切分前这一步。 |
| 本地模型独立 embed/test 入口 | 显式请求的 texts，或连接测试文本。 | 复用相同 Provider 返回 identity/embeddings，或验证连接。 |

一次逻辑 embed 可以拆成多批 HTTP 或本地推理；不能把“调用了一个 embed wrapper”当成只推理一次。模型身份变化、正文变化或来源撤回会影响重建/增量结果；索引存在也不表示当前模型身份下仍可合法复用。

源码：[Provider 合同与校验](../../crates/embedding/a4n-embedding-provider-contract/src/lib.rs)、[Sidecar 合同](../../crates/embedding/a4n-embedding-contract/src/lib.rs)、[后端目录](../../crates/platform/a4n-domain/src/embedding/providers.rs)、[动态工厂](../../crates/host/a4n-runtime/src/dynamic_embedding/factory.rs)、[HTTP 批次](../../crates/embedding/a4n-embedding-providers/src/http.rs)、[本地 ONNX](../../crates/embedding/a4n-embedding-fastembed/src/provider.rs)、[索引范围](../../crates/host/a4n-orchestrator/src/context/rag/ingest.rs)、[语义切分](../../crates/rag/a4n-rag-core/src/semantic_chunker.rs)、[增强查询](../../crates/host/a4n-orchestrator/src/rag/search/enhanced/expansion.rs)、[批量查询和融合](../../crates/host/a4n-orchestrator/src/rag/search/enhanced/execution.rs)、[独立本地入口](../../crates/host/a4n-runtime/src/actions/embedding_model/runtime.rs)。

### 12.3 联网搜索的六种协议

业务输入为 `query,maxResults?`，配置提供 protocol、模型、服务地址、凭证、结果上限、工具次数、输出上限和超时。`maxResults` 是 Host JSON 的 camelCase 字段，不能和内部 Rust 名 `max_results` 混淆。

| 协议 ID | 实际输入 | 是否在本项目请求生成式模型 |
| --- | --- | --- |
| `anthropic` | `/messages`：`model,max_tokens,messages`，user 含搜索 query；`tools:[{type:web_search_20250305,name:web_search,max_uses}]`。 | 是，使用独立搜索模型配置和搜索工具。 |
| `openai_responses` | `/responses`：`model,input,max_output_tokens,tools:[{type:web_search_preview}]`。 | 是。 |
| `tavily` | `/search`：`api_key,query,max_results,search_depth:basic,include_answer:false`。 | 普通搜索服务请求，不是该系统的聊天主回合。 |
| `brave` | GET `/res/v1/web/search`，参数 `q,count`，专用认证头。 | 普通搜索请求。 |
| `serper` | `/search` JSON `q,num`，专用认证头。 | 普通搜索请求。 |
| `bing` | GET `/v7.0/search`，参数 `q,count`，专用认证头。 | 普通搜索请求。 |

模型搜索返回的是供应商带结构化搜索结果的响应：Anthropic 必须正常 end_turn 且有合法 web_search_tool_result；Responses 也要验证对应终态及来源结构。不能只把模型口述的链接字符串当成真实搜索来源。

六种协议最终统一为 `WebSearchResult:{query,sources:[{url,title,snippet:string|null,published_at:string|null}],truncated:boolean}`，按 URL 去重、结果上限和响应大小校验后返回。查询执行不会自动抓取每个页面全文、修改项目或生成 RAG 索引；Agent 若需要后续处理，需另行执行对应工具。搜索模型这笔调用也不能混算成普通 Agent 主回合。

源码：[输入与统一输出](../../crates/host/a4n-api-contract/src/web_search.rs)、[六种实际请求](../../crates/host/a4n-runtime/src/actions/config_records/web_search.rs)、[终态与结构化来源解析](../../crates/host/a4n-runtime/src/actions/config_records/web_search/response.rs)。

<a id="probes"></a>

## 13. 配置测试与不产生推理的请求

| 操作 | 实际输入 | 输出/采用 | 是否发生模型推理 |
| --- | --- | --- | --- |
| LLM 连接测试 | 选定配置；单条 user `ping`，temperature=0，输出上限为模型配置上限与 512 的较小值。Sidecar 使用 probe，嵌入式使用同一 Provider chat。 | 检查响应；Sidecar 返回 `response_preview,usage,finish_reason`，Host 连接测试返回成功或错误。 | 会发生一笔测试文本调用。 |
| 图片连接测试 | 选定后端/模型、prompt `test connectivity, draw a tiny dot`、支持尺寸列表的第一项、空参考图。 | 验证 Provider 生成结果并记录测试用量，Host 返回成功或错误。 | 会真实请求一次图片生成，不能当作纯 health。 |
| Embedding 配置测试 | 对选定配置嵌入 `["test"]`。 | 检查恰好一个向量、维度、有限值及适用的模型身份。 | API/ONNX 会执行对应嵌入；local_hash 仅执行哈希算法。 |
| 请求预览 | 校验业务输入、读取所需上下文并构造请求及预算预览。 | 返回请求步骤、实际模型配置与预算信息。 | 预览本身不提交对应生成模型请求。 |
| 模型发现、能力目录、进程 health | 供应商列表/元数据端点，或内部健康与合同信息。 | 模型列表、能力或健康结果。 | 不是故事/图片/视频推理。 |
| 媒体状态查询、下载、删除与普通处理 | 已有 job/素材身份、文件和处理参数。 | 状态、文件、删除回执或处理后媒体。 | 不新增生成模型调用。 |

此基线没有与上述三类并列的 `test_video_config` 生产生成入口；视频 Provider 的提交、轮询、媒体处理与模型目录探测按各自合同工作，不凭界面按钮名称推导出一次新的付费视频测试。

源码：[LLM 测试](../../crates/host/a4n-runtime/src/actions/config_records/llm/connectivity.rs)、[LLM probe](../../crates/llm/a4n-llm-gateway/src/handlers/probe.rs)、[图片测试](../../crates/host/a4n-runtime/src/actions/config_records/image/connectivity.rs)、[Embedding 测试](../../crates/host/a4n-runtime/src/actions/config_records/embedding/connectivity.rs)、[独立本地 Embedding 测试](../../crates/host/a4n-runtime/src/actions/embedding_model/runtime.rs)、[模型发现](../../crates/provider/a4n-model-discovery/src)。

<a id="observability"></a>

## 14. 调用次数、恢复与定位

### 14.1 正常调用数量

以下按全新执行、首次输出有效计算；已保存的合法产物、显式重生成、纠正、范围重算和恢复会改变实际次数。

| 范围 | 基础次数 |
| --- | --- |
| 一份蓝图 | 4 次文本。 |
| 一章普通章纲＋正文 | 2 次文本。节拍映射整批章纲另按其路径计算。 |
| 一章完整分析和资料同步 | `10＋5R＋B＋H＋F` 次文本。R 为实际需同步角色数，B 为实际分类行为数，H 为实际复审属性数，F 为本次事实归纳的 0 或 1。基础 10 为分析 4＋角色发现 1＋物品发现 1＋场景同步 4。 |
| 一章漫画到绘图提示词 | `6＋5P` 次文本。P 为页数；包含预处理 4、改编 1、页纲 1、每页内容/改编/分镜/参考发现/绘图提示词各 1。页面成图、用户主动参考图和人物图像另计。 |
| 一次全新 Galgame 文本制作 | 缺少有效改编计划的章节数＋4 次文本；有效分支计划和阶段结果可以复用。资产意图登记不算生图。 |
| 一份拍摄剧本 | `2U＋S` 次文本，U 为叙事单元数，S 为镜头数。 |
| 视频规划与提示词 | 逐镜头共享规划、实际生成的帧/分镜单元、最终片段提示词分别计；媒体生成再另外计。 |
| 初始人物图像 | 通常 1 次文本提示词＋1 次图片；变体与重生按是否复用提示词和结果计算。 |
| 通用 Agent | 主回合＋历史压缩＋工具内部模型调用＋子 run 调用；不能统一套 32 步。32 步是写作优化专用循环的上限。 |
| Embedding | 每个实际文本批次计一次相应后端调用；语义切分、索引写入和检索查询分别核对。 |

例如一章有 3 个需同步角色，且没有行为分类、属性复审、事实归纳和纠正，完整分析是 25 次文本；连同普通章纲和正文是 27 次。这里没有把 Embedding 或素材生成塞进文本次数。

### 14.2 一次输出纠正增加了什么输入

接入 [共享纠正](../../crates/host/a4n-orchestrator/src/structured_llm/recovery.rs)的调用第一次输出无效时，保留原请求、模型配置和来源，再追加 user 反馈：

```text
kind: "model_output_correction"
attempt: 1
max_correction_attempts: 1
validation_error: 首次校验错误，最多 2000 字符
previous_response_excerpt: 上次响应的受限开头/末尾摘录，最多 8000 字符
previous_response_chars: 上次响应总字符数
json_rules: {unique_object_keys: true}
instruction: 重新返回符合原任务、字段与来源合同的完整结果
json_error_context?: 解析报错位置及附近原文
output_schema?: 首次请求使用的同一份字段 Schema
```

该请求使用独立 `.correction.1` 调用键/指纹，新增反馈重新计入预算，完成后执行同一个业务 validator。没有完整响应、拒绝、截断、取消、配置/权限/状态错误不进入盲目输出重生；原生工具回合受自己的步骤与预算约束。两次输出都不合法时保留真实错误，不通过删字段、强转 ID、补空结果假装成功。

底层 [HTTP 连接恢复](../../crates/llm/a4n-llm-http/src/transport.rs)只对“请求尚未发出”的连接建立失败最多追加两次尝试，等待 100/300 毫秒；它不等于已经发送模型请求后还能免费重发，也不把响应读取失败、HTTP 错误或模型合同错误无限重试。

### 14.3 完成断点和物化结果的区别

| 记录 | 记录什么 | 恢复时做什么 |
| --- | --- | --- |
| 调用断点 | 原始响应文本、已解析输出、用量/终态、调用键与完整输入指纹。 | 重新解析并校验响应与 parsed_output 一致，来源/合同匹配才复用；不是只看 status=completed。 |
| 阶段/业务产物 | 经过系统补齐的页面、剧本、档案、正式文本或候选及其版本。 | 依据业务有效性和过期规则复用；人工修改的正式产物不应被一次旧请求指纹随意覆盖。 |
| 已提交媒体任务 | Provider job 身份、提交回执、状态与已有媒体结果。 | 查询/接续同一任务并保护正式关联，不能把恢复理解为重新扣费提交。 |
| Agent execution | 本次准备的请求/工具参数、资源前置条件、状态、结果及预算消耗。 | 根据 replay policy 与已保存回执复用/接续；未知结果不伪造成功。 |

来源正文、上游产物、提示约束或 Schema 变化，都可能使相应未完成调用断点失效。调用恢复、已发布产物复用和用户要求重生成，是三个不同决定。

### 14.4 查看一笔真实执行时按这些记录串联

| 位置 | 关键字段与用途 |
| --- | --- |
| `workflow_run` / `workflow_checkpoint` | 业务范围、current step、状态、调用/阶段指纹和断点内容。先确定是哪一次工作流及哪一阶段。 |
| `generation_run` | `workflow,step_key,workflow_run_id,call_key,input_fingerprint_json,raw_response_json,parsed_output_json,validation_json,artifact_refs_json,attempt,prompt_template_names_json,prompt_template_hashes_json,rendered_messages_json,rendered_prompts_json,input_variables_json,source_refs_json,media_refs_json,request_json,response_summary_json`，字段按入口可为空。用于区分原始输出与采用后的结果。 |
| `llm_call_trace` | `generation_run_id,workflow_run_id,call_key,input_fingerprint_sha256,project_id,root_project_id,workflow,step_key,provider,model,context_plan_json,context_pack_refs_json`，以及 token/cache、耗时、状态、错误、finish reason。它不是保存所有原始消息的通用表。 |
| `llm_context_pack` 等上下文记录 | 选中包的内容、来源、配置摘要和压缩级别，结合 plan 判断哪份上下文真正进入消息。 |
| `model_usage_record` | `request_id`、用户/项目/工作流/生成身份、capability、配置/Provider/模型、`request_json,meter_json,pricing_snapshot_json,status,confidence,amount_micros` 和错误/时间。用于逐笔计量；不能用进度条或成功产物数替代实际请求记录。 |
| Agent 持久记录 | run/thread/turn、模型和工具 execution、历史消息、摘要 watermark、委派、审批与任务回执。用 execution 身份还原该轮实际消息和工具结果。 |

用量记录在模型请求发送前建立，排队失败等情况也可能留下失败记录。统计已发送请求、推理和费用时，还须核对 status、错误阶段、供应商回执与 usage，不能只对用量表执行行数统计。

一次核对可按“Host 输入 → 来源/前序产物 → 请求构造器 → 最终消息与协议 body → 原始响应 → validator → 已采用产物”顺序进行。若只拿到了 DTO、预览或当前数据库投影，不能由此断言某次历史模型看到了哪些字节；若没有保存相应原始字段，也不能事后编造请求样本。

源码：[调用断点](../../crates/platform/a4n-db/src/workflow/llm_checkpoint.rs)、[generation 记录](../../crates/platform/a4n-db-models/src/models/generation/generation_run.rs)、[文本追踪](../../crates/platform/a4n-db-models/src/models/generation/llm_call_trace.rs)、[逐笔用量](../../crates/platform/a4n-db-models/src/models/generation/model_usage_record.rs)、[Agent execution 与消息类型](../../crates/agent/a4n-agent-runtime-contract/src/snapshots.rs)。

<a id="coverage"></a>

## 15. 完整性核对与适用范围

### 15.1 业务登记逐项覆盖

| 本页章节 | 已登记业务 ID 数 | 额外展开的同 ID 路径 |
| --- | ---: | --- |
| 第 2 节，灵感与蓝图 | 6 | 四阶段蓝图、精修。 |
| 第 3 节，大纲与正文 | 4 | 普通逐章与节拍映射共享 outline ID，正文与场景正文分开。 |
| 第 4 节，分析与资料同步 | 19 | 单章/范围重算、角色逐人、行为逐条、复审逐属性及归纳触发。 |
| 第 5 节，反推与优化 | 6 | 三种反推目标、分析/聊天 final、补丁提案与应用。 |
| 第 6 节，改编与漫画 | 12 | 漫画/Galgame 改编、四次预处理、分离页纲与页内容、逐页视觉阶段。 |
| 第 7 节，Galgame | 4 | 全流水线及源同步的单场三阶段重生成。 |
| 第 8 节，导演与视频提示词 | 14 | 文字候选、按单元/镜头调用、帧和视频不同模式、插入草稿及优化。 |
| 第 9 节，人物图像与画布文本 | 4 | 两个人物提示词入口、真实像素评估、素材草稿和 LLM 节点。 |
| 第 10 节，通用 Agent | 2 | JSON 协议以外的原生工具主回合、按需历史压缩。 |
| **合计** | **71** | **64 个结构化 ID＋7 个自由文本 ID。** |

每个 ID 均在对应段落或表格中逐字列出，便于从登记表反查。媒体部分另覆盖 6 个图片后端、6 个视频后端；文本适配覆盖 15 个预设与 4 类协议；Embedding 覆盖 3 个后端；搜索覆盖 6 类协议。它们与业务 ID 的计数口径不同，不能直接相加为一次全流程调用总数。

### 15.2 本次明确识别的合同与登记差异

- `chapter_media_adaptation_plan` 的登记分支文字仍有 video，但生产 `AdaptationTarget` 只有 manga/galgame，见第 6.1 节。
- 物品发现的 `location_context` 请求 Schema 与“无法判断时为 null”的文字规则不一致，见第 4.2 节。本文保留此差异，不把说明文档写成已经修复了代码。
- 旧的 LLM 字段清单与上下文评估属于旧基线审查，见[历史归档](../archive/README.md)。其静态调用点数与这里的业务 ID 数、实际模型请求次数是不同概念。

### 15.3 证据边界与更新方式

本页是基于指定提交的源码、默认模板和合同审查。没有读取用户作品或凭证，没有请求真实付费模型，也没有将静态检查写成供应商可用性、模型生成质量或真实项目成功率证明。项目覆盖模板、运行时配置、资料与正式来源版本须以具体调用快照为准。

新增、删除或拆分模型任务时，应同步维护业务登记、AST 基线、请求/响应合同及本页对应输入输出和采用链；只改编号或把新调用挂到旧分类下不构成覆盖。修改业务源码基线后，需要重新核对相关字段、默认上下文、来源选择、复用规则和协议，不能只更新文档日期。
