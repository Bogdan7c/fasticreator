//! Работа впрок: что считать сейчас, что подождёт и что уже готово.
//!
//! Видеокарта одна, а два кодера разом она не терпит, поэтому помощник в любой миг один. Сначала
//! идут пробы форматов: от них зависит, чем писать остальное. Кадры считаются, когда правки
//! стихли. Воспроизведению помощник уступает, а на время экспорта закрывается совсем.
use super::EditorApp;
use crate::{
    cache_making::{CacheEvent, CacheMaker, CacheRun, CacheTask, Stop},
    editor::DocumentRevision,
    engine::format_trials::{FormatTrials, Verdict},
    state::{settings_window::Measuring, steadiness::EdgesView},
};
use media_engine::{
    films::{FilmFormat, FilmStyle},
    steady::EdgePart,
};
use std::collections::VecDeque;

pub(super) struct CacheDesk {
    maker: Box<dyn CacheMaker>,
    running: Option<Running>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишем: итог был бы прежним.
    failed: Vec<(EdgePart, FilmFormat)>,
    /// Форматы, которые ждут пробы.
    untried: VecDeque<FilmFormat>,
    trials: FormatTrials,
    /// Какую версию документа видели последней и с какого времени она не меняется.
    calm: Option<(DocumentRevision, f64)>,
}

struct Running {
    job: Job,
    progress: f32,
    run: Box<dyn CacheRun>,
}

#[derive(Clone, PartialEq)]
enum Job {
    Trial(FilmFormat),
    Edges(EdgePart, FilmStyle),
}

impl Job {
    fn task(&self) -> CacheTask {
        match self {
            Self::Trial(format) => CacheTask::Trial { format: *format },
            Self::Edges(part, style) => CacheTask::edges(part, *style),
        }
    }
}

/// За что сейчас можно взяться.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Permit {
    Nothing,
    /// Проба короткая, и её попросили прямо сейчас.
    Trials,
    Everything,
}

impl CacheDesk {
    pub(super) fn new(maker: Box<dyn CacheMaker>, trials: FormatTrials) -> Self {
        Self {
            maker,
            running: None,
            failed: Vec::new(),
            untried: VecDeque::new(),
            trials,
            calm: None,
        }
    }

    pub(super) const fn trials(&self) -> &FormatTrials {
        &self.trials
    }

    /// Останавливает помощника: он закроется сам, ждать его незачем. Проба потом начнётся заново.
    pub(super) fn stop(&mut self) {
        if let Some(Running {
            job: Job::Trial(format),
            ..
        }) = self.running.take()
        {
            self.untried.push_front(format);
        }
    }

    /// Кеш очистили или сменился проект: неудачи тоже забываются.
    pub(super) fn forget(&mut self) {
        self.stop();
        self.failed.clear();
    }

    /// Пробует все форматы заново. Прежние числа видны, пока не готовы новые.
    pub(super) fn measure_formats(&mut self) {
        self.stop();
        self.untried = FilmFormat::ALL.into();
    }

    /// Как идут пробы. `None` — их нет.
    pub(super) fn measuring(&self) -> Option<Measuring> {
        let running = self.running.as_ref().and_then(|running| match running.job {
            Job::Trial(format) => Some(format),
            Job::Edges(..) => None,
        });
        let left = self.untried.len() + usize::from(running.is_some());
        (left > 0).then_some(Measuring {
            format: running,
            left,
        })
    }

    /// Забирает события. Отдаёт куски, которые легли на диск.
    fn collect(&mut self) -> Vec<EdgePart> {
        let mut ready = Vec::new();
        while let Some(running) = &mut self.running {
            match running.run.poll() {
                None => break,
                Some(CacheEvent::Progress(done)) => running.progress = done,
                Some(CacheEvent::Ended(outcome)) => {
                    let job = running.job.clone();
                    self.running = None;
                    match job {
                        Job::Trial(format) => self.tried(format, outcome),
                        Job::Edges(part, style) => match outcome {
                            Ok(()) => ready.push(part),
                            // Остановили сами: понадобится — посчитается снова.
                            Err(Stop::Cancelled) => {}
                            Err(Stop::Failed(reason)) => self.lost(part, style.format, &reason),
                        },
                    }
                }
            }
        }
        ready
    }

    fn tried(&mut self, format: FilmFormat, outcome: Result<(), Stop>) {
        match outcome {
            Ok(()) => self.trials.refresh(format),
            Err(Stop::Cancelled) => {}
            Err(Stop::Failed(reason)) => {
                eprintln!("Формат {} не годится: {reason}", format.key());
                self.trials.remember(format, Verdict::Fails);
            }
        }
    }

