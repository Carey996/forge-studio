use super::*;

pub(super) struct RunningTask {
    pub(super) book: u64,
    pub(super) chapter: u64,
    pub(super) kind: String,
    pub(super) progress: String,
    pub(super) cancel: jobs::Cancel,
}
impl RunningTask {
    fn matches(&self, scope: Scope) -> bool {
        scope.book == self.book && scope.chapter == self.chapter
    }
    fn location(&self) -> String {
        format!("作品 #{} · 第 {} 章", self.book, self.chapter)
    }
    fn controls(&self, ui: &mut Ui<'_>, scope: Option<Scope>) {
        if !scope.is_some_and(|scope| self.matches(scope)) {
            info(
                ui,
                format!("{} 正在执行任务，请切回该章节查看或停止。", self.location()),
            );
            return;
        }
        info(ui, &self.progress);
        let label = if matches!(self.kind.as_str(), "probe" | "discover") {
            "停止测试"
        } else {
            "停止任务"
        };
        if ui.button(label).danger().clicked() {
            self.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
impl Studio {
    pub(super) fn run_agent(&mut self, mut a: Value) -> Result<()> {
        a["workspacePath"] = json!(self.snapshot()?.require_book()?.workspace.path);
        self.error.clear();
        let tx = self.tx.clone();
        let probe = matches!(s(&a["task"]), "probe" | "discover" | "flow");
        ensure!(self.worker.is_none(), "请先等待当前任务结束");
        let request = self.scoped(a)?;
        let cancel = jobs::launch(&self.root, &request, &self.form.agent.profiles, move |v| {
            let _ = tx.send(Event::Progress(v));
        })?;
        self.worker = Some(RunningTask {
            book: num(&request["book"]),
            chapter: num(&request["chapter"]),
            kind: s(&request["task"]).into(),
            progress: "任务已开始".into(),
            cancel,
        });
        if !probe {
            self.panel = None;
        }
        Ok(())
    }
    pub(super) fn task_progress(&mut self, v: Value) -> Result<()> {
        let message = format!("{} {}", s(&v["label"]), s(&v["line"]));
        if v["done"] != true {
            if let Some(task) = &mut self.worker {
                task.progress = message;
            }
            return Ok(());
        }

        // Completion belongs to the worker even if the author has closed or deleted its book.
        let Some(task) = self.worker.take() else {
            return Ok(());
        };
        self.last_poll = Instant::now() - Duration::from_secs(4);
        let current = self.scope().is_ok_and(|scope| task.matches(scope));
        let message = if current {
            message
        } else {
            format!("{} · {}", task.location(), message)
        };
        if current && task.kind == "discover" && self.panel == Some(Panel::ApiManager) {
            self.form.status = message.clone();
        }
        if v["success"] == true {
            self.notice = message;
        } else {
            self.error = message;
        }
        if current
            && task.kind == "flow"
            && v["book"] == task.book
            && self.panel == Some(Panel::Dispatch)
            && let Some(d) = &mut self.form.desk
        {
            d.refresh(&self.root, task.book)?;
        }
        Ok(())
    }
    pub(super) fn task_controls(&self, ui: &mut Ui<'_>) {
        let Some(task) = &self.worker else { return };
        task.controls(ui, self.scope().ok());
    }
}
