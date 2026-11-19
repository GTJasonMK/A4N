# 自定义结构化输出

[开发与测试](README.md)

在“设置 → 提示词装配”中选择要配置的环节及全局或项目范围。配置按用途分为四页：

| 页面 | 可配置内容 |
| --- | --- |
| 任务与要求 | 添加角色职责、任务目标、执行步骤、内容风格、示例或任意命名分区，修改内容、调整顺序、停用和删除。已有说明可展开为独立编辑的分区。 |
| 参考资料 | 选择当前项目资料，添加任务提供的资料，在分区内容的光标位置插入资料。 |
| 输出内容 | 查看功能需要的字段，编辑填写说明，逐个添加额外字段；复杂结构通过高级 JSON 编辑。 |
| 预览 | 查看当前配置拼接后的提示词；运行时才有的数据使用占位符。 |

系统保留已有流程的执行顺序和各环节的数据合同。用户修改分区中的思考步骤和写作要求不会新增工具、越过权限或重排实际工作流。默认保留已有模板引用；展开后编辑的是该配置范围内的独立内容，不修改共享模板。拆分只识别代码块外的标题和独立标题行，跨标题的模板条件或循环保持完整。

分区名称保存在 `PromptAssemblyBlock.title`，非空时作为二级标题进入实际请求。空名称保持原有内容直接拼接。按顺序处理启用的分区，停用分区不进入模型请求。名称最多 120 个字符，不允许换行等控制字符。

停用的分区可以保留空内容、未写完的模板和暂时不可用的变量；启用后才检查内容及变量是否可执行。名称、身份和长度限制始终检查。展开模板时保留用户已经修改的分区名称。

填写说明来自并保存在 Schema 的 `description` 中，字段名、类型及必需性沿用执行层的真实 Schema。普通编辑器增加额外字段时，自动生成 `result` 保存功能结果，并将额外内容放在同层；应用只把 `result` 交给原功能，完整返回仍保存在生成记录。用户无需填写内部字段名或映射路径。修改必需字段的填写说明也使用这一保存方式，既有字段的结构和限制保持不变。

展示用 Schema 复用蓝图、章节分析、大纲、漫画、Galgame、拍摄剧本、视频等执行模块的合同。多阶段蓝图分别列出四个阶段；实际请求仍验证当前阶段的合同。没有静态输出定义的辅助提示词和按任务动态决定格式的调用保留原输出，高级设置仍受实际执行合同校验。纯文本调用不能启用结构化映射。

项目配置优先于同一调用位置的全局配置，恢复默认可以撤销当前范围内的修改。高级 JSON 只有能完整表示为普通字段配置时才允许切回字段清单；无效 JSON 或额外约束、复杂映射均保留原内容，避免切换编辑方式时丢失配置。

两种编辑方式共用同一份输出草稿，只比较实际保存内容；切换编辑方式、格式化 JSON 或改变对象键顺序不会产生未保存修改。

自动样例按当前阶段的独立 Schema 构造，返回前检查其结构和取值约束，校验器在生成样例时才加载。无法满足复杂约束、循环引用，或超过 32 层、2048 个节点、100000 个字符的生成范围时明确报错，保留用户原样例，不用 `null` 或截短数组伪装成有效结果。嵌套字段展开后才创建编辑控件。

读取已保存配置时，预览失败通过 `PromptAssemblyOutput.preview_error` 返回，同时保留原配置供修复；界面直接显示错误，刷新后仍可修改或恢复默认。明确请求预览新草稿、保存及实际执行仍检查各自的合同并返回错误，不使用默认内容替换有问题的配置。嵌套变量分区与模板表达式使用相同的预览占位资料。

以下为高级 JSON 的格式。

输出合同包含两个部分：

- `schema` 是模型实际接收、应用实际校验的 JSON Schema。可以定义中文字段名、嵌套对象、数组、枚举、必填项及取值范围。
- `projection` 把自定义 JSON 映射到当前功能的输入。模型返回完整自定义结果，应用执行映射，再验证现有功能需要的字段、来源、图片绑定、时长和权限。模型不能通过自定义字段赋予自己写数据库或执行工具的权限。

下面的合同把视频首帧的模型输出改为中文字段，额外保存评注。业务映射只取画面部分，完整评注仍保存在断点并可供后续提示词读取。