    fn lost(&mut self, part: EdgePart, format: FilmFormat, reason: &str) {
        eprintln!("Края {} не достроены: {reason}", part.source.display());
        // Виноват может быть и сам формат: проба это покажет, и автоматика возьмёт другой.
        if self.trials.of(format).is_none() && !self.untried.contains(&format) {
            self.untried.push_back(format);
        }
        self.failed.push((part, format));
    }

    fn has_failed(&self, part: &EdgePart, format: FilmFormat) -> bool {
        self.failed
            .iter()
            .any(|(lost, with)| lost == part && *with == format)
    }

    /// Бросает кусок, который больше не нужен, и берёт следующую работу.
    fn choose(&mut self, lacking: &[EdgePart], style: FilmStyle, permit: Permit) {
        let is_unwanted = |running: &Running| match &running.job {
            Job::Edges(part, _) => !lacking.contains(part),
            Job::Trial(_) => false,
        };
        if self.running.as_ref().is_some_and(is_unwanted) {
            self.running = None;
        }
        if self.running.is_some() || permit == Permit::Nothing {
            return;
        }
        let trial = self.untried.pop_front().map(Job::Trial);
        let edges = || {
            let mut waiting = lacking.iter();
            let part = waiting.find(|part| !self.has_failed(part, style.format))?;
            (permit == Permit::Everything).then(|| Job::Edges(part.clone(), style))
        };
        if let Some(job) = trial.or_else(edges) {
            self.running = Some(Running {
                run: self.maker.start(job.task()),
                job,
                progress: 0.0,
            });
        }
    }

    /// Как идут дела с кусками `wanted`: их просит выделенный клип.
    fn view(&self, lacking: &[EdgePart], wanted: &[EdgePart], outlook: Outlook) -> EdgesView {
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) =
            missing.partition(|part| self.has_failed(part, outlook.format));
        if !failed.is_empty() && self.untried.is_empty() && self.measuring().is_none() {
            return EdgesView::Failed;
        }
        if waiting.is_empty() && failed.is_empty() {
            return EdgesView::Settled;
        }
        let share = self.running.as_ref().map_or(0.0, |running| {
            let is_wanted = matches!(&running.job, Job::Edges(part, _) if waiting.contains(&part));
            if is_wanted { running.progress } else { 0.0 }
        });
        if !outlook.in_background && self.running.is_none() {
            return EdgesView::OnExport;
        }
        let ready = (wanted.len() - waiting.len() - failed.len()) as f32;
        EdgesView::Working((ready + share) / wanted.len() as f32)
    }
}

/// Чего ждать от работы, которая ещё не началась.
#[derive(Clone, Copy)]
struct Outlook {
    format: FilmFormat,
    in_background: bool,
}

impl EditorApp {
    /// Раз в кадр: двигает работу впрок. `now` — время окна в секундах.
    pub(super) fn follow_cache_making(&mut self, context: &egui::Context, now: f64) {
        for part in self.cache_desk.collect() {
            self.playback.edges_arrived(&part);
            // Новый путь посчитает поток стабилизации, и он же разбудит окно.
        }
        let settings = self.workspace.settings().render_cache;
        let style = settings.style(self.cache_desk.trials());
        let lacking = self.playback.lacking_edges();
        let revision = self.controller.revision();
        let since = match self.cache_desk.calm {
            Some((seen, since)) if seen == revision => since,
            _ => now,
        };
        self.cache_desk.calm = Some((revision, since));
        let pause = settings.start_after().as_secs_f64();
        let is_calm = now - since >= pause;
        let is_playing = self.playback.is_running();
        let is_exporting = self.exports.has_work();
        if is_exporting {
            // Экспорт достраивает нужное сам, и второй кодер рядом с ним ни к чему.
            self.cache_desk.stop();
        }
        let permit = if is_playing || is_exporting {
            Permit::Nothing
        } else if is_calm && settings.in_background {
            Permit::Everything
        } else {
            Permit::Trials
        };
        self.cache_desk.choose(&lacking, style, permit);
        if let Some(running) = &mut self.cache_desk.running {
            running.run.hold(is_playing);
        } else if !lacking.is_empty() && !is_calm && settings.in_background {
            // Правок больше не будет, а начать всё равно надо.
            context.request_repaint_after_secs((pause - (now - since)) as f32);
        }
        let outlook = Outlook {
            format: style.format,
            in_background: settings.in_background,
        };
        self.state.steady_edges = self.selected_edges(&lacking, outlook);
    }

    fn selected_edges(&self, lacking: &[EdgePart], outlook: Outlook) -> EdgesView {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        let wanted = order.map(|order| self.playback.edges_of(document, &order));
        wanted.map_or(EdgesView::Settled, |wanted| {
            self.cache_desk.view(lacking, &wanted, outlook)
        })
    }
}

#[cfg(test)]
#[path = "cache_desk_tests.rs"]
mod tests;
