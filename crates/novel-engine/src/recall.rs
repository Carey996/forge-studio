// Lexical recall, bounded per chapter so one repetitive passage doesn't crowd out other evidence.
use crate::{Excerpt, NovelEngine, Related};
use anyhow::Result;
use novel_domain::Book;

use std::collections::HashSet;
fn pairs(text: &str) -> HashSet<(char, char)> {
    text.chars()
        .zip(text.chars().skip(1))
        .filter(|(a, b)| a.is_alphanumeric() && b.is_alphanumeric())
        .collect()
}
impl NovelEngine<'_> {
    pub(crate) fn recall(&self, id: u64, b: &Book, n: usize) -> Result<Vec<Related>> {
        let h = b.chapter(n)?.head();
        let mut keys = pairs(&h.title);
        keys.extend(pairs(&self.repo.text(id, &h.outline)?));
        let body = pairs(&self.repo.text(id, &h.body)?);
        let mut best = Vec::new();
        for (i, c) in b.chapters.iter().enumerate() {
            let chapter = i + 1;
            if chapter.abs_diff(n) <= 2 {
                continue;
            }
            let text = self.repo.text(id, &c.head().body)?;
            let mut winner = (0, String::new());
            // Keep adjacent dialogue together and overlap 60 characters across boundaries.
            let mut chars = text.chars();
            loop {
                let excerpt: String = chars.clone().take(300).collect();
                let terms = pairs(&excerpt);
                let score =
                    terms.intersection(&keys).count() * 4 + terms.intersection(&body).count();
                if score > winner.0 {
                    winner = (score, excerpt);
                }
                if chars.clone().nth(300).is_none() {
                    break;
                }
                chars.nth(239);
            }
            if winner.0 >= 4 {
                best.push((winner.0, chapter, winner.1));
            }
        }
        best.sort_by_key(|item| std::cmp::Reverse(item.0));
        Ok(best
            .into_iter()
            .take(5)
            .map(|(_, chapter, excerpt)| Related { chapter, excerpt })
            .collect())
    }
}

impl NovelEngine<'_> {
    // Send at most twelve excerpts, even for a library full of long references.
    // Title matches and chapter outlines carry more weight than incidental prose.
    pub(crate) fn material_context(&self, book: u64, b: &Book, n: usize) -> Result<Vec<Excerpt>> {
        let h = b.chapter(n)?.head();
        let mut keys = pairs(&h.title);
        keys.extend(pairs(&self.repo.text(book, &h.outline)?));
        let body = pairs(&self.repo.text(book, &h.body)?);
        let score = |s: &str| {
            let terms = pairs(s);
            terms.intersection(&keys).count() * 4 + terms.intersection(&body).count()
        };
        let mut best = Vec::new();
        let mut full = Vec::new();
        let mut characters = 0;
        for (i, m) in b.documents.materials.iter().enumerate() {
            let r = m.head();
            if !r.visible() {
                continue;
            }
            let text = self.repo.material_text(book, b, i + 1, m.revision())?;
            characters += text.chars().count();
            if characters <= 8400 && full.len() < 13 {
                full.push(Excerpt {
                    id: i + 1,
                    kind: r.kind.clone(),
                    title: r.title.clone(),
                    offset: 0,
                    excerpt: text.clone(),
                });
            }
            let title = score(&r.title);
            let mut chunks = Vec::new();
            let mut chars = text.chars().peekable();
            let mut offset = 0;
            while chars.peek().is_some() {
                let excerpt: String = chars.by_ref().take(700).collect();
                let rank = score(&excerpt) + title * 5;
                if offset == 0 || rank > 0 {
                    chunks.push((rank, offset, excerpt));
                    chunks.sort_by_key(|c| std::cmp::Reverse(c.0));
                    chunks.truncate(3);
                }
                offset += 700;
            }
            for (rank, offset, excerpt) in chunks {
                best.push((
                    rank,
                    Excerpt {
                        id: i + 1,
                        kind: r.kind.clone(),
                        title: r.title.clone(),
                        offset,
                        excerpt,
                    },
                ));
            }
            best.sort_by_key(|c| std::cmp::Reverse(c.0));
            best.truncate(12);
        }
        if characters <= 8400 && full.len() <= 12 {
            return Ok(full);
        }
        Ok(best.into_iter().map(|(_, v)| v).collect())
    }
}
