# 起点与番茄如何接入叙炉

2026-12-12 核对本地源码、npm 发行包和公开仓库。未登录作者账号，未写入远端草稿，未提交审核或发布。

**结论**　自有书库负责定稿、版本和投稿文件。作者可在[阅文作家助手](https://write.qq.com/)或[番茄作品管理](https://fanqienovel.com/main/writer/book-manage)核对并提交。检索到的 DSH 方案没有同时提供两站已验证、可直接嵌入的作者端发布接口。番茄有独立草稿工具，起点可参考网页操作和文件格式。作品数据、订阅和稿酬没有接入。

## 插件对比

| 来源与代码位置 | 可借鉴的能力 | 边界及许可 |
| --- | --- | --- |
| 小说锻炉 1.15.3 [平台配置](https://github.com/huangziyuan-general/dsh-novel-forge/blob/63cc0e3a952f10635ea1bcc183a5b73426d6111b/lib/store.js#L214-L215) · [平台审稿](https://github.com/huangziyuan-general/dsh-novel-forge/blob/63cc0e3a952f10635ea1bcc183a5b73426d6111b/lib/platform-review.js#L196) | 按结构、对话、节奏给出建议。起点单章 2,000–4,000 字，番茄 1,500–3,000 字。 | 本地经验值，不能当作平台准入标准。Apache-2.0。 |
| [dsh-novel-write-engine 0.2.20](https://github.com/ThzxxArt/dsh-novel-write-engine/blob/main/rulepacks/default.yaml#L816-L817) · [dsh-tool-writing 0.8.1](https://github.com/x2802490130-prog/dsh-tool-writing/blob/59d2abf175317996d26931220d3f38a76eea775b/lib/tools.js#L2423-L2448) | 前者在规则包里定义字数和对话比例，后者向模型提供双平台审稿任务。 | 两者均为 MIT。建议范围与锻炉不完全相同，都应作为可调整的写作参考。 |
| [dsh-novel 0.1.3](https://github.com/ddedook/dsh-novel) · [dsh-qidian 0.0.1](https://www.npmjs.com/package/dsh-qidian/v/0.0.1) | 前者以工作区和 PGlite 管理人物、世界与章节，供外部 Agent 调用。 | 两者标示 MIT。前者未找到这两站的作者端适配，后者发行包只有说明和元数据。 |
| [码章鲸 0.8.5](https://github.com/thus-zhou/dsh-chapter-whale/blob/v0.8.5/backend/fanqie_auto_publish/publish.py#L155-L175) | 番茄通过 Playwright 操作作者网页，读取分章 TXT。见同文件 `publish_batch` 与 `reconcile_batch`，分开处理发送与结果核对。 | 组合发行标示 GPL-3.0-only。[该适配器授权清单 D1](https://github.com/thus-zhou/dsh-chapter-whale/blob/v0.8.5/docs/license-inventory.md#L102-L111) 仍待核验，未拷入。 |
| [Story Skill 的 DSH 版与平台草稿方案](https://github.com/NingCui29/story-skill/blob/main/skills/story-skill-publish/references/platform-drafts.md) | 冻结正式稿，检查目标和差异，逐章确认保存结果。两站均可准备材料。 | 作者明确区分番茄单样本回读、私有页面配置和起点外部助手流程。起点没有公开实页验证配置。[许可证](https://github.com/NingCui29/story-skill/blob/main/LICENSE) 对商业用途另设授权，本项目仅参考流程。 |

## 文件交接与结果核对

另查了两个非 DSH 项目，用于交叉验证文件格式。

- [番茄 CLI 0.5.3 的解析器](https://github.com/x1ah/fanqie-cli/blob/v0.5.3/src/core.js#L102-L121) 在本地检查章号、标题、正文和工作笔记。[使用说明](https://github.com/x1ah/fanqie-cli/tree/v0.5.3) 将本地检查、存草稿、提交审核与结果查询分开。该工具为第三方 MIT 项目，按分卷配置目录，书名和卷名需自行匹配。
- [跨站发布器的起点配置](https://github.com/rundust1-design/Novel_auto_publish/blob/main/platform_config.py#L44-L52) 和[文件解析](https://github.com/rundust1-design/Novel_auto_publish/blob/main/publish.py#L76-L103) 显示首个非空行作为章标题。该项目使用网页自动化，未见明确复用许可。仅页面跳转不足以证明发布成功。[作家助手产品说明](https://apps.apple.com/cn/app/id1044537226) 也列出网页版域名。

推荐使用 UTF-8，每章一个文件。例如文件名为 `第001章 归港.txt`，正文前放同名标题行。

```text
第001章 归港

雾散了。

船靠岸。
```

此样例已用番茄 CLI 的 `parseChapter` 离线验证，解析得到章号 1、标题「归港」及完整两段正文。首行与文件名中标题不一致时会拒绝。这个结果仅覆盖文件解析，未测远端网页。复制到网页分栏编辑器时，分别填写标题和纯正文，避免重复标题。不要把清单、细纲、批注或未采用的候选稿一起上传。

建议按平台、目标作品、卷、章号和正文摘要核对，尤其留意导出时跳过的未定稿章节。内容变化后重新准备。远端状态不明时先读回核对，不能自动重建，也不能把导出成功记作发布成功。登录、AI 使用声明与最终提交由作者在各站页面完成。

若后续直接引入 MIT 源码，应附原版权与许可文本。直接改用锻炉源码时，应保留 Apache-2.0 许可、适用的版权和 NOTICE 声明，并标注修改。此处仅记录设计与兼容格式，不附带第三方发布脚本或账号状态。
