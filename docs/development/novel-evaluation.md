# 小说创作方法评测

[开发与测试](README.md)

入口为 `python3 scripts/tests/run_novel_eval.py`。评估固定模型在 A4N 中的资料分析、召回、逻辑、正文及修订同步效果。产品 API 和默认生成行为没有新增实验参数。

实际数据规模、真实调用、失败原因与结论边界见[评测结果](novel-evaluation-results.md)。

## 数据与标注

当前数据版本为 `novel-eval-v2`，位于 `scripts/tests/fixtures/novel_eval/v2/`。保留 Codex 编写的10个独立故事、230章场景材料及400道任务，只调整故事级划分，原文、题目、标准答案和证据ID不变。开发集6个故事、240题，覆盖五种题材，短长篇各3个；测试集4个故事、160题，短长篇各2个。每个故事仍有检索12题、推理12题、续写8题、修订8题。

| 题材 | 短篇 | 长篇 |
| --- | --- | --- |
| 都市 | 开发 | 开发 |
| 悬疑 | 开发 | 测试 |
| 奇幻 | 测试 | 开发 |
| 科幻 | 开发 | 测试 |
| 历史 | 测试 | 开发 |

已用于调试的两个都市故事继续留在开发集；四个测试故事与开发故事完全分离。原v1为80题开发、320题测试，历史运行的原始数据快照、划分和成绩保留，不按v2重新解释。

当前跟踪版本是 `authored_scenes`，篇幅为场景材料。40 章编号表示跨章节距离，不等于已经具备八万字长篇的输入压力。`materialize` 可以将细纲扩为正文，短篇每章 1500 至 2000 字，长篇每章 2000 至 2500 字；原证据段落必须原样保留一次，位置顺序不变。扩写模型只接收故事细纲、当前场景和前章结尾，不接收题目、答案或评分条件。扩写产物在独立审题及文本抽查前保持 `expanded_pending_review`。

首轮独立审题和人工裁决见[数据审查记录](novel-evaluation-review.md)，其范围不代表新增开发故事均已复核。正文创作指纹排除题目表和集合划分；只改问题、同义值或`split`不会要求重写已完成的正文。跨数据版本复用时，通过`materialize --reuse-authoring-run`核对原始故事快照和已验证章节，重新保存新版本的正文元数据；正文变化的章节不复用。

故事文件的 `case_table` 列顺序由 manifest 声明：类型、可见章号、问题、答案字段、证据组、能力标签，以及可选的续写检查条件和修订操作。`6.1` 表示第六章第一段。证据组之间为“全部需要”，同一组内为“任选一个可接受来源”。最终稳定来源 ID 如 `urban_short:ch006:p01`，并记录文本修订哈希。

修订任务只替换唯一命中的文字，不覆盖其他任务的初始世界；每个任务保留原文版本和修订版本。来源不能跨故事或指向尚不可见的章节。无答案题也声明正常的响应字段名，私有可接受值列表为空；不会通过公开空字段列表泄漏“此题应拒答”。数字与时刻格式进行确定性规范化，其他字段使用明确列出的可接受值。对语义相同但不在标注范围的表达，应审阅原始响应后修订标注版本，不改模型输出来通过评分。

```bash
python3 scripts/tests/run_novel_eval.py validate
python3 scripts/tests/run_novel_eval.py plan --profile dev
python3 scripts/tests/run_novel_eval.py plan --profile full
```

| profile | 范围 | 题数 | 三次生成重复的单题评测单元数 |
| --- | --- | ---: | ---: |
| `smoke` | 六个开发故事，每故事每类任务2题 | 48 | 672 |
| `dev` | 完整开发集 | 240 | 3456 |
| `full` | 完整独立测试集 | 160 | 2304 |

日常回归使用固定的`smoke`，召回和推理任务每故事各保留可回答及不可回答样本；阶段性检查运行`dev`，方案稳定后运行`full`。`smoke --repeats 1`为288个单元。任务变体和修订不会跨开发/测试故事，`--case`只能从当前profile中选题。报告保存数据版本、开发/测试故事清单和题数；历史报告从自己的冻结数据快照恢复这些信息，不读取当前默认数据来重划旧样本。

`plan`和`run`可重复指定`--method`，只执行所选方法中适用于任务的单元；未指定时保持全部适用方法。方法集合进入运行身份和冻结矩阵，候选池标注及连续生成不会调用未选中的方法，正文盲评只比较同时存在的M和B2。没有适用单元或重复指定方法时，在构建与模型调用前明确拒绝。

```bash
python3 scripts/tests/run_novel_eval.py plan --profile dev --repeats 1 \
  --case urban_short:02 --case urban_short:25 --method M --method B2
```

## 方法与实验

