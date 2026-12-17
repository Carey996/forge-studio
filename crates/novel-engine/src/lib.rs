//! Use cases shared by the desktop, local worker and MCP transport.
//! Each repository session spans the read, epoch check and manifest commit.
mod commands;
mod queries;
mod recall;
use anyhow::{Result, ensure};
pub use commands::*;
use novel_domain::{Book, Revision};
pub use queries::*;

/// Implementations must serialize access across processes for this session.
/// Immutable content is written before the atomic manifest commit.
pub trait Repository {
    fn ids(&self) -> Result<Vec<u64>>;
    fn read(&self, id: u64) -> Result<Book>;
    fn commit(&self, id: u64, book: &mut Book) -> Result<()>;
    fn text(&self, id: u64, hash: &str) -> Result<String>;
    fn put(&self, id: u64, text: &str) -> Result<String>;
    fn material_text(&self, id: u64, b: &Book, doc: usize, version: usize) -> Result<String>;
    fn put_material(
        &self,
        id: u64,
        doc: usize,
        version: usize,
        revision: &Revision,
        text: &str,
    ) -> Result<()>;
    fn digest(&self, text: &str) -> String;
    fn now(&self) -> u64;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Reader,
    Writer,
    Reviewer,
    Publisher,
    Planner,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Actor {
    Author,
    Agent { role: Role, scope: Option<u64> },
}

pub struct NovelEngine<'a> {
    repo: &'a dyn Repository,
    actor: Actor,
}

impl<'a> NovelEngine<'a> {
    pub fn new(repo: &'a dyn Repository, actor: Actor) -> Self {
        Self { repo, actor }
    }

    fn scope(&self) -> Option<u64> {
        match self.actor {
            Actor::Author => None,
            Actor::Agent { scope, .. } => scope,
        }
    }
    fn check_scope(&self, id: u64) -> Result<()> {
        ensure!(self.scope().is_none_or(|s| s == id), "作品不在授权范围内");
        Ok(())
    }
    fn require_read(&self) -> Result<()> {
        ensure!(
            !matches!(
                self.actor,
                Actor::Agent {
                    role: Role::Publisher,
                    ..
                }
            ),
            "角色无此工具"
        );
        Ok(())
    }
    fn readable(&self, id: u64) -> Result<Book> {
        self.check_scope(id)?;
        self.require_read()?;
        self.repo.read(id)
    }
}
