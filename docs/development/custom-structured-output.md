# 自定义结构化输出

[开发与测试](README.md)

“设置 → 提示词”只保留普通文本的分段编辑。选择提示词后立即显示各段，可以修改、添加、删除、上下移动并保存，也可以确认后恢复默认内容。切换提示词或离开设置前会保护未保存的修改。

现有内容按空行分段，标题与随后的正文保持在一起。代码块、模板条件、循环、注释和表达式内部不拆开，防止移动段落破坏模板。没有修改的文字和换行原样保留。保存继续使用 `prompt_update`，提交拼接后的完整模板内容。

分段识别完整的多行模板语句、字符串和 `raw` 内容，其中的示例标签不会被误当成条件结束符。自定义状态以当前文字是否等于默认原文为准；普通保存、批量导入及启动重读使用同一规则。手动保存回默认原文后立即取消“已自定义”，非覆盖导入可以继续更新该项。

以下为后端自定义输出协议的开发参考。设置页已移除调用装配、资料选择、输出字段与 JSON 编辑界面；已有协议与保存数据继续保留。已有调用装配或项目独立模板仍遵守原有优先级，独立内容不会随全局模板编辑而改写。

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

输出预览接口只调用本地应用校验，不请求模型。预览验证自定义 Schema、映射结果和当前环节公开的业务 Schema；最终生成继续检查本次任务的完整合同与实际来源。额外字段无需加入 Rust DTO，也不应直接删除 `deny_unknown_fields` 来接收它们。

调用断点的 `artifacts_json.custom_output` 保存合同快照、`model_response_content` 原文、`model_output` 完整 JSON 和 `business_output` 映射结果。断点的 `response_content` 保存供原流程恢复的业务 JSON，`parsed_output` 保留已通过业务校验及默认值补齐后的结果。原始自定义结果不被覆盖；恢复复用已保存结果，不把业务 JSON 再当作自定义模型输出映射一次。

后续装配可加入 `project_info.structured_outputs` 变量，取得当前项目最近 20 个已完成调用的完整自定义结果及其 `workflow_run_id`、`call_key`。作用域由当前项目决定，结果不跨项目读取。该上下文只有显式加入装配后才进入模型输入。

变量模块支持按数组位置和对象字段读取，例如 `project_info.structured_outputs.0.output.评注.用途`。自定义 Tera 模块也可读取对应的嵌套路径；不存在的路径会报错。

当前业务执行接口仍定义章节、图片、视频和工具操作真正需要的数据含义。自定义输出可以使用自己的字段组织，通过映射交给这些接口；新增业务行为或新的工作流步骤仍需相应执行能力。没有结构化业务合同的纯文本调用不能直接启用这份结构化字段映射。

提示词 sidecar 合同为 `prompt-render-v9`，需与 Host、CLI 和前端一起更新并重启。既有模板及装配配置未声明自定义合同时继续使用系统默认结构，历史创作成果不改写。

回归包含自定义 Schema、嵌套数组映射、一次纠正、完整结果保存与后续上下文读取。真实 CLI/Server 验收使用隔离 Mock：`scripts/tests/run_director_timeline_cli_e2e.py` 覆盖视频首帧和后续生成，`scripts/tests/run_custom_output_cli_e2e.py` 覆盖蓝图四阶段、分部及章节大纲的完整自定义结果与业务断点保存，并已注册到 `run_creation_e2e.py` 的创作阶段验收。通过 Mock 不表示真实模型已完成质量验收。

`frontend/e2e/prompt-sections/check.mjs` 在隔离 Server 上检查直接分段、修改、增删、排序、保存重读、未保存保护、恢复默认、键盘操作以及 1440、1024、390 像素布局。传入 `A4N_CUSTOM_UI_SERVER`、`A4N_CUSTOM_UI_OUTPUT`、`A4N_EVAL_PASSWORD`，使用隔离账户 `novel-eval`；运行前清除代理环境变量。测试不请求真实模型。
