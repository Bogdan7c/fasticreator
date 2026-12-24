//! Края кадров впрок: когда считать, что подождёт и что уже готово.
//!
//! Работа фоновая: она начинается, когда правки стихли, и ждёт, пока идёт воспроизведение. На время
//! экспорта она останавливается совсем.
use super::EditorApp;
use crate::{
    cache_making::{CacheEvent, CacheMaker, CacheRun, CacheTask, Stop},
    editor::DocumentRevision,
    state::steadiness::EdgesView,
};
use media_engine::{films::FilmQuality, steady::EdgePart};

pub(super) struct EdgeDesk {
    maker: Box<dyn CacheMaker>,
    running: Option<Running>,
    /// Куски, которые не вышли. Второй раз их не считаем: итог был бы тем же.
    failed: Vec<EdgePart>,
    /// Какую версию документа видели последней и с какого времени она не меняется.
    calm: Option<(DocumentRevision, f64)>,
}

struct Running {
    part: EdgePart,
    progress: f32,
    run: Box<dyn CacheRun>,
}

impl EdgeDesk {
    pub(super) fn new(maker: Box<dyn CacheMaker>) -> Self {
        Self {
            maker,
            running: None,
            failed: Vec::new(),
            calm: None,
        }
    }

    /// Останавливает помощника: он закроется сам, ждать его незачем.
    pub(super) fn stop(&mut self) {
        self.running = None;
    }

    /// Кеш очистили или сменился проект: неудачи тоже забываются.
    pub(super) fn forget(&mut self) {
        self.running = None;
        self.failed.clear();
    }

    /// Забирает события. Отдаёт куски, которые легли на диск.
    fn collect(&mut self) -> Vec<EdgePart> {
        let mut ready = Vec::new();
        while let Some(running) = &mut self.running {
            match running.run.poll() {
                None => break,
                Some(CacheEvent::Progress(done)) => running.progress = done,
                Some(CacheEvent::Ended(outcome)) => {
                    let part = running.part.clone();
                    self.running = None;
                    match outcome {
                        Ok(()) => ready.push(part),
                        // Остановили сами: понадобится — посчитается снова.
                        Err(Stop::Cancelled) => {}
                        Err(Stop::Failed(reason)) => {
                            eprintln!("Края {} не достроены: {reason}", part.source.display());
                            self.failed.push(part);
                        }
                    }
                }
            }
        }
        ready
    }

    /// Бросает кусок, который больше не нужен, и берёт следующий.
    fn choose(&mut self, lacking: &[EdgePart], may_start: bool) {
        let running = self.running.as_ref();
        if running.is_some_and(|running| !lacking.contains(&running.part)) {
            self.running = None;
        }
        if self.running.is_some() || !may_start {
            return;
        }
        let mut waiting = lacking.iter();
        if let Some(part) = waiting.find(|part| !self.failed.contains(part)) {
            let task = CacheTask::edges(part, FilmQuality::default());
            self.running = Some(Running {
                part: part.clone(),
                progress: 0.0,
                run: self.maker.start(task),
            });
        }
    }

    /// Как идут дела с кусками `wanted`: их просит выделенный клип.
    fn view(&self, lacking: &[EdgePart], wanted: &[EdgePart]) -> EdgesView {
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) =
            missing.partition(|part| self.failed.contains(part));
        if !failed.is_empty() {
            return EdgesView::Failed;
        }
        if waiting.is_empty() {
            return EdgesView::Settled;
        }
        let running = self.running.as_ref();
        let share = running
            .filter(|running| waiting.contains(&&running.part))
            .map_or(0.0, |running| running.progress);
        let ready = (wanted.len() - waiting.len()) as f32;
        EdgesView::Working((ready + share) / wanted.len() as f32)
    }
}

impl EditorApp {
    /// Раз в кадр: двигает работу над краями. `now` — время окна в секундах.
    pub(super) fn follow_edges(&mut self, context: &egui::Context, now: f64) {
        for part in self.edges.collect() {
            self.playback.edges_arrived(&part);
            // Новый путь посчитает поток стабилизации, и он же разбудит окно.
        }
        let lacking = self.playback.lacking_edges();
        let revision = self.controller.revision();
        let since = match self.edges.calm {
            Some((seen, since)) if seen == revision => since,
            _ => now,
        };
        self.edges.calm = Some((revision, since));
        let pause = self.config.background.cache_start_delay.as_secs_f64();
        let is_calm = now - since >= pause;
        let is_playing = self.playback.is_running();
        let is_exporting = self.exports.has_work();
        if is_exporting {
            // Экспорт достраивает нужное сам, и второй кодер рядом с ним ни к чему.
            self.edges.stop();
        }
        self.edges
            .choose(&lacking, is_calm && !is_playing && !is_exporting);
        if let Some(running) = &mut self.edges.running {
            running.run.hold(is_playing);
        } else if !lacking.is_empty() && !is_calm {
            // Правок больше не будет, а начать всё равно надо.
            context.request_repaint_after_secs((pause - (now - since)) as f32);
        }
        self.state.steady_edges = self.selected_edges(&lacking);
    }

    fn selected_edges(&self, lacking: &[EdgePart]) -> EdgesView {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        let wanted = order.map(|order| self.playback.edges_of(document, &order));
        wanted.map_or(EdgesView::Settled, |wanted| {
            self.edges.view(lacking, &wanted)
        })
    }
}

#[cfg(test)]
#[path = "edge_desk_tests.rs"]
mod tests;
