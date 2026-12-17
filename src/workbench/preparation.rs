// Templates remain ordinary Markdown. A source pointer pins an immutable
// revision in this book without copying a private title or text into a draft.
use super::materials::MaterialScope;

pub(super) struct Module {
    pub description: &'static str,
    pub templates: [(&'static str, &'static str); 3],
}

pub(super) fn module(scope: MaterialScope) -> Option<Module> {
    Some(match scope {
        MaterialScope::Planning => Module {
            description: "先确定读者和故事承诺，再安排冲突、转折和连载节奏。策划不会改写全书大纲。",
            templates: [
                (
                    "选题定位",
                    "## 一句话故事\n\n\n## 目标平台与读者\n\n\n## 类型与核心卖点\n\n\n## 同类作品与差异\n\n\n## 开篇承诺与兑现方式\n\n\n## 待调研问题\n",
                ),
                (
                    "剧情设计",
                    "## 目标章节与剧情目标\n\n\n## 人物动机与阻力\n\n\n## 冲突升级与关键选择\n\n\n## 伏笔与回收\n\n\n## 结尾悬念\n",
                ),
                (
                    "连载计划",
                    "## 目标字数与更新频率\n\n\n## 分卷里程碑\n\n\n## 本周写作安排\n\n\n## 存稿与交稿日期\n\n\n## 读者反馈与调整\n",
                ),
            ],
        },
        MaterialScope::Research => Module {
            description: "记录出处与核验结果，把可用的细节和仍有疑问的说法分开。保存后可据此创建策划。",
            templates: [
                (
                    "来源笔记",
                    "## 调研问题\n\n\n## 来源与出处\n\n- 作者或机构\n- 书名、页码或网址\n- 发布与访问日期\n\n## 关键发现\n\n\n## 可用于哪些章节\n\n\n## 仍需核实\n",
                ),
                (
                    "事实核验",
                    "## 待核实的说法\n\n\n## 支持证据与出处\n\n\n## 相反证据与出处\n\n\n## 核验结论与适用范围\n\n待核实\n\n## 对情节的影响\n",
                ),
                (
                    "同类作品分析",
                    "## 作品、作者与平台\n\n\n## 目标读者与卖点\n\n\n## 开篇如何吸引读者\n\n\n## 冲突与转折节奏\n\n\n## 读者反馈与出处\n\n\n## 自己的差异化方向\n",
                ),
            ],
        },
        MaterialScope::Library => return None,
    })
}

pub(super) fn linked_draft(target: MaterialScope, id: u64, version: u64) -> String {
    let outline = if target == MaterialScope::Planning {
        "## 可用的调研结论\n\n\n## 情节设计\n\n\n## 需要继续核实的细节\n"
    } else {
        "## 策划中的疑问\n\n\n## 来源与出处\n\n\n## 核验结果\n\n\n## 对策划的建议\n"
    };
    format!("> 关联资料 #{id} · v{version}\n\n{outline}")
}

pub(super) fn source(body: &str) -> Option<(u64, u64)> {
    let line = body.lines().next()?.strip_prefix("> 关联资料 #")?;
    let (id, version) = line.split_once(" · v")?;
    Some((id.parse().ok()?, version.parse().ok()?))
}