| 方法 | 输入与用途 |
| --- | --- |
| B0 | 在参考上下文预算内选择最近原文。 |
| B1 | 单查询、原文纯向量检索，保留向量相似度排序。 |
| B2 | 单查询、同一原文分块上的混合检索。 |
| M | 生产查询、融合、结构化参考资料、分层前情与 RAG 装配。 |
| O | 标注的正确原文证据，作为定位模型推理瓶颈的参考。 |
| L | 完整可见前文；装不下时记不适用，不截断冒充完整前文。 |
| A_single | M 只保留主查询。 |
| A_raw | 从直接参考、前情和检索候选统一移除派生知识，同时移除自动伏笔查询。 |
| A_time | 保留章节过滤，移除融合中的时间加权。 |

所有方法复用同一被测模型、原文和用户要求。原文基线独立导入与索引，不要求结构化资料分析成功；M、A_single 和 A_time 必须完成真实分析与同步。续写复用生产写作模板；完整方案的最终消息与正常请求预览比较，覆盖率按预算装配后的消息评分。检索与消融使用真实 `VectorStore`、查询、融合和格式化实现，没有 Python 版替代检索算法。实验访问仅通过 `a4n-orchestrator` 的 `novel-evaluation` feature 和显式 ignored test 开启，常规构建及默认单测不引入这些适配器。

修订对照分别执行实际内容更新与增量分析同步、修订原文重新导入并建立原文索引。读取待修改章节时必须传入项目与章节范围，并使用回读的版本号保存。连续生成在悬疑、科幻两个长篇测试故事上比较M与B2，从第30章快照开始续写第31至35章；生成正文实际保存，M完成分析同步、B2更新原文索引后继续。三个独立重复共12个项目分支、60个章节步骤，记录首次矛盾和连续五章通过情况。前一步失败时后续步骤明确阻塞。

主比较固定为 M 对 B2，任务与方法的执行顺序按固定种子打散，减少缓存和供应商时段变化带来的顺序偏差。检索报告必要证据 Recall@5/10、MRR、最终上下文覆盖；nDCG 使用所有固定方法 top-10 的共同候选池，并注明模型辅助相关性标注范围。语义相关性和正文评审使用独立模型，要求可核验引文；配对正文匿名并交换顺序。顺序不一致或评分分歧进入复核，不能挑选有利的一次。

候选相关性按 ID 对齐，重复、缺失、未知 ID 和非连续引文仍拒绝。完整原文已经覆盖全部证据组的候选直接标注，部分证据仍交给语义评审；合法语义标注与完整原文命中取并集。这一规则对全部方法一致，避免把评审漏标当成资料未被召回。调整评分后另存重算报告，保留原始回答、失败和旧分数。

事实字段、时序、来源范围和修订状态优先程序评分。字段精确命中且证据完整的结果直接通过语义核验；其余合法答案由独立评审区分同义表达与事实错误，严格匹配指标保留。语义与文学质量单独报告。方法、长短篇、任务类型、证据距离均有分组结果。重复生成按相同题目和重复编号配对后汇总，置信区间以故事为簇做配对 bootstrap，主指标的配对检验进行 Holm 校正。报告保留执行失败、未运行和不适用，任务通过率的分母包含计划任务；已完成结果的指标另列样本数。

v2测试集只有4个独立故事，当前按故事进行的双侧精确置换检验最低p值为0.125，增加同一故事的题数或生成重复不会提高这个分辨率。该划分优先服务当前开发迭代；后续确认总体优势需要新增独立故事，不能将160题当作160个独立故事样本。

## 离线流程检查

```bash
python3 -m unittest discover -s scripts/tests -p 'test_novel_eval.py'
python3 scripts/tests/run_test_matrix.py --profile novel-eval
python3 scripts/tests/run_novel_eval.py run \
  --mode mock --profile smoke --repeats 1 \
  --report-dir data/novel-eval/mock
```

Mock 响应不读取标准答案，统一返回信息不足。它验证数据、真实 Rust 融合入口、评分、预算和回执，不形成真实模型成绩。真实召回禁止使用 `local_hash` 或虚拟向量，使用已有 API 嵌入或 FastEmbed 缓存，并冻结模型身份与分块版本。

构建使用当前工作树 target 和构建锁；ONNX 链接复用项目配置。驱动二进制复制到专属运行目录并记录哈希，避免后续构建改掉正在使用的程序。只在显式 fixture 检查中允许 `--driver-binary`；真实实验自动构建当前源码。

## 已有配置与真实运行

私有配置的 `models` 直接复用项目的 `LlmProviderConfig`、`EmbeddingProviderConfig`，包括执行身份及价格计划。两个文本角色为 `writer` 和 `judge`，嵌入角色为 `embedding`；生成与评审模型必须不同。凭证通过项目现有配置读取，配置、令牌、数据库副本和运行证据只保存在被忽略的私有 `data/` 目录，不放入数据集或 Git。正文扩写和独立审题的流式调用不需要数据库。

