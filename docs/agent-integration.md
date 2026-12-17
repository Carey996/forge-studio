# 叙炉与外部 Agent 的双向接入

按当前工作区源码整理。选方案时先确定谁驱动下一步，再确定允许访问多少书稿。

| 场景 | 发起与推进 | 数据范围 | 桌面端生命周期 |
| --- | --- | --- | --- |
| 调度台、分步任务 | 叙炉启动 forge-pipeline，按角色调用客户端或服务 | 按阶段组装上下文及上游成果 | 由工作台管理后台任务 |
| 自动写作 · CLI | 叙炉逐步启动非交互 CLI | 预览并授权的单章快照及后续结果 | 保持任务面板打开，最长 20 分钟 |
| MCP 书库直连 | 外部客户端启动 forge-mcp，Agent 自行选择工具 | 角色权限内的实时书库，GUI 默认绑定一本书 | GUI 可关闭 |
| IDE 单章协作 | 叙炉建立任务，用户在 IDE 发送启动指令，Agent 领取下一步 | 临时任务码对应的单章授权内容 | 保持面板打开，最长 20 分钟 |

## 叙炉主动调用

[任务启动](../src/jobs.rs) → [独立写作进程](../src/bin/forge-pipeline.rs) → [工作流](../src/bin/pipeline/workflow.rs) 与 [阶段定义](../src/flow.rs)。应用决定执行顺序和结果用途，每个角色可单独配置。主动调用无需注册书库 MCP。

| 调用方式 | 适配与约束 |
| --- | --- |
| [本机 CLI](../src/local.rs) | Codex、Claude Code、Gemini CLI、DSH、WorkBuddy Code、Ollama。在作品工作区启动独立进程，通过标准输入传材料，按客户端解析结果。各客户端工具限制、凭据和会话留存方式不同。本机运行仍可能向云端发送稿件。 |
| [WorkBuddy ACP](../src/acp.rs) | 启动支持 --acp 的客户端，建立独立文本会话，拒绝工具授权请求。 |
| [远程 A2A](../src/bin/pipeline/a2a.rs) | 先发现 Agent Card，支持同源 JSON-RPC 和 HTTP+JSON，处理直接回复或轮询远端任务。停止时尝试取消已知任务，远端仍可能继续计费。当前未接入流式推送、文件和补充输入。 |
| [模型 API](../src/api.rs) | OpenAI 兼容 Chat Completions，可替代某个角色的执行端。由叙炉编排，服务只需返回模型结果。密钥通过私有管道传给写作进程。 |

调度台可先调研和策划，暂停检查，再预检、生成候选、复核。支持双校验员和一次可选修订。同章同版本可以续跑，内容版本变化后需重新开始。

[单章自动写作](../src/bridge/runner.rs)另走[非交互 CLI](../src/bridge/headless.rs)，在临时目录运行 CodeBuddy、Claude、Gemini 或 DSH。按阶段传递授权内容。流式预览不代表已提交，进程成功退出且完整输出校验通过后才提交。预检硬冲突即停止，复核阻断后可按预授权再跑一轮，最多六步。

## 外部 Agent 通过 MCP 操作叙炉

### 一个 Agent 多个角色，每个会话一个角色

同一客户端可以同时注册多个角色服务。主笔用会话 A，校验员用会话 B 完成预检和复核。单章协作每步重新复制当前指令，直连时明确指定角色和步骤，复核时传递候选编号。initialize.instructions 和 tools/list 的工具描述均提醒分会话。服务端按角色限制工具，无法据此识别多个服务背后是否为同一聊天会话。这是使用约定，不提供会话隔离保证。

### 书库直连

[注册模块](../src/connect.rs)负责配置客户端。[服务入口](../src/bin/forge-mcp.rs)通过 stdio 接收请求，[工具实现](../src/mcp.rs)根据启动角色和作品范围调用[书库引擎](../crates/novel-engine/src/lib.rs)。例如下面的服务只给主笔访问第 7 本书。

```sh
forge-mcp --home "/path/to/library" --book 7 --role writer
```

命令行默认 reader。省略 --book 会放宽到整个书库，planner 强制绑定单书。角色限制仅约束此服务，无法限制客户端另行获得的文件权限。

| 角色 | 工具及写入效果 |
| --- | --- |
| reader | books、context、outline、search、materials。资料仅包含已授权且未归档内容 |
| writer | 继承 reader，propose 写入候选稿 |
| reviewer | 继承 reader，review 写入预检或复核报告 |
| planner | 继承 reader，save_outline 可完整替换大纲、设定或单章细纲，save_material 可新建或更新授权资料。直接生效，可能使校验和定稿失效。更新资料还需 revision |
| publisher | 仅 submission，读取已定稿且无冲突的单章投稿包，无发布动作 |

典型双角色调用顺序如下。

1. reviewer 读 context，沿用返回的全书版本 epoch 提交 review(phase=pre)。硬冲突时停下。
2. writer 重新读 context，用对应 epoch 调 propose，保存返回的 proposal 编号。
3. reviewer 读 context 时指定该 proposal，核对全文，再带相同编号和对应 epoch 提交 review(phase=post)。
4. 版本不匹配时重新读取、复核并判断是否需要重做。作者在叙炉检查候选和报告，手动采纳，另行定稿。

连接验证分三层。先回读客户端配置，再检查 initialize 和 tools/list，最后在真实外部会话用 books(checkOnly=true) 核对作品访问权限。前两层通过仍可能遇到会话未加载或系统拒绝目录访问。

### IDE 单章协作

[服务入口](../src/bin/forge-mcp.rs)的 Unix 分支通过 --ide-task 启动[转发进程](../src/bridge/relay.rs)，经[本地 Unix 套接字](../src/bridge/socket.rs)向工作台的[任务状态机](../src/bridge/mod.rs)请求数据。当前面向 CodeBuddy CN IDE，无需把书库路径写入 IDE 注册项。

- 两个服务 xulu-task-reviewer 和 xulu-task-writer 分别提供 task_reviewer_read、task_reviewer_submit 和 task_writer_read、task_writer_submit。每次只领取当前步骤。
- 默认分享标题和细纲，可追加前两章末尾、设定与大纲、授权资料摘录。用户预览后复制带临时任务码的指令到 IDE。持码本机进程可参与，任务码不能证明 IDE 身份。
- 服务核对书、章、版本、阶段和候选关联。撤销、到期、关闭面板或快照失效后停止访问。已提交结果保留，已分享内容无法收回。
- MCP 提供工具。当前没有向现有 IDE 对话自动派单并追踪回执的链路。需要全自动运行时选 CLI 或 A2A，无工具接入条件时可手动传递 JSON。

## 扩展建议

优先复用已有协议。新增远端自主服务先评估 A2A，新增本地客户端先评估非交互 CLI 或 ACP。只需外部会话读写已有业务对象时复用 MCP。新增写工具应明确作用范围、版本校验、是否直接生效及如何恢复，尤其避免把策划写权限默认并入主笔。

回归验证可从 [客户端](../tests/clients.rs)、[工作流](../tests/workflow.rs)、[单章桥接](../tests/ide_bridge.rs) 和 [引擎](../tests/engine.rs) 测试入手。
