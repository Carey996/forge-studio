//! Only test harnesses may populate a disposable library with this manuscript.
mod sample;
use anyhow::{Result, ensure};
use forge_studio::store::{Store, now};
use novel_domain::*;
use std::path::Path;

pub fn seed(root: &Path) -> Result<()> {
    let store = Store::open(root)?;
    ensure!(
        store.ids()?.is_empty() && !root.join("book-1").try_exists()?,
        "测试书库必须为空"
    );
    let mut chapters = Vec::new();
    for (i, (t, o, x)) in sample::chapters().into_iter().enumerate() {
        chapters.push(Chapter {
            versions: vec![novel_engine::version(&store, 1, t, o, x, "示例原稿")?],
            signed: i < 4,
            ..Default::default()
        });
    }
    let mut b = Book {
        name: "雾港来信".into(),
        documents: Default::default(),
        lore: store.put(1, sample::LORE)?,
        epoch: 1,
        serial: 0,
        chapters,
        recycled: Vec::new(),
    };
    b.review(
        5,
        ReviewTarget::Outline,
        Record {
            agent: "提纲校验 · 示例".into(),
            date: now(),
            review: Review {
                summary: "细纲与已知设定相符。".into(),
                issues: vec![],
            },
        },
    )?;
    b.review(
        5,
        ReviewTarget::Manuscript,
        Record {
            agent: "连续性校验 · 示例".into(),
            date: now(),
            review: Review {
                summary: "发现一处时间冲突。".into(),
                issues: vec![sample::conflict()],
            },
        },
    )?;
    store.commit(1, &mut b)
}
