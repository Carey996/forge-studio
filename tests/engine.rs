mod support;
// Exercise the same permissions without MCP schema validation or the GUI.
use anyhow::Result;
use forge_studio::{desktop, mcp::Server, store::Store};
use novel_domain::{Review, ReviewTarget};
use novel_engine::{Actor, Command, NovelEngine, Role};
use serde_json::json;

#[test]
fn engine_enforces_roles_scope_and_epoch_before_writing() -> Result<()> {
    let root = tempfile::tempdir()?;
    support::seed(root.path())?;
    let repo = Store::open(root.path())?;
    let other = repo.create("另一本书", "不应被访问", None, None)?;
    let scoped = |role| {
        NovelEngine::new(
            &repo,
            Actor::Agent {
                role,
                scope: Some(1),
            },
        )
    };
    let writer = scoped(Role::Writer);
    let reviewer = scoped(Role::Reviewer);
    let publisher = scoped(Role::Publisher);
    assert_eq!(writer.books()?.len(), 1);
    assert!(writer.context(other, 1, None).is_err());
    assert!(publisher.books().is_err());
    assert!(publisher.context(1, 1, None).is_err());
    assert!(publisher.submission(1, 1).is_ok());
    assert!(writer.submission(1, 1).is_err());
    let initial = repo.read(1)?;
    assert!(writer.edit(1, Some(1), 1, Command::Approve).is_err());
    let submit = || Command::Propose {
        agent: "主笔",
        body: "候选正文",
    };
    assert!(reviewer.execute(1, 5, 1, submit()).is_err());
    assert!(writer.execute(1, 1, 1, Command::Approve).is_err());
    assert!(writer.execute(1, 5, 0, submit()).is_err());
    assert!(
        writer
            .execute(
                1,
                5,
                1,
                Command::Review {
                    agent: "主笔",
                    target: ReviewTarget::Outline,
                    report: Review {
                        summary: "通过".into(),
                        issues: vec![]
                    }
                }
            )
            .is_err()
    );
    assert_eq!(repo.read(1)?.serial, initial.serial);
    assert!(writer.execute(1, 5, 1, submit())?.proposal.is_some());
    assert_eq!(repo.read(1)?.serial, initial.serial + 1);
    Ok(())
}

#[test]
fn direct_context_matches_mcp_after_desktop_edit() -> Result<()> {
    let root = tempfile::tempdir()?;
    support::seed(root.path())?;
    let state = desktop::handle(
        root.path(),
        &json!({"op":"save_material","book":1,"chapter":5,"epoch":1,
        "title":"作者批注","kind":"参考资料","body":"私有参考文字","shared":false}),
    )?;
    let direct = {
        let repo = Store::open(root.path())?;
        let reader = NovelEngine::new(
            &repo,
            Actor::Agent {
                role: Role::Reader,
                scope: Some(1),
            },
        );
        assert!(reader.materials(1, Some(1)).is_err());
        assert!(reader.search(1, "私有参考文字")?.matches.is_empty());
        let author = NovelEngine::new(&repo, Actor::Author);
        assert_eq!(author.search(1, "私有参考文字")?.matches.len(), 1);
        json!(reader.context(1, 5, None)?)
    };
    let mcp = Server {
        root: root.path().into(),
        scope: Some(1),
        role: Role::Reader,
    };
    assert_eq!(mcp.call("context", &json!({"book":1,"chapter":5}))?, direct);
    assert_eq!(direct["current"], state["draft"]);
    assert_eq!(direct["epoch"], state["epoch"]);
    assert!(!direct.to_string().contains("私有参考文字"));
    Ok(())
}

#[test]
fn batch_reviews_commit_once_or_not_at_all() -> Result<()> {
    let root = tempfile::tempdir()?;
    support::seed(root.path())?;
    let repo = Store::open(root.path())?;
    let engine = NovelEngine::new(
        &repo,
        Actor::Agent {
            role: Role::Reviewer,
            scope: Some(1),
        },
    );
    let old = repo.read(1)?;
    let batch = |summary: String| Command::Reviews {
        target: ReviewTarget::Outline,
        reports: vec![
            (
                "甲".into(),
                Review {
                    summary: "a".repeat(8000),
                    issues: vec![],
                },
            ),
            (
                "乙".into(),
                Review {
                    summary,
                    issues: vec![],
                },
            ),
        ],
    };
    assert!(engine.execute(1, 5, 1, batch(String::new())).is_err());
    assert_eq!(repo.read(1)?.serial, old.serial);
    engine.execute(1, 5, 1, batch("b".repeat(8000)))?;
    let new = repo.read(1)?;
    assert_eq!(new.serial, old.serial + 1);
    assert_eq!(new.chapter(5)?.pre.len(), old.chapter(5)?.pre.len() + 2);
    Ok(())
}

#[test]
fn optional_null_keeps_required_and_unknown_checks() -> Result<()> {
    let root = tempfile::tempdir()?;
    support::seed(root.path())?;
    let server = Server {
        root: root.path().into(),
        role: Role::Writer,
        scope: Some(1),
    };
    let mut args = json!({"book":1,"chapter":5});
    let expected = server.call("context", &args)?;
    args["proposal"] = json!(null);
    assert_eq!(server.call("context", &args)?, expected);
    assert!(
        server
            .call("context", &json!({"book":1,"chapter":null}))
            .is_err()
    );
    args["unknown"] = json!(null);
    assert!(server.call("context", &args).is_err());
    Ok(())
}

#[test]
fn unchanged_save_preserves_serial_and_title_is_searchable() -> Result<()> {
    let root = tempfile::tempdir()?;
    support::seed(root.path())?;
    let repo = Store::open(root.path())?;
    let engine = NovelEngine::new(&repo, Actor::Author);
    let initial = repo.read(1)?;
    let v = initial.chapter(1)?.head();
    engine.execute(
        1,
        1,
        initial.epoch,
        Command::Save {
            title: &v.title,
            outline: &repo.text(1, &v.outline)?,
            body: &repo.text(1, &v.body)?,
        },
    )?;
    assert_eq!(repo.read(1)?.serial, initial.serial);
    let hits = serde_json::to_value(engine.search(1, &v.title)?)?;
    assert_eq!(hits["matches"][0]["section"], "标题");
    Ok(())
}
