use anyhow::{Context, Result, bail};
use forge_studio::{mcp::Server, store::default_root};
use novel_engine::Role;
use std::io::{stdin, stdout};

fn main() -> Result<()> {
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
                    _ => bail!("需要 reader、writer、reviewer 或 publisher"),
                }
            }
            _ => bail!(
                "forge-mcp [--home PATH] [--book ID] [--role reader|writer|reviewer|publisher]"
            ),
        }
    }
    server.serve(stdin().lock(), stdout().lock())
}
