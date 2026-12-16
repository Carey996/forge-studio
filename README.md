# 叙炉 · 小说工作室

一款面向 macOS 和 Windows x64 的本地写作应用。Rust 管理作品、章节版本、审阅和定稿。工作台使用 Rust 和 CPUI 0.3.0 原生绘制，图标和封面嵌入程序。独立的 MCP 服务可以供不同 Agent 同时使用。主程序不会主动请求模型服务。

## 开始写作

从 [GitHub Releases](https://github.com/Carey996/forge-studio/releases/latest) 下载对应系统的安装包。

- **macOS（Apple 芯片）** 打开 DMG，把「叙炉」拖进「应用程序」，弹出磁盘映像后从「应用程序」启动。应用使用本地临时签名，未经过 Apple 公证。
- **Windows x64** 双击 MSI 安装，需要管理员权限。安装后从开始菜单搜索「叙炉」，卸载可在系统设置的「已安装的应用」中完成。Windows 包未签名，已交叉编译和解包检查，尚未在 Windows 真机验证。
- **便携版** 两个平台都提供 ZIP。请完整解压，macOS 打开「叙炉.app」，Windows 双击 `forge-studio.exe`，保留同目录下的两个辅助程序和 cloud 文件夹。

首次打开为空书库，点击「新建作品」或「导入书稿」开始写作。

1. 点顶部「我的书库」，在书库新建作品，或选择「导入书稿」。每个 UTF-8 的 TXT 或 Markdown 文件作为一章，按文件名自然排序。开头的「第001章 标题」会识别为章名。合计不超过 30 MB，每章不超过 2 MB。
2. 「故事设定」里写下背景、人物关系、时间线与文风。从左栏「作品资料」分别管理人物和参考文档。用目录旁的加号建立新章节。点击章名或细纲即可编辑。
3. 编辑停止约 1.6 秒后保存，也可按 ⌘S 或 Ctrl+S。点「版本记录」预览旧稿，恢复会新增版本。手写可以在没有模型报告的情况下定稿。已有硬冲突时先修订。
4. 左下「导出」生成全书、分章、细纲、故事设定和所有未归档资料的 Markdown 快照，包含未定稿。对外投稿使用单独的「投稿」菜单。

点击目录中的章节可打开多个标签，拖动分隔线调整两侧栏宽。用正文上方的 A 切换字号，点展开图标进入专注写作。校验报告的「定位原文」会选中正文或细纲中的对应文字。发生并发编辑冲突时可另存本章为独立作品。

![CPUI 工作台](tests/snapshots/macos/workbench.png)

默认书库位于 `~/Documents/叙炉书库`，可通过 `FORGE_HOME` 改变位置。备份整个目录。每本书有独立的 `book-N/book.json`，引用 `稿件/<SHA-256>.md` 下不可变的原文、细纲、设定和候选稿。直接改写哈希文件会触发校验错误。修改用写作台，交换文件用导入和导出。书库含明文稿件，请保护好所在账户与备份。

写操作共用跨进程锁，先存文本再原子替换索引。每次内容变更增加全书版本 `epoch`，使旧校验和候选稿失效。过期候选可查看，不能采纳。修改章节会取消本章及后续章节的定稿，修改书名或设定会取消全书定稿。校验和提案本身只增加索引序号，不会让并行提交互相失效。

## 本地工作区

每本书默认使用 `书库/工作区/作品-N`。在左侧「工作区」选择已有文件夹，核对路径后点「绑定并允许 Agent 使用」。新建作品或导入书稿时也可直接选择。需要换回时点「恢复默认工作区」。更换文件夹不移动原有文件、书稿或版本，也不重置定稿。

- 同一书库内各书的工作区不能相同或互相包含。自定义路径保存在本机应用配置的 `workspaces` 目录，按书库位置和作品编号匹配。移动书库或换电脑后请重新选择。自定义目录失联时仍能本地编辑，外部 Agent 会提示重新绑定。
- 由叙炉启动的 Codex、Claude Code、DSH、WorkBuddy Code、Gemini CLI 和 Ollama 客户端会以当前作品的工作区作为进程工作目录。一次任务中的主笔、两个校验员及复核使用同一目录。「登录 WorkBuddy Code」和「登录 Gemini CLI」也会在当前作品的工作区打开终端。登录前会重新核对目录，目录失效或换绑后请重新打开面板。连通性测试与 MCP 注册使用独立临时目录。已经由你在其他终端启动的外部会话保留原来的目录。
- 只绑定可信的专用文件夹。CLI 可能加载目录中的项目规则、环境变量或钩子。工具限制仍然适用，客户端能否读取其他文件取决于它的权限。内置 API 仍只接收本次任务的内容，不扫描文件夹。不要在工作区存放密钥和私密笔记。
- 书库保存原稿。点「导出快照到当前工作区」会新建一份 Markdown 副本，包含正文（含未定稿）、细纲、全书大纲、设定和允许 Agent 使用的未归档资料。不会自动覆盖既有文件、回写书库或移除历史快照。需要持续获取最新稿件时可使用 MCP。

## 创作策划与调研资料

打开作品后，从左栏进入两个模块。每本书可以保存多份独立的 Markdown 文档，也能从「作品资料」总目录里统一管理、改分类。

| 模块 | 可选模板 | 适合记录 |
| --- | --- | --- |
| 创作策划 | 选题定位、剧情设计、连载计划 | 目标读者与卖点、关键选择与伏笔、更新节奏与存稿 |
| 调研资料 | 来源笔记、事实核验、同类作品分析 | 作者、链接或页码、证据与疑问、可用于哪些章节 |

- 点击模板会打开可修改的草稿。也可以点「新建文档」从空白开始，或批量导入 Markdown、TXT。输入关键词按标题筛选，点「搜正文」可同时查看正文命中的片段。
- 在保存过的策划中点「新建调研」，或在调研笔记中点「据此策划」。新文档首行只引用本书的资料编号和版本。点「查看来源」可只读查看当时的版本，原文更新后引用仍指向旧版。删除首行即可解除关联。引用只在本书内有效。
- 这两个模块不会自动联网、调用模型或改写全书大纲。默认仅在本地保存。如需云端同步，可从「云文档」选择具体文档。关联不会自动授权来源文档。
- 勾选「供 Agent 使用」后，写作和校验流程将创作策划视为作者意图，调研资料作为背景。未核实的说法不能单独作为硬冲突依据。

## 作品资料

打开左栏「作品资料」，按人物设定、参考资料、世界观、时间线、地点与势力、伏笔、分卷大纲、创作策划、调研资料或其他分类建文档。同一分类可以有多篇。也可先选分类后批量导入 UTF-8 Markdown 或 TXT，每份最多 2 MB，每批最多 1000 份且合计最多 30 MB。选择全部分类时默认归入人物设定。导入保留正文标题与段落，原文件不变。

- 点「保存文档」或 ⌘S / Ctrl+S。可重命名、改分类、另存副本、载入旧版、归档和取消归档。资料以独立 Markdown 版本保存在 `book-N/资料/分类/`。请在应用内编辑。直接改动版本文件会导致校验失败。
- 「导出」按分类生成最新 Markdown 副本，包含未授权给 Agent 的个人资料。投稿包只含已定稿章节。
- 默认不向 Agent 提供新建或导入的资料。勾选「供 Agent 使用」后，已接入的阅读、写作和校验角色可通过 MCP 的 `materials` 工具传 book 列目录，加 id 读取单篇全文。归档会停止提供该篇。手动从「云文档」推送独立于此开关。
- 生成和校验时，若已授权资料共计不超过 12 篇且不超过 8400 个字符，会随上下文传送全文。超出时按标题、细纲和正文的词汇重合程度选取最多 12 段，每篇最多 3 段，每段最多 700 个字符。检索可能遗漏信息。修改授权资料、归档授权资料或切换授权会使已有校验、定稿和候选稿失效。个人资料单独计版本。

## 用调度台组织多 Agent 写作

在写作台右侧点「调度台」。每本书可以保存独立的工作流与角色分工。叙炉在本机安排步骤，无需配置总编模型。也可以点「请总编建议」，由一位 Agent 建议调研、策划、修订和角色复用方案。在「任务中心」查看成果，点「应用建议并检查分工」后，仍须手动启动工作流。

1. 在「角色分工」选择调研员、策划、主笔和校验员。可以混用本地客户端、内置 API 和远程 A2A 服务。建议用低成本模型整理资料与校验，高质量模型写正文。选「并行校验」时，第二位校验员须使用另一套配置或模型。
2. 回到「工作流」，输入本章要求，勾选需要的步骤。可以只做调研或策划，也能调整两者的顺序。写作需要本章细纲。默认在准备工作结束后暂停，方便在「任务中心」检查成果，再从写前预检继续。
3. 写前预检发现硬冲突会停止。主笔生成候选稿后，校验员复核。勾选「有问题时修订一次」后，若有问题，主笔会再生成一份候选稿并复核。原稿保留，采纳由作者决定。
4. 「任务中心」显示本书最近 30 次记录。调研和策划成果可转为个人文档草稿，保存后默认不共享。暂停、停止或失败后，可在相同章节和版本从未完成步骤继续，或先更换角色。并行校验只有一位失败时，保留已完成的报告，分工不变可只重试另一位。修改书稿或保存资料可能改变版本，此时请重新开始。

![调度台](tests/snapshots/macos/dispatch.png)

### 接入 A2A 和 WorkBuddy ACP

- 点「调度台」→「Agent 管理」→「添加 A2A」。填写名称、服务根地址或完整 Agent Card 地址，按需填写 Bearer Token。根地址默认读取 `/.well-known/agent-card.json`。保存后点「发现能力」读取服务声明，不发送书稿。「测试」会要求服务校验示例句，可能消耗额度。
- 支持 [A2A 1.0](https://a2a-protocol.org/v1.0.1/specification/) 的同源 JSONRPC 和 HTTP+JSON 接口。远端须使用 HTTPS，本机回环地址允许 HTTP。支持直接消息和异步任务轮询，接收文本或 JSON。暂不处理流式推送、文件、交互补充输入或 OAuth 登录。点停止时，叙炉会尝试取消已取得编号的远端任务。未确认取消时，远端可能继续执行并计费。
- 已安装支持 `--acp` 的 WorkBuddy Code 并登录后，可在角色下拉框选择「WorkBuddy · ACP」。它在当前作品工作区建立独立的 [ACP](https://agentclientprotocol.com/protocol/initialization) 文本会话，拒绝工具授权请求。普通 WorkBuddy Code、DSH 等 CLI 仍可单独选择。
- 运行前请确认所选服务可信。被调用的服务可收到任务要求、章节上下文、设定、供 Agent 使用的资料和相关上游成果。远程服务自行决定能否检索公开资料，请核实来源。调度不会自动开放本机 MCP、同步云文档或发布作品。

## 为每个角色选择模型

在「本地 Agent」或「调度台 → 角色分工」中选好客户端，点击右侧「选模型」，搜索并点击模型 ID 即可填入当前角色。点击「返回配置」保留原值。选择后可以先测试校验员，再保存分工或工作流。列表只在点击时获取，不发送章节、细纲和资料。测试校验员会发送示例句，可能产生费用。

| 来源 | 列表范围 |
| --- | --- |
| WorkBuddy Code、WorkBuddy · ACP | 当前安装的 CodeBuddy CLI 列出的模型，两种接入共用 |
| Gemini CLI、Claude Code | Gemini 的模型列表和 Claude Code 初始化时返回的选项 |
| Codex | 本机模型缓存中可见的条目，缓存可能滞后 |
| DSH | headless 配置架构中声明的官方 DeepSeek 模型，自定义供应商可填 `provider/model` |
| Ollama | `ollama list` 返回的模型，需指定已安装的模型名 |
| OpenAI 兼容 API | 填好地址和密钥后即可在编辑页获取，也可在角色分工中覆盖。会向所填接口请求同一版本路径下的 `/models` |
| A2A | 由远端 Agent 选择模型，在「Agent 管理」查看其能力 |

列表不保证账号权限、剩余额度或模型适合校验。服务没有列出某个自定义模型时仍可手动输入。预检失败时，先核对错误中的模型 ID 和客户端状态。WorkBuddy 的启动提示、登录、网络、权限、轮次限制与输出格式问题会分别处理。错误提示不会展示原始客户端日志。

## 使用内置 Agent 和多套 API

打开「本地 Agent」→「管理 API」→「新增 API」。内置 Agent 使用 OpenAI 兼容的 Chat Completions 协议。可以给同一服务的不同模型分别起名，也可以接入多家服务。使用内置接口无需安装外部 CLI 或注册 MCP。

1. 填写配置名称、Base URL、默认模型 ID 和 API Key。地址可填 `https://example.com/v1`、完整的 `/chat/completions` 端点或自定义版本路径。仅填域名时默认使用 `/v1/chat/completions`。本机服务支持 `http://127.0.0.1:8080/v1`，无需认证时密钥可留空。远程地址要求 HTTPS，客户端不会跟随重定向。
2. 点「保存 API」后可单独测试。测试会向该接口发送示例句并校验返回的报告格式，可能产生费用。返回分工后，主笔和校验员下拉菜单都能选择「API · 配置名」或已安装的外部客户端。右侧模型 ID 留空使用配置的默认值，填写可单独覆盖。点「保存分工」不会请求模型。
3. 可选的「并行校验」让两位校验员同时检查相同资料。每轮调用两次，完整流程最多两次预检、一次生成和两次复核。两个结果一起写入报告，任一硬冲突会拦截后续操作。任一服务出错时本轮不写入部分结果，复核失败的候选稿仍可重试。开启后「测试校验员」也会请求两个服务。
4. 配置列表中的「编辑」可更改名称、模型、地址，更新密钥或删除配置。编辑时留空保留旧密钥，变更目标地址须重填或明确清除密钥。删除配置会影响所有引用它的作品，需重新选择角色。

API 密钥保存在 macOS 钥匙串或 Windows 凭据管理器，服务名为 `local.forgestudio.desktop.api`。地址、名称、默认模型和密钥引用保存在本机 `~/Library/Application Support/Forge Studio/agents.json`。书库只保存角色所选的配置 ID 和模型覆盖值，报告和候选稿会标明来源。写作进程通过私有管道获取当次所需的密钥，不通过命令行参数或环境变量传递给外部 Agent。只选择可信服务，运行任务会把稿件和相关上下文发送给选中的服务。

![添加 OpenAI 兼容 API](tests/snapshots/macos/api-editor.png)

## Gemini

- **已有 Gemini CLI 登录**。在「本地 Agent」选择「Gemini · Flash」可快速指定校验员。主笔、校验员和并行的第二校验员也都能单独选 Gemini CLI。可填 `flash`、`flash-lite`、`pro` 或客户端接受的完整模型 ID，留空沿用默认设置。首次使用可点击「登录 Gemini CLI」在终端授权，然后用「测试校验员」验证登录。可用模型、额度及费用以账号为准。
- **使用 API Key**。在「本地 Agent → 管理 API → 添加 Gemini」填写 Google AI Studio 的 API Key。预设使用 [Google 官方兼容接口](https://ai.google.dev/gemini-api/docs/openai)，默认 `gemini-3.1-flash-lite`，可换为账号有权使用的[其他文本模型](https://ai.google.dev/gemini-api/docs/models)。若保存多套配置，请分别命名。此方式不依赖 Node 或 Gemini CLI。
- **从外部 Gemini 会话访问作品**。点「MCP 接入」，选择 Gemini CLI 和当前作品的角色，点「一键接入」，新开 Gemini 会话即可使用。连接写入用户级配置，支持核对和断开。本地写作任务不需要注册 MCP。
- 叙炉在作品工作区使用 [Gemini CLI 非交互模式](https://geminicli.com/docs/cli/headless/)工作，限制工具、扩展和 MCP，仅读取成功结果的 response。CLI 仍使用自己的登录和会话存储，稿件可能通过所选客户端发送给服务商。叙炉不读取或转换 CLI 登录凭据。
- 本机验证版本为 `@google/gemini-cli@0.73.0`。可按[官方文档](https://geminicli.com/docs/get-started/installation/)安装到 PATH，也可在 macOS 独立安装到叙炉目录。Windows 安装包和便携版均不包含 Node.js 和外部 CLI。

```sh
npm install --prefix "$HOME/Library/Application Support/Forge Studio/clients/gemini" --ignore-scripts --no-audit --no-fund --save-exact @google/gemini-cli@0.73.0
```

## 在写作台运行外部 Agent

点右侧「本地 Agent」。已安装的 Codex、Claude Code、Gemini CLI、DeepSeek Harness（DSH）、WorkBuddy Code 和 Ollama 会出现在选项里。客户端须已完成自身配置。可在启动应用前用 `FORGE_CLI_DIR` 指向可信的可执行文件目录。

「快速选择校验员」只改校验员，主笔保持不变。初次使用且检测到 DSH 时预选 Flash。点「保存分工」可保存角色配置，不调用模型。「测试校验员」会向每位选中的校验员发出一次示例请求，检查登录、模型路由与报告格式，可能消耗额度，不会将书库正文放入测试请求，也不写入报告。测试通过不代表能够识别所有矛盾。

- **DSH** 使用 [headless 命令](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/cli-help.md)，自动查找 DeepSeek Harness.app 内置的 dsh。模型留空沿用 headless 配置。Flash 预设传入 `deepseek-official/deepseek-flash`，需要对应的凭据和可用额度。也可以填已在 headless 配置过的 `provider/model`。单次临时补丁关闭内置文件、终端、网络和子任务工具，使用只读权限。自定义插件和 DSH 自身的会话留存由其配置决定。
- **WorkBuddy Code** 使用腾讯的 [CodeBuddy CLI](https://www.codebuddy.cn/docs/cli/quickstart)。点「登录 WorkBuddy Code」打开终端，按提示用原账号登录，必要时输入 `/login`。按 [腾讯国内个人版说明](https://www.codebuddy.cn/docs/workbuddy/Pricing)，WorkBuddy 与 WorkBuddy Code 同账号共享积分。快捷选项使用客户端默认模型。旧分工中的 `fast-model` 会保留，可通过「选模型」替换。积分消耗以客户端为准。CLI 禁用内置工具、外部 MCP 和会话持久化，仅读取最终成功结果。
- **Ollama** 要离线使用，请选本机已经下载的模型。叙炉不检测远程服务价格或自动更换客户端。
- 只查正文或只查细纲时仅调用校验员。完整任务先调用低成本校验员预检，通过后用高质量主笔生成一份候选稿，再由校验员复核。两种角色可用不同的客户端或同一客户端的不同模型。请按自己的套餐选择，程序不会查询价格。模型名留空使用客户端默认模型，Ollama 需填已安装的模型名。
- 正文复核失败不会丢失候选稿。在「候选稿」中选择「复核」可只重试最后一步。已有硬冲突不会因又一份通过报告自动解除。写前和写后均无硬冲突时，作者才能采纳，再单独确认定稿。
- 任务在后台运行，可停止。桌面任务总超时 15 分钟。校验输入包括设定、目录、当前章节、前后各两章的细纲和最多各 2500 字片段，以及用相邻字符对重合度检索的最多 5 段远章原文。检索与模型都可能遗漏事实，重要约束宜写进设定。
- 本地调用指在本机创建进程，客户端可能连接云端并消耗额度。Codex 使用临时会话、只读沙箱并忽略用户配置文件，Claude Code 禁用内置工具并限制 MCP，分别从标准输入接收材料。客户端仍使用自身的认证系统。需要离线推理时选择已在本地配置好的离线模型。书库只记住角色、客户端和模型名。

## 云文档

在顶部点「云文档」，或点「工作区 → 设置云端文件夹」。首次使用从腾讯文档、Notion、Google 文档、通用 MCP 中选择服务。腾讯和 Notion 可直接点授权，Google 需使用官方服务，先启用 Drive API，选择桌面 OAuth 客户端 JSON 并勾选 Drive 元数据读取权限。Notion 和 Google 用户请在浏览器确认权限后返回应用，10 分钟内点击「已授权，保存服务」。已有令牌或自建网关可展开手动配置。自定义服务须可信，通用 MCP 应支持 read_document（返回 text、version）与 write_document（接收 id、text、expectedVersion）。

腾讯文档授权页打开后，请保持叙炉的云文档面板开启。在浏览器确认后，叙炉会自动检测授权并保存账号。如果本书尚未绑定目录，叙炉会进入第 2 步，列出首页文件夹。选择文件夹或粘贴链接，再点「验证并绑定」。绑定不会自动同步书稿。10 分钟内关闭面板再从「工作区 → 设置云端文件夹」进入，可以继续同一次授权，点「重新打开同一授权页」核对。退出应用、取消或过期后要重新授权。若网页已成功但保存仍失败，点「使用个人 Token」，从[腾讯文档官方管理页](https://docs.qq.com/open/auth/mcp.html)获取个人 Token，粘贴到叙炉后点「验证并保存账号」。此入口只向腾讯文档官方服务验证，不必提供自定义地址。请勿在聊天中发送 Token 或授权链接。

每本书可绑定一个已有云端目录。连接服务后，选择文件夹或粘贴链接、ID，点「验证并绑定」。只核对目录，不会创建文件夹、导入正文、上传书稿或改变外部 Agent 的本地工作区。

| 文档服务 | 可同步的范围 |
| --- | --- |
| 腾讯文档 | 点「从腾讯文档首页选择」或粘贴文件夹链接。包含最多五层子目录，跳过快捷方式。支持指定目录的新建工具会将副本建在绑定文件夹下。 |
| Google Drive | 粘贴文件夹链接或 ID，仅包含直属 Google 文档，跳过快捷方式。 |
| Notion | 粘贴父页面链接或 ID，仅包含直属子页面，普通链接不算子页面。 |
| 通用 MCP | 无标准文件夹接口，仅在本书未绑定目录时支持手填单篇文档 ID。 |

- 「查看项目文档」和搜索只显示目录内的文档。粘贴文档 ID 或使用已有关联也会核对归属，目录不完整或文档移走时会停止同步。此范围仅约束叙炉操作，平台授权范围保持不变。
- 更换云端目录需先点「解除文件夹绑定」。两端文件都会保留，原目录的文档关联和预览失效。
- 在「故事设定」中编辑全书大纲和设定。在「云文档」中选择本章正文、本章细纲、全书大纲、故事设定或未归档的单篇资料。每项分别关联一份独立文档。搜索或粘贴链接，点「对照本地与云端」。腾讯文档支持留空 ID 来创建副本，其他服务请先准备一份专用页面。
- 普通保存只写本地。两端内容不同时先核对，双方都修改时不会覆盖原云文档。拉取会产生本地新版本，并使相关定稿和校验失效。章节从「版本记录」恢复，设定与全书大纲在「故事设定」中载入旧版后保存。推送后须回读一致才更新关联。腾讯智能文档仅在能定位唯一改动的纯文本块时允许单段更新，请暂停其他端编辑。复杂改动可推送新副本，原文档保留。
- 书库记录服务别名和类型、服务地址指纹、目录名和 ID、绑定标识、文档 ID、同步时间和摘要。服务令牌与 OAuth 凭据单独明文存于 `~/Library/Application Support/Forge Studio/documents.json`（macOS 权限 0600，Windows 使用本地用户目录继承的权限），不自动导入 DSH 凭据。移除本机服务不会撤销平台授权。外部写作 Agent 没有云文档操作工具。
- 云文档适配器使用本机 Node.js 22+，应用已包含所有适配代码，无需安装 npm 包。代码取自本工作区小说锻炉的文档适配模块，授权与变更说明见 [NOTICE](cloud/vendor/NOTICE) 和 [LICENSE](cloud/vendor/LICENSE)。未配置服务时可以正常离线写作。

## 外部 MCP 接入

右上「MCP 接入」会识别本机 Codex、Claude Code、Gemini CLI 及 WorkBuddy Code CLI。WorkBuddy 桌面版可能使用独立的 MCP 配置。DSH 可在「本地 Agent」中直接运行，暂未提供一键注册 DSH 的外部 MCP 配置。选择客户端及角色，点击「一键接入」即可，无需复制。叙炉会调用客户端自己的命令，在当前用户范围内添加这本书的服务，读回配置核对结果。新开会话或重启客户端后生效。各书和角色的连接独立，可在同一处断开。断开后已运行的会话可能需要重启。遇到同名但路径或参数不同的服务，叙炉不会替换或移除。移动应用或书库前请先断开。其他客户端可点「其他客户端 · 复制配置」。只在写作台内运行「本地 Agent」无需接入 MCP。

客户端通过 stdio 启动 `forge-mcp`，GUI 无需常开。只将配置交给可信的客户端。书籍范围是 MCP 服务的边界，不能限制另外拥有本机文件权限的程序。

| 角色 | 工具 |
| --- | --- |
| reader | books、context、search、materials |
| writer | 与 reader 相同，另可 propose |
| reviewer | 与 reader 相同，另可 review |
| publisher | 只有 submission，限已定稿、无冲突的指定章 |

命令行默认 reader，未指定 `--book` 时可访问整个书库。GUI 配置会附上该参数。协议参照 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)。每次调用返回的文本为 JSON 或错误说明。推荐按下列顺序使用。

1. `context` 传入整数 book 与 chapter，保存返回的 epoch。可用 `search` 传 book 和 query 在全书正文、细纲和授权资料中查找。对同一章再次调用 context 可传 proposal 获取候选正文。
2. 校验员调 `review`，传 book、chapter、epoch、agent、phase 为 pre 和 report。report 包含非空 summary 与 issues 数组。单项需包含 level（block 或 note）、reason、evidence、suggestion、quote。
3. 主笔调 `propose`，传 book、chapter、epoch、agent、body，取得整数 proposal。
4. 校验员读回候选稿，调用 `review`，phase 改为 post，携带 proposal。省略 proposal 时复核的是当前正文。工具端没有采纳、定稿或发布接口。
5. 单独的投稿助手可用 `submission`，参数为 book、chapter 和 platform（qidian 或 fanqie）。不会写入平台。

## 起点与番茄

「投稿」按平台打开作家入口，支持单独复制标题、正文或草稿包。批量导出只含无冲突的定稿。UTF-8 分章 TXT 的首行为章号与标题，另有 manifest.json 记录版本、原名、正文 SHA-256 与跳过的章号。文件名中的不安全字符会替换为下划线，过长标题在 TXT 标题行与文件名中同步截短，投稿前请核对。

可选的 Chrome 扩展位于 `extension/`。在扩展管理页打开开发者模式，加载该未打包目录。在自己的作品下打开空白章节页，核实作品、卷和章号，在扩展弹窗粘贴「复制草稿包」的内容，先核对摘要，再点「填入空白页」。平台可能自动保存。扩展只在用户点击时检查当前标签页，拒绝覆盖非空编辑器。若平台更改页面或字段不唯一，请手动复制。可再次粘贴草稿包点「核对当前页」，它比较当前页标题和非空段落，无法证明服务器已保存。登录、排版核验、AI 使用声明和正式发布由作者在平台完成。

[调研记录与来源](docs/platform-research.md) 包含 DSH 插件对比、文件格式及授权边界。浏览器适配仅用离线页面样本测试过，尚未用真实作者账号实测。

## 构建与验证

[创作引擎架构](docs/architecture.md) 介绍领域模型、应用服务、仓储接口和各入口的职责。

Windows x64 可安装 Rust stable 的 MSVC 工具链和 Visual Studio 的 C++ 桌面开发工具，使用以下命令构建。打包脚本另需 Python 3。

```powershell
cargo build --locked --release --bins --features pipeline
py -3 scripts/bundle_windows.py
```

生成 MSI 还需要 msitools 0.106 的 `wixl`、`msibuild` 和 `msiinfo`。将它们加入 PATH 后给打包脚本追加 `--msi`。MSI 和 ZIP 使用同一份文件清单，输出到 `dist/`。

Windows 默认书库位于 `%USERPROFILE%\Documents\叙炉书库`，API 和云文档配置位于 `%LOCALAPPDATA%\Forge Studio`。外部 CLI 支持在 PATH 或 FORGE_CLI_DIR 内查找 .exe 和 .cmd。只在使用云文档时需要 Node.js 22+。已配置 GNU 交叉编译器和 Rust 目标时也可运行 `python3 scripts/bundle_windows.py --target x86_64-pc-windows-gnu`。

如在另一台 Mac 上安装 WorkBuddy Code CLI，可以使用 PATH 内的 `codebuddy`，或将官方包独立安装到叙炉的用户目录。后者只在本机安装，不包含在应用包中。

```sh
npm install --prefix "$HOME/Library/Application Support/Forge Studio/clients/workbuddy" --ignore-scripts --no-audit --no-fund --save-exact @tencent-ai/codebuddy-code@2.191.0
```

需要 macOS、Xcode 命令行工具和 Rust stable。执行 `scripts/bundle.sh` 构建本机架构、临时签名的应用包。安装 `dmgbuild` 2.0 后，执行 `scripts/bundle.sh release --dmg` 可同时生成带「应用程序」快捷方式的 DMG。两个平台的打包脚本均支持用 `FORGE_NOTICES` 指定第三方许可说明文件的绝对路径。

源码运行可先执行 `cargo build --bins --features pipeline` 再启动 `target/debug/forge-studio`。不启用 pipeline 时可独立编译书库和 MCP 服务。

CPUI 测试在临时书库验证中文预编辑、提交、撤销重做、切章、冲突保护和面板关闭。用 `CPUI_UPDATE_SNAPSHOTS=1 cargo test --release --bin forge-studio locate_ime_undo_redo_save` 更新示例图片。

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo build --bins --features pipeline --example seed_test_library
python3 scripts/test_local.py
python3 scripts/test_pipeline.py
python3 scripts/test_profiles.py
# 可选，需要 /Applications/DeepSeek Harness.app 与上述独立安装的 WorkBuddy Code，使用临时账户目录和本地模拟模型
python3 scripts/test_agent_clients.py
# 可选，需 Gemini CLI，使用隔离目录和本机模拟服务
python3 scripts/test_gemini.py
# 可选的互操作测试使用 Node.js 22+ 和独立临时目录
deps=$(mktemp -d)
npm install --prefix "$deps" jsdom @modelcontextprotocol/sdk
NODE_PATH="$deps/node_modules" node scripts/test_bridge.cjs
node scripts/test_cloud_folders.mjs
node --test scripts/test_tencent_auth.mjs
```

独立的 `forge-pipeline 作品编号 章号 [generate|check|pre|probe|retry 提案编号]` 直接调用创作引擎，外部客户端仍通过独立的 MCP 服务访问书库。主要角色分别读取 `FORGE_WRITER_` 和 `FORGE_REVIEWER_` 前缀的环境变量。本地方式指定 CLI（codex、claude、gemini、dsh、codebuddy、ollama）和 MODEL。未指定 CLI 的角色会使用 OpenAI 兼容方式，需设置 BASE、MODEL、KEY。BASE 填到版本目录，程序追加 /chat/completions。设定 `FORGE_PARALLEL=1` 时，第二校验员读取 `FORGE_SECONDARY_` 前缀的同类变量。凭据不要写入工程或书库。模拟测试不需要真实密钥。
