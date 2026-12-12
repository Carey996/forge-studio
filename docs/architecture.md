# 叙炉的创作引擎

Cargo Workspace 中有三个包。修改章节规则时从领域层开始，新增一种接入方式时从应用层开始。

| 包 | 主要职责 | 入口 |
| --- | --- | --- |
| `novel-domain` | 书稿版本、定稿、候选稿、资料可见性、审阅与文档关联规则 | [领域模型](../crates/novel-domain/src/lib.rs) |
| `novel-engine` | 角色与作品授权、执行命令、读取投影、组装写作上下文 | [引擎和仓储接口](../crates/novel-engine/src/lib.rs) |
| `forge-studio` | 桌面、MCP、后台任务、文件存储和外部服务 | [程序模块](../src/lib.rs) |

```mermaid
flowchart TD
    gui[桌面工作台] --> desktop[desktop.rs]
    external[外部 Agent] --> mcp[mcp.rs]
    gui --> jobs[jobs.rs]
    jobs --> worker[forge-pipeline]
    worker --> adapters[CLI / ACP / API / A2A]
    worker --> engine[novel-engine]
    desktop --> engine
    mcp --> engine
    engine --> domain[novel-domain]
    engine --> port[Repository]
    store[Store] -. 实现 .-> port
    store --> files[book.json 和 Markdown]
```

## 读写流程

- [桌面适配器](../src/desktop.rs) 将编辑请求转成强类型命令。作者通过 `edit` 取回刚提交的作品，刷新界面时复用这份索引。新建、导入、工作区选择、导出和窗口状态仍由桌面与本机模块协调。
- [MCP 适配器](../src/mcp.rs) 负责 JSON-RPC、工具列表和参数格式。服务端根据启动参数构造角色和作品范围。引擎再次校验权限，Agent 通过 `execute` 只取得变更摘要。
- [后台任务](../src/bin/forge-pipeline.rs) 按角色直接调用引擎。每次查询和写入单独打开仓储。等待外部 CLI 或 HTTP 返回期间释放书库锁。并行校验汇总完成后再提交一次。
- [云文档](../src/cloud.rs) 在远程请求后重新核对版本和绑定。拉取资料复用 `stage_document`，将文档版本和远端关联写入同一次索引提交。

## 多 Agent 调度

[调度台](../src/workbench/dispatch.rs) 负责分工、确认和成果预览。[工作流模型](../src/flow.rs) 根据选项生成步骤，限制总编只能建议复用已配置的角色。总编建议本身是一次独立运行。作者应用建议后，必须再次启动才会派发写作任务。

[任务进程管理](../src/jobs.rs) 核对章节、版本、工作区和需要执行的角色。凭据按需解析，经标准输入传给子进程。每本书的 `.workflow.json` 保存选项和角色引用，`.tasks/<uuid>.json` 保存任务目标、阶段状态、成果正文和候选稿编号。记录是本地明文，随书库备份。列表限制为最近 30 条，旧文件不会自动删除。

[执行器](../src/bin/pipeline/workflow.rs) 用书稿版本约束每次提交，写稿只提交候选。暂停或重试会新建任务，复制已完成步骤。双人校验一起提交，一方失败时将成功的一份仅保存在任务中，校验员配置和标识一致时可复用。[A2A 客户端](../src/bin/pipeline/a2a.rs) 每次调用先读取 Agent Card，拒绝跨源接口和重定向，按任务编号轮询和请求取消。[WorkBuddy ACP 客户端](../src/acp.rs) 只接受当前会话的 Agent 文本片段。

## 一致性约束

`Store::open` 获取跨进程锁。引擎在同一次仓储会话内读索引、检查权限和版本、执行命令并提交。不可变文本先写入，最后原子替换索引。新仓储实现也要保证同等的并发语义。

`epoch` 表示创作内容版本。作者编辑使旧上下文过期。仅提交报告或候选稿时，索引序号 `serial` 增长，其他基于同一版本的并行提交仍有效。调用模型后必须沿用读取上下文时的 `epoch`。提交候选稿时还会重新检查预检报告，以处理推理期间新增的冲突。

## 扩展和验证

1. 在 [领域层](../crates/novel-domain/src/manuscript.rs) 实现影响书稿状态的规则。
2. 在 [命令](../crates/novel-engine/src/commands.rs) 或 [查询](../crates/novel-engine/src/queries.rs) 中增加用例并声明访问权限。仅需存储能力时依赖 `Repository`。
3. 接入所需界面或工具，为 [直接调用引擎](../tests/engine.rs) 和 [后台并发](../tests/api_jobs.rs) 补充回归测试。

```sh
cargo check --locked -p novel-engine
cargo fmt --all --check
cargo clippy --workspace --all-features --all-targets --locked -- -D warnings
cargo test --workspace --all-features --locked
```
