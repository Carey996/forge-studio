use super::*;
use similar::{ChangeTag, DiffTag, TextDiff};

#[derive(Default)]
pub(super) struct Preview {
    original: String,
    full: bool,
    blocks: Vec<Block>,
    added: usize,
    removed: usize,
}

struct Block {
    location: String,
    runs: Vec<(ChangeTag, String)>,
}

impl Preview {
    pub(super) fn new(old: &str, new: &str) -> Self {
        let mut view = Self {
            original: old.into(),
            ..Self::default()
        };
        // Share one time budget across the entire chapter, including heavily rewritten passages.
        let until = Instant::now() + Duration::from_millis(100);
        let lines = TextDiff::configure().deadline(until).diff_lines(old, new);
        for op in lines.ops() {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let a = op.old_range();
            let b = op.new_range();
            let location = if a.is_empty() {
                format!("候选稿第 {} 行起 · 新增", b.start + 1)
            } else if b.is_empty() {
                format!("原稿第 {} 行起 · 删除", a.start + 1)
            } else {
                format!("原稿第 {} 行 → 候选稿第 {} 行", a.start + 1, b.start + 1)
            };
            let before = lines.old_slices()[a].concat();
            let after = lines.new_slices()[b].concat();
            let chars = TextDiff::configure()
                .deadline(until)
                .diff_graphemes(&before, &after);
            let mut runs: Vec<(ChangeTag, String)> = vec![];
            for change in chars.iter_all_changes() {
                let tag = change.tag();
                let value = change.value();
                if !value.trim().is_empty() {
                    match tag {
                        ChangeTag::Insert => view.added += 1,
                        ChangeTag::Delete => view.removed += 1,
                        _ => {}
                    }
                }
                if let Some((last, text)) = runs.last_mut()
                    && *last == tag
                {
                    text.push_str(value);
                } else {
                    runs.push((tag, value.into()));
                }
            }
            view.blocks.push(Block { location, runs });
        }
        view
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, candidate: &str) {
        ui.row().gap(8).children(|ui| {
            for (full, label) in [(false, "只看改动"), (true, "全文对照")] {
                let button = ui.button(label);
                if (if self.full == full {
                    button.primary()
                } else {
                    button.outline()
                })
                .clicked()
                {
                    self.full = full;
                }
            }
        });
        if self.full {
            ui.text("当前正文").font_semibold();
            ui.text(&self.original)
                .w_fill()
                .text_size(16)
                .line_height(26);
            ui.separator();
            ui.text("候选稿").font_semibold();
            ui.text(candidate).w_fill().text_size(16).line_height(26);
        } else if self.blocks.is_empty() {
            info(ui, "候选稿与当前正文一致。");
        } else {
            let red = Color::hex(0xab422b);
            let green = Color::hex(0x18705a);
            ui.rich_text::<()>(|t| {
                t.text(format!("{} 个改动区段    ", self.blocks.len()));
                t.text(format!("删除 {} 字", self.removed))
                    .text_color(red)
                    .line_through();
                t.text("    ");
                t.text(format!("新增 {} 字", self.added))
                    .text_color(green)
                    .underline();
                t.text("    字数不含空白").muted();
            })
            .w_fill();
            for block in &self.blocks {
                ui.separator();
                ui.text(&block.location).muted().text_size(13);
                ui.rich_text::<()>(|t| {
                    for (tag, text) in &block.runs {
                        if *tag == ChangeTag::Equal {
                            t.text(text);
                            continue;
                        }
                        let visible = text
                            .replace("\r\n", "\n")
                            .replace('\r', "↵")
                            .replace('\n', "↵\n")
                            .replace('\t', "⇥")
                            .replace(' ', "·")
                            .replace('　', "□");
                        let run = t.text(visible);
                        if *tag == ChangeTag::Delete {
                            run.text_color(red).line_through();
                        } else {
                            run.text_color(green).underline();
                        }
                    }
                })
                .w_fill()
                .text_size(16)
                .line_height(26);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_chinese_chapter_and_unicode_edits() {
        let prefix = "雨落在窗上。\n".repeat(3000);
        let view = Preview::new(
            &format!("{prefix}她说👩‍🚀。\n尾声"),
            &format!("{prefix}他说🌙。\n尾声"),
        );
        assert_eq!((view.blocks.len(), view.removed, view.added), (1, 2, 2));
        assert!(
            view.blocks[0]
                .runs
                .iter()
                .any(|(tag, s)| *tag == ChangeTag::Delete && s == "👩‍🚀")
        );
        assert!(Preview::new("相同", "相同").blocks.is_empty());
        assert_eq!(Preview::new("", "新稿").added, 2);
        assert_eq!(Preview::new("旧稿", "").removed, 2);
        assert_eq!(Preview::new("甲\n乙", "甲\n\n乙").blocks.len(), 1);
    }
}
