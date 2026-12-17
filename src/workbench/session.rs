use super::*;
fn state_text<'a>(state: &'a Value, key: &str) -> Result<&'a str> {
    state
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("书稿快照缺少字段 {key}"))
}
fn state_array<'a>(state: &'a Value, key: &str) -> Result<&'a [Value]> {
    state
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .with_context(|| format!("书稿快照字段 {key} 不是数组"))
}
fn state_optional_array<'a>(state: &'a Value, key: &str) -> Result<&'a [Value]> {
    match state.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .with_context(|| format!("书稿快照字段 {key} 不是数组")),
    }
}
fn draft_text<'a>(draft: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str> {
    draft
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("书稿快照缺少 draft.{key}"))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Scope {
    pub(super) book: u64,
    pub(super) chapter: u64,
    pub(super) epoch: u64,
}
impl Scope {
    pub(super) fn fill(&self, mut request: Value) -> Result<Value> {
        ensure!(request.is_object(), "书稿请求必须是 JSON 对象");
        for (key, value) in [
            ("book", self.book),
            ("chapter", self.chapter),
            ("epoch", self.epoch),
        ] {
            let missing = match request.get(key) {
                None => true,
                Some(value) => value.is_null(),
            };
            if missing {
                request[key] = json!(value);
            }
        }
        Ok(request)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Draft<'a> {
    pub(super) title: &'a str,
    pub(super) outline: &'a str,
    pub(super) body: &'a str,
}
impl<'a> Draft<'a> {
    fn read(state: &'a Value) -> Result<Self> {
        let draft = state
            .get("draft")
            .context("书稿快照缺少 draft 对象")?
            .as_object()
            .context("书稿快照的 draft 格式无效")?;
        Ok(Self {
            title: draft_text(draft, "title")?,
            outline: draft_text(draft, "outline")?,
            body: draft_text(draft, "body")?,
        })
    }
}
#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub(super) id: u64,
    pub(super) epoch: u64,
    pub(super) agent: String,
    pub(super) reviews: Vec<Value>,
    pub(super) acceptable: bool,
}
impl Candidate {
    pub(super) fn read(items: &[Value], acceptable: &[u64]) -> Result<Vec<Self>> {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let object = item
                    .as_object()
                    .with_context(|| format!("候选稿 #{index} 格式无效"))?;
                let id = object
                    .get("id")
                    .and_then(Value::as_u64)
                    .with_context(|| format!("候选稿 #{index} 缺少有效编号 id"))?;
                let epoch = object
                    .get("epoch")
                    .and_then(Value::as_u64)
                    .with_context(|| format!("候选稿 #{id} 缺少有效版本 epoch"))?;
                let agent = object
                    .get("agent")
                    .and_then(Value::as_str)
                    .with_context(|| format!("候选稿 #{id} 缺少 agent"))?;
                let reviews = object
                    .get("reviews")
                    .and_then(Value::as_array)
                    .with_context(|| format!("候选稿 #{id} 缺少 reviews 列表"))?
                    .clone();
                Ok(Self {
                    id,
                    epoch,
                    agent: agent.to_owned(),
                    reviews,
                    acceptable: acceptable.contains(&id),
                })
            })
            .collect()
    }
    pub(super) fn stale(&self, scope: Scope) -> bool {
        self.epoch != scope.epoch
    }
    pub(super) fn blocked(&self) -> bool {
        blocked_records(&self.reviews)
    }
    pub(super) fn can_accept(&self, dirty: bool) -> bool {
        !dirty && self.acceptable
    }
}
#[derive(Clone, Debug)]
pub(super) struct TocEntry {
    pub(super) chapter: u64,
    pub(super) title: String,
    pub(super) count: u64,
    pub(super) signed: bool,
    pub(super) pending: u64,
    pub(super) issues: bool,
}
impl TocEntry {
    pub(super) fn read(items: &[Value]) -> Result<Vec<Self>> {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let object = item
                    .as_object()
                    .with_context(|| format!("章节目录第 {} 项格式无效", index + 1))?;
                let chapter = object
                    .get("chapter")
                    .and_then(Value::as_u64)
                    .with_context(|| format!("章节目录第 {} 项缺少有效章号", index + 1))?;
                let title = object
                    .get("title")
                    .and_then(Value::as_str)
                    .with_context(|| format!("第 {chapter} 章目录缺少标题"))?;
                let count = object
                    .get("count")
                    .and_then(Value::as_u64)
                    .with_context(|| format!("第 {chapter} 章目录缺少字数"))?;
                let signed = object
                    .get("signed")
                    .and_then(Value::as_bool)
                    .with_context(|| format!("第 {chapter} 章目录缺少定稿状态"))?;
                let pending = object
                    .get("pending")
                    .and_then(Value::as_u64)
                    .with_context(|| format!("第 {chapter} 章目录缺少待处理候选数"))?;
                let issues = object
                    .get("issues")
                    .and_then(Value::as_bool)
                    .with_context(|| format!("第 {chapter} 章目录缺少冲突状态"))?;
                Ok(Self {
                    chapter,
                    title: title.to_owned(),
                    count,
                    signed,
                    pending,
                    issues,
                })
            })
            .collect()
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct WorkspaceView<'a> {
    pub(super) path: Option<&'a str>,
    pub(super) error: Option<&'a str>,
    pub(super) custom: bool,
}
impl<'a> WorkspaceView<'a> {
    pub(super) fn read(value: &'a Value) -> Result<Self> {
        let object = value.as_object().context("工作区状态格式无效")?;
        let error = match object.get("error") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) => Some(value.as_str()),
            Some(_) => return Err(anyhow::anyhow!("工作区状态的 error 不是字符串")),
        };
        let path = match object.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) => Some(value.as_str()),
            Some(_) => return Err(anyhow::anyhow!("工作区状态的 path 不是字符串")),
        };
        let custom = match object.get("custom") {
            None => false,
            Some(value) => value.as_bool().context("工作区状态的 custom 不是布尔值")?,
        };
        Ok(Self {
            path,
            error,
            custom,
        })
    }
}
pub(super) struct Manuscript<'a> {
    pub(super) scope: Scope,
    pub(super) serial: u64,
    pub(super) name: &'a str,
    pub(super) exe: &'a str,
    pub(super) lore: &'a str,
    pub(super) plan: &'a str,
    pub(super) toc: std::sync::Arc<[TocEntry]>,
    pub(super) draft: Draft<'a>,
    pub(super) candidates: std::sync::Arc<[Candidate]>,
    pub(super) can_approve: bool,
    pub(super) signed: bool,
    pub(super) pre: &'a [Value],
    pub(super) post: &'a [Value],
    pub(super) expired_pre: &'a [Value],
    pub(super) expired_post: &'a [Value],
    pub(super) versions: &'a [Value],
    pub(super) reference_dates: &'a [Value],
    pub(super) materials: &'a [Value],
    pub(super) workspace: WorkspaceView<'a>,
    pub(super) cloud_folder: &'a Value,
    pub(super) links: &'a Value,
}
impl<'a> Manuscript<'a> {
    pub(super) fn can_finalize(&self, dirty: bool) -> bool {
        !dirty && self.can_approve
    }
}
// Rebuild only when installing a new desktop response, never per widget/frame.
#[derive(Default)]
pub(super) struct BookLists {
    pub(super) toc: std::sync::Arc<[TocEntry]>,
    pub(super) candidates: std::sync::Arc<[Candidate]>,
}
impl BookLists {
    pub(super) fn read(state: &Value) -> Result<Self> {
        if state.get("book").is_some_and(Value::is_null) {
            return Ok(Self::default());
        }
        let toc = TocEntry::read(state_array(state, "toc")?)?;

        let acceptable = state_array(state, "acceptable")?
            .iter()
            .enumerate()
            .map(|(index, value)| {
                value
                    .as_u64()
                    .with_context(|| format!("可采纳候选稿第 {} 项格式无效", index + 1))
            })
            .collect::<Result<Vec<_>>>()?;
        let candidates = Candidate::read(state_array(state, "candidates")?, &acceptable)?;
        Ok(Self {
            toc: toc.into(),
            candidates: candidates.into(),
        })
    }
}
pub(super) struct Snapshot<'a> {
    pub(super) home: &'a str,
    pub(super) library: &'a [Value],
    pub(super) book: Option<Manuscript<'a>>,
}
impl<'a> Snapshot<'a> {
    pub(super) fn read(state: &'a Value) -> Result<Self> {
        Self::with_lists(state, None)
    }
    pub(super) fn with_lists(state: &'a Value, cached: Option<&BookLists>) -> Result<Self> {
        let root = state
            .as_object()
            .context("书稿状态格式无效：应为 JSON 对象")?;
        let home = root
            .get("home")
            .and_then(Value::as_str)
            .context("书库状态缺少 home")?;
        let library = root
            .get("library")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .context("书库状态缺少 library 列表")?;
        let book = root.get("book").context("书稿状态缺少 book 字段")?;
        if book.is_null() {
            return Ok(Self {
                home,
                library,
                book: None,
            });
        }
        let book_id = book.as_u64().context("书稿状态缺少有效的作品编号 book")?;
        let chapter = root
            .get("chapter")
            .and_then(Value::as_u64)
            .context("书稿状态缺少有效的章节编号 chapter")?;
        let epoch = root
            .get("epoch")
            .and_then(Value::as_u64)
            .context("书稿状态缺少有效的书稿版本 epoch")?;
        let serial = root
            .get("serial")
            .and_then(Value::as_u64)
            .context("书稿状态缺少有效的序列号 serial")?;
        let draft = Draft::read(state)?;
        let parsed;
        let lists = match cached {
            Some(lists) => lists,
            None => {
                parsed = BookLists::read(state)?;
                &parsed
            }
        };
        let can_approve = root
            .get("canApprove")
            .and_then(Value::as_bool)
            .context("书稿状态缺少定稿资格 canApprove")?;
        let signed = root
            .get("signed")
            .and_then(Value::as_bool)
            .context("书稿状态缺少定稿状态 signed")?;
        let workspace =
            WorkspaceView::read(root.get("workspace").context("书稿状态缺少 workspace")?)?;
        Ok(Self {
            home,
            library,
            book: Some(Manuscript {
                scope: Scope {
                    book: book_id,
                    chapter,
                    epoch,
                },
                serial,
                name: state_text(state, "name")?,
                exe: state_text(state, "exe")?,
                lore: state_text(state, "lore")?,
                plan: state_text(state, "plan")?,
                toc: lists.toc.clone(),
                draft,
                candidates: lists.candidates.clone(),
                can_approve,
                signed,
                pre: state_array(state, "pre")?,
                post: state_array(state, "post")?,
                expired_pre: state_optional_array(state, "expiredPre")?,
                expired_post: state_optional_array(state, "expiredPost")?,
                versions: state_array(state, "versions")?,
                reference_dates: state_array(state, "referenceDates")?,
                materials: state_array(state, "materials")?,
                workspace,
                cloud_folder: root
                    .get("cloudFolder")
                    .context("书稿状态缺少 cloudFolder")?,
                links: root.get("links").context("书稿状态缺少 links")?,
            }),
        })
    }
    pub(super) fn require_book(&self) -> Result<&Manuscript<'a>> {
        self.book.as_ref().context("当前没有打开的稿件")
    }
}
#[derive(Default)]
pub(super) struct EditorSession {
    pub(super) title: String,
    pub(super) outline: String,
    pub(super) body: String,
    pub(super) count: usize,
    pub(super) dirty: Option<Instant>,
    pub(super) failed: bool,
    pub(super) generation: u64,
    pub(super) locate: Option<String>,
    pub(super) tabs: Vec<u64>,
    pub(super) filter: String,
    pub(super) reveal_chapter: bool,
    pub(super) focus: bool,
    pub(super) expanded: bool,
    pub(super) proposals: bool,
}
impl EditorSession {
    pub(super) fn clear_editor(&mut self) {
        self.title.clear();
        self.outline.clear();
        self.body.clear();
        self.count = 0;
        self.dirty = None;
        self.failed = false;
        self.generation = 0;
        self.locate = None;
    }
    pub(super) fn load_draft(&mut self, draft: &Draft<'_>) {
        self.generation += 1;
        self.title = draft.title.to_owned();
        self.outline = draft.outline.to_owned();
        self.body = draft.body.to_owned();
        self.count = count(&self.body);
        self.dirty = None;
        self.failed = false;
        self.locate = None;
    }
}
