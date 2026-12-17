use anyhow::{Context, Result, bail};
use forge_studio::{mcp::Server, store::default_root};
use novel_engine::Role;
use std::io::{stdin, stdout};

fn main() -> Result<()> {
    #[cfg(unix)]
    if std::env::args().nth(1).as_deref() == Some("--ide-task") {
        let args: Vec<_> = std::env::args().skip(2).collect();
        anyhow::ensure!(args.len() == 1, "仅允许指定任务角色");
        return forge_studio::bridge::relay(&args[0], stdin().lock(), stdout().lock());
    }
    let mut server = Server {
        root: default_root()?,
        role: Role::Reader,
        scope: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => server.root = args.next().context("缺少目录")?.into(),
            "--book" => server.scope = Some(args.next().context("缺少作品编号")?.parse()?),
            "--role" => {
                server.role = match args.next().as_deref() {
                    Some("writer") => Role::Writer,
                    Some("reviewer") => Role::Reviewer,
                    Some("publisher") => Role::Publisher,
                    Some("reader") => Role::Reader,
                    Some("planner") => Role::Planner,
                    _ => bail!("需要 reader、writer、reviewer、planner 或 publisher"),
                }
            }
            _ => bail!(
                "forge-mcp [--home PATH] [--book ID] [--role reader|writer|reviewer|planner|publisher]"
            ),
        }
    }
    anyhow::ensure!(
        server.role != Role::Planner || server.scope.is_some_and(|id| id > 0),
        "planner 必须通过 --book 绑定单本作品"
    );
    server.serve(stdin().lock(), stdout().lock())
}
