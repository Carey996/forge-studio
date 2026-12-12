// Used by the CLI integration scripts only. Never included in either bundle.
#[path = "../tests/support/mod.rs"]
mod support;
fn main() -> anyhow::Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("缺少临时测试目录"))?;
    support::seed(std::path::Path::new(&root))
}