```json
{
  "schema": {
    "type": "object",
    "properties": {
      "画面": {
        "type": "array",
        "minItems": 1,
        "items": {
          "type": "object",
          "properties": {
            "title": { "type": "string" },
            "scene_summary": { "type": "string" },
            "画面提示词": { "type": "string" },
            "blocking_state": { "type": "object" },
            "lighting_state": { "type": "object" },
            "negative_prompt": { "type": "string" }
          },
          "required": ["title", "scene_summary", "画面提示词", "blocking_state", "lighting_state", "negative_prompt"],
          "additionalProperties": false
        }
      },
      "评注": {
        "type": "object",
        "properties": {
          "张力": { "type": "integer", "minimum": 1 },
          "用途": { "type": "string" }
        },
        "required": ["张力", "用途"],
        "additionalProperties": false
      }
    },
    "required": ["画面", "评注"],
    "additionalProperties": false
  },
  "projection": {
    "kind": "object",
    "fields": {
      "frames": {
        "kind": "array",
        "path": "/画面",
        "item": {
          "kind": "object",
          "fields": {
            "title": { "kind": "path", "path": "/title" },
            "scene_summary": { "kind": "path", "path": "/scene_summary" },
            "frame_prompt": { "kind": "path", "path": "/画面提示词" },
            "blocking_state": { "kind": "path", "path": "/blocking_state" },
            "lighting_state": { "kind": "path", "path": "/lighting_state" },
            "negative_prompt": { "kind": "path", "path": "/negative_prompt" }
          }
        }
      }
    }
  }
}
```

映射只做显式的数据读取和组装，不执行脚本：

| `kind` | 作用 |
| --- | --- |
| `path` | 用 JSON Pointer 读取当前对象的字段，空路径表示当前完整值。 |
| `object` | 按 `fields` 逐项构建目标对象。 |
| `array` | 读取 `path` 指向的数组，用 `item` 映射每个元素；元素内的路径相对于该元素。 |
| `literal` | 使用 `value` 中明确给出的固定 JSON 值。 |

不存在的路径、错误类型和不合法的 Schema 都会报错。`/` 和 `~` 在 JSON Pointer 中分别转义为 `~1` 和 `~0`。不允许外部 Schema 引用，合同最多 100000 字节，映射最多 32 层，组装结果限制为 8 MiB，避免重复复制大字段耗尽进程内存。

“检查样例并预览结果”只调用本地应用校验，不请求模型。预览验证自定义 Schema、映射结果和当前环节公开的业务 Schema；最终生成继续检查本次任务的完整合同与实际来源。额外字段无需加入 Rust DTO，也不应直接删除 `deny_unknown_fields` 来接收它们。

调用断点的 `artifacts_json.custom_output` 保存合同快照、`model_response_content` 原文、`model_output` 完整 JSON 和 `business_output` 映射结果。断点的 `response_content` 保存供原流程恢复的业务 JSON，`parsed_output` 保留已通过业务校验及默认值补齐后的结果。原始自定义结果不被覆盖；恢复复用已保存结果，不把业务 JSON 再当作自定义模型输出映射一次。

后续装配可加入 `project_info.structured_outputs` 变量，取得当前项目最近 20 个已完成调用的完整自定义结果及其 `workflow_run_id`、`call_key`。作用域由当前项目决定，结果不跨项目读取。该上下文只有显式加入装配后才进入模型输入。

变量模块支持按数组位置和对象字段读取，例如 `project_info.structured_outputs.0.output.评注.用途`。自定义 Tera 模块也可读取对应的嵌套路径；不存在的路径会报错。

当前业务执行接口仍定义章节、图片、视频和工具操作真正需要的数据含义。自定义输出可以使用自己的字段组织，通过映射交给这些接口；新增业务行为或新的工作流步骤仍需相应执行能力。没有结构化业务合同的纯文本调用不能直接启用这份结构化字段映射。

提示词 sidecar 合同为 `prompt-render-v9`，需与 Host、CLI 和前端一起更新并重启。既有模板及装配配置未声明自定义合同时继续使用系统默认结构，历史创作成果不改写。

回归包含自定义 Schema、嵌套数组映射、一次纠正、完整结果保存与后续上下文读取。真实 CLI/Server 验收使用隔离 Mock：`scripts/tests/run_director_timeline_cli_e2e.py` 覆盖视频首帧和后续生成，`scripts/tests/run_custom_output_cli_e2e.py` 覆盖蓝图四阶段、分部及章节大纲的完整自定义结果与业务断点保存，并已注册到 `run_creation_e2e.py` 的创作阶段验收。通过 Mock 不表示真实模型已完成质量验收。

`frontend/e2e/prompt-sections/check.mjs` 在隔离 Server 上检查分区增删、排序和停用，必需字段的填写说明、补充字段、保存重读、样例校验、高级配置无损切换、键盘操作以及 1440、1024、390 像素布局。传入 `A4N_CUSTOM_UI_SERVER`、`A4N_CUSTOM_UI_OUTPUT`、`A4N_EVAL_PASSWORD`，使用隔离账户 `novel-eval`；运行前清除代理环境变量。测试不请求真实模型。
