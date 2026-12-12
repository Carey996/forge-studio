use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Block,
    Note,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    pub level: Level,
    pub reason: String,
    pub evidence: String,
    pub suggestion: String,
    pub quote: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub summary: String,
    pub issues: Vec<Issue>,
}

impl Review {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.summary.trim().is_empty()
                && self.summary.len() <= 12000
                && self.issues.len() <= 50,
            "校验摘要为空或报告过长"
        );
        for i in &self.issues {
            ensure!(
                [&i.reason, &i.evidence, &i.suggestion]
                    .iter()
                    .all(|s| !s.trim().is_empty()),
                "请提供原因、依据和建议"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub agent: String,
    pub date: u64,
    #[serde(flatten)]
    pub review: Review,
}

pub fn blocked(records: &[Record]) -> bool {
    records
        .iter()
        .any(|r| r.review.issues.iter().any(|i| i.level == Level::Block))
}

#[derive(Clone, Copy)]
pub enum ReviewTarget {
    Outline,
    Manuscript,
    Proposal(u64),
}