使用已有隔离 Server 时另外提供 `isolated=true`、`database_url`、`a4n`、`server`、`username`、`password_env`、`user_id`、`qdrant_url`、`qdrant_collection`、`embedding_cache`。collection 必须以 `novel_eval_` 开头。`--start-isolated` 只需已有模型配置，由工具创建专属 PostgreSQL、Qdrant、Server 和 Worker，停止时只清理自己的进程与容器，保存数据库目录、索引及回执以供恢复。

```bash
python3 scripts/tests/run_novel_eval.py run \
  --mode live --profile smoke --start-isolated \
  --config data/novel-eval/private-config.json \
  --max-calls 120 --max-output-tokens 8192 --timeout-seconds 1800 \
  --report-dir data/novel-eval/live
```

正式规模先运行 `plan` 并根据真实 smoke 统计分析、同步、生成和评审的用量。`--max-calls` 是两个文本服务共享的实际出站上限，包括后台分析及有限纠正，重启后累计数不归零。出站请求显式设置输出额度，模型请求具有共同期限。只有明确授权给本次评测的回环 relay origin 写入临时执行身份，不更改原配置或全局网络策略。

`--timeout-seconds` 同时约束共享模型调用期限和单个业务命令的等待上限；隔离环境的构建、迁移和启动不计入模型调用期限。中继按剩余共同预算等待，不再设置额外的 90 秒上限；模型配置与单次 Rust 驱动最多 600 秒的超时仍生效。早期试跑曾被业务命令固定 600 秒和中继固定 90 秒的本地限制截断，旧轮次保留为诊断证据，不能把阶段超时直接解释为逻辑错误。

模型价格未配置时费用保持未知；报告记录 Provider 实际 usage，不能用默认的 UTF-8 字节估算冒充计费 token。参考上下文使用共同字节预算，完整原文控制和实际出站请求另存证据。

首轮上游实际上报一条 29074 输出 token 的响应，超过出站参数的 16384；另有两次响应没有用量。请求参数上限不能保证供应商实际计量与收费上限。必须保留这些异常及未知值，用原始 Provider usage 和账单核对，不能将缺失用量记为零。

```bash
python3 scripts/tests/run_novel_eval.py materialize \
  --mode live --profile smoke --config data/novel-eval/private-config.json \
  --max-calls 120 --max-output-tokens 16384 --timeout-seconds 5400 \
  --report-dir data/novel-eval/prose

python3 scripts/tests/run_novel_eval.py audit \
  --mode live --profile smoke --config data/novel-eval/private-config.json \
  --corpus-dir data/novel-eval/prose/corpus \
  --max-calls 50 --report-dir data/novel-eval/audit
```

扩写只生成事实锚点之间的叙事段落，由程序按原顺序插入原文，避免依靠模型逐字复写证据。格式或超长时最多进行一次显式纠正，有效正文仍短缺时最多补充一次明确差额，总计最多三次调用并全部入账。持续不合格时明确失败，不采用截断正文或重复段落。独立审题先看问题与原文作答，再与 gold 比较；续写题先独立列约束，分歧交由作者裁决。

## 恢复与证据

运行目录包含 `run.json`、冻结实验矩阵、源码文件哈希快照、每阶段内容哈希、驱动输入/输出、实际请求、响应、Provider 用量、评分证据和 JSON/Markdown 报告。源码快照通过`source-snapshot`阶段保存，恢复校验通过后才读取或创建，不在拒绝旧运行时覆盖原快照。驱动含凭证的临时输入完成后删除，失败时的正文片段另存私有 partial 文件；原始失败不伪装为完成。

`--resume` 只复用数据、代码、模型和实验配置均一致的已完成阶段。输入变化、证据被改、已有另一运行、失败或状态未知时拒绝盲重发，先核对现有任务及 Provider 记录。`materialize --reuse-authoring-run PATH` 可显式导入相同数据和模型的已验证章节，保留原回执，不重复扣费。

```bash
python3 scripts/tests/run_novel_eval.py report --report-dir data/novel-eval/live
```

报告重建从阶段回执读取完成结果并验证哈希。与原执行器一致，未完成且状态不确定的调用在任务层面记为失败，底层断点仍保留`uncertain`，不因重建报告而改变完成率或允许盲目重发。执行覆盖、真实调用、客观正确性、文学评分和独立复核分别呈现。当前版本未自动宣称独立审题及至少20%的文本复核已经完成，不自动发布“方法更优”的结论；应同时查看配对差值、区间、失败案例和成本。
