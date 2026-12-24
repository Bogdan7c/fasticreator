//! Работа впрок: что считать сейчас, что подождёт и что уже готово.
//!
//! Видеокарта одна, а два кодера разом она не терпит, поэтому помощник в любой миг один. Сначала
//! идут пробы форматов: от них зависит, чем писать остальное. Кадры считаются, когда правки
//! стихли. Воспроизведению помощник уступает, а на время экспорта закрывается совсем.
use super::{
    EditorApp,
    frame_desk::{Circumstances, FrameJob},
};
use crate::{
    cache_making::{
        CacheEvent, CacheMaker, CacheRun, CacheTask, FramesShelf, FramesTask, OpenMontage, Stop,
        WeighTask,
    },
    editor::DocumentRevision,
    engine::format_trials::{FormatTrials, Verdict},
    model::project::Project,
    state::{settings_window::Measuring, steadiness::EdgesView},
    workspace::FrameChoice,
};
use media_engine::{
    films::{FilmFormat, FilmStyle},
    playback::PaceNews,
    stacks::StackPrint,
    steady::EdgePart,
};
use std::collections::VecDeque;

pub(super) struct CacheDesk {
    maker: Box<dyn CacheMaker>,
    running: Option<Running>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишем: итог был бы прежним.
    failed: Vec<(Film, FilmFormat)>,
    /// Форматы, которые ждут пробы.
    untried: VecDeque<FilmFormat>,
    trials: FormatTrials,
    /// Какую версию документа видели последней и с какого времени она не меняется.
    calm: Option<(DocumentRevision, f64)>,
    /// Играл ли монтаж в прошлом кадре окна.
    was_playing: bool,
}

struct Running {
    job: Job,
    progress: f32,
    run: Box<dyn CacheRun>,
}

/// Ролик, который пишет помощник.
#[derive(Clone, Debug, PartialEq)]
enum Film {
    Edges(EdgePart),
    Frames(StackPrint),
}

#[derive(Clone, PartialEq)]
enum Job {
    Trial(FilmFormat),
    Edges(EdgePart, FilmStyle),
    Frames(FrameJob),
}

impl Job {
    /// Ролик и его формат. `None` — работа ничего не пишет.
    fn film(&self) -> Option<(Film, FilmFormat)> {
        match self {
            Self::Edges(part, style) => Some((Film::Edges(part.clone()), style.format)),
            Self::Frames(FrameJob::Render(_, order)) => {
                Some((Film::Frames(order.print), order.style.format))
            }
            Self::Trial(_) | Self::Frames(FrameJob::Weigh { .. }) => None,
        }
    }

    /// Задание помощнику. Кадрам нужен весь монтаж, каким он сейчас открыт.
    fn task(&self, project: &Project) -> Result<CacheTask, String> {
        Ok(match self {
            Self::Trial(format) => CacheTask::Trial { format: *format },
            Self::Edges(part, style) => CacheTask::edges(part, *style),
            Self::Frames(FrameJob::Render(shelf, order)) => {
                let montage = OpenMontage::of(project)?;
                CacheTask::Frames(FramesTask::new(montage, *shelf, order))
            }
            Self::Frames(FrameJob::Weigh { parts, size }) => CacheTask::Weigh(WeighTask {
                montage: OpenMontage::of(project)?,
                parts: parts.clone(),
                width: size.width,
                height: size.height,
            }),
        })
    }
}

/// За что сейчас можно взяться.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Permit {
    Nothing,
    /// Только то, о чём попросили прямо сейчас: пробы форматов и проверка по исходникам.
    Asked,
    Everything,
}

/// Работа, которая кончилась удачно: её итог лежит на диске.
enum Done {
    Edges(EdgePart),
    Frames(FramesShelf, StackPrint),
    Weighed { parts: Vec<i64>, width: u32 },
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
            was_playing: false,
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
            Job::Edges(..) | Job::Frames(_) => None,
        });
        let left = self.untried.len() + usize::from(running.is_some());
        (left > 0).then_some(Measuring {
            format: running,
            left,
        })
    }

    /// Кадры, которые пишутся прямо сейчас, и готовая доля.
    pub(super) fn rendering(&self, on: FramesShelf) -> Option<(StackPrint, f32)> {
        let running = self.running.as_ref()?;
        match &running.job {
            Job::Frames(FrameJob::Render(shelf, order)) if *shelf == on => {
                Some((order.print, running.progress))
            }
            _ => None,
        }
    }

    /// Забирает события. Отдаёт то, что легло на диск.
    fn collect(&mut self) -> Vec<Done> {
        let mut ready = Vec::new();
        while let Some(running) = &mut self.running {
            match running.run.poll() {
                None => break,
                Some(CacheEvent::Progress(done)) => running.progress = done,
                Some(CacheEvent::Ended(outcome)) => {
                    let job = running.job.clone();
                    self.running = None;
                    ready.extend(self.finish(job, outcome));
                }
            }
        }
        ready
    }

    fn finish(&mut self, job: Job, outcome: Result<(), Stop>) -> Option<Done> {
        if let Job::Trial(format) = job {
            self.tried(format, outcome);
            return None;
        }
        match outcome {
            Ok(()) => {}
            // Остановили сами: понадобится — посчитается снова.
            Err(Stop::Cancelled) => return None,
            Err(Stop::Failed(reason)) => {
                if let Some((film, format)) = job.film() {
                    self.lost(film, format, &reason);
                    return None;
                }
                // Что успело взвеситься, лежит на диске, а об остальном узнаем при проигрывании.
                eprintln!("Кадры не взвешены: {reason}");
            }
        }
        Some(match job {
            Job::Trial(_) => return None,
            Job::Edges(part, _) => Done::Edges(part),
            Job::Frames(FrameJob::Render(shelf, order)) => Done::Frames(shelf, order.print),
            Job::Frames(FrameJob::Weigh { parts, size }) => Done::Weighed {
                parts,
                width: size.width,
            },
        })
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

    fn lost(&mut self, film: Film, format: FilmFormat, reason: &str) {
        match &film {
            Film::Edges(part) => {
                eprintln!("Края {} не достроены: {reason}", part.source.display());
            }
            Film::Frames(print) => eprintln!("Кадры {print:?} не готовы: {reason}"),
        }
        // Виноват может быть и сам формат: проба это покажет, и автоматика возьмёт другой.
        if self.trials.of(format).is_none() && !self.untried.contains(&format) {
            self.untried.push_back(format);
        }
        self.failed.push((film, format));
    }

    fn has_failed(&self, film: &Film, format: FilmFormat) -> bool {
        self.failed
            .iter()
            .any(|(lost, with)| lost == film && *with == format)
    }

    fn has_failed_edges(&self, part: &EdgePart, format: FilmFormat) -> bool {
        self.has_failed(&Film::Edges(part.clone()), format)
    }

    pub(super) fn has_failed_frames(&self, print: StackPrint, format: FilmFormat) -> bool {
        self.has_failed(&Film::Frames(print), format)
    }

    /// Место для новой работы: идущей нет, а попросить о чём-то можно.
    fn is_free(&self) -> bool {
        self.running.is_none()
    }

    /// Проба, за которую пора взяться.
    fn next_trial(&mut self) -> Option<Job> {
        self.untried.pop_front().map(Job::Trial)
    }

    fn next_edges(&self, lacking: &[EdgePart], style: FilmStyle) -> Option<Job> {
        let mut waiting = lacking.iter();
        let part = waiting.find(|part| !self.has_failed_edges(part, style.format))?;
        Some(Job::Edges(part.clone(), style))
    }

    /// Отдаёт работу помощнику. Возвращает её, если передать не вышло.
    fn start(&mut self, job: Job, project: &Project) -> Result<(), Job> {
        match job.task(project) {
            Ok(task) => {
                self.running = Some(Running {
                    run: self.maker.start(task),
                    job,
                    progress: 0.0,
                });
                Ok(())
            }
            Err(reason) => {
                eprintln!("Помощнику нечего передать: {reason}");
                self.failed.extend(job.film());
                Err(job)
            }
        }
    }

    /// Как идут дела с кусками `wanted`: их просит выделенный клип.
    fn view(&self, lacking: &[EdgePart], wanted: &[EdgePart], outlook: Outlook) -> EdgesView {
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) =
            missing.partition(|part| self.has_failed_edges(part, outlook.format));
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
        for done in self.cache_desk.collect() {
            self.take_ready(done);
        }
        let settings = self.workspace.settings().render_cache;
        let style = settings.style(self.cache_desk.trials());
        let is_playing = self.playback.is_running();
        self.follow_frames(is_playing);
        let lacking = self.playback.lacking_edges();
        let revision = self.controller.revision();
        let since = match self.cache_desk.calm {
            Some((seen, since)) if seen == revision && self.preview.is_none() => since,
            _ => now,
        };
        self.cache_desk.calm = Some((revision, since));
        let pause = settings.start_after().as_secs_f64();
        let is_calm = now - since >= pause;
        // Кадр, которого ждут глаза, рисуется той же видеокартой.
        let is_awaited = self.playback.awaits_frame();
        let is_exporting = self.exports.has_work();
        if is_exporting {
            // Экспорт достраивает нужное сам, и второй кодер рядом с ним ни к чему.
            self.cache_desk.stop();
        }
        let permit = if is_playing || is_exporting || is_awaited {
            Permit::Nothing
        } else if is_calm {
            Permit::Everything
        } else {
            Permit::Asked
        };
        self.drop_unwanted(&lacking, style);
        self.choose_work(&lacking, style, permit);
        if let Some(running) = &mut self.cache_desk.running {
            // Кадры ждут и правок: рука на ползунке важнее. Проверку просили прямо сейчас.
            let gives_way = matches!(
                &running.job,
                Job::Frames(FrameJob::Weigh { .. } | FrameJob::Render(FramesShelf::Playback, _))
            );
            running
                .run
                .hold(is_playing || is_awaited || gives_way && !is_calm);
        }
        if !is_calm && self.has_calm_work(&lacking, style) {
            // Правок больше не будет, а начать всё равно надо.
            context.request_repaint_after_secs((pause - (now - since)) as f32);
        }
        let outlook = Outlook {
            format: style.format,
            in_background: settings.in_background,
        };
        self.state.steady_edges = self.selected_edges(&lacking, outlook);
        self.show_readiness(style);
    }

    /// Диск от готовых роликов заполняется быстро, поэтому предел проверяется после каждого.
    fn take_ready(&mut self, done: Done) {
        match done {
            // Новый путь посчитает поток стабилизации, и он же разбудит окно.
            Done::Edges(part) => self.playback.edges_arrived(&part),
            Done::Frames(FramesShelf::Playback, print) => {
                self.frames_ahead.shelf().arrived(print);
                self.tidy_cache_soon();
            }
            Done::Frames(FramesShelf::Originals, print) => {
                self.originals.shelf().arrived(print);
                self.originals.review(self.frames_ahead.survey());
                self.tidy_cache_soon();
            }
            Done::Weighed { parts, width } => self.frames_ahead.weighed(&parts, width),
        }
    }

    /// Считает пропавшие кадры. Число живёт до следующего пуска: его успевают прочесть.
    fn count_dropped(&mut self, pace: &PaceNews, is_playing: bool) {
        if is_playing && !std::mem::replace(&mut self.cache_desk.was_playing, is_playing) {
            self.state.dropped_frames = 0;
        }
        self.cache_desk.was_playing = is_playing;
        self.state.dropped_frames += pace.missed.iter().map(|missed| missed.frames).sum::<u64>();
    }

    /// Рассказывает столу готовых кадров, что на экране и как оно шло.
    fn follow_frames(&mut self, is_playing: bool) {
        let settings = self.workspace.settings().render_cache;
        let montage = self.playback.document_montage();
        let shown = montage.map(|(montage, size)| {
            let least = settings.frame_size(montage.canvas).width;
            self.frames_ahead.shelf().accept_from_width(least);
            self.originals
                .shelf()
                .accept_from_width(montage.canvas.width);
            size
        });
        let montage = montage.map(|(montage, _)| montage);
        if self.frames_ahead.follow(montage) {
            self.originals.review(self.frames_ahead.survey());
        }
        let pace = self.playback.take_pace();
        self.count_dropped(&pace, is_playing);
        if let Some(shown) = shown {
            self.frames_ahead.learn(&pace, shown.width);
        }
        if !is_playing {
            self.frames_ahead.save_costs();
        }
    }

    /// Бросает работу, которая больше не нужна.
    fn drop_unwanted(&mut self, lacking: &[EdgePart], style: FilmStyle) {
        let Some(running) = &self.cache_desk.running else {
            return;
        };
        // Проверку по исходникам просят прямо сейчас: фоновые кадры начнутся заново после неё.
        let is_urgent = || self.next_original(style).is_some();
        let settings = self.workspace.settings().render_cache;
        let is_wanted = match &running.job {
            Job::Trial(_) => true,
            Job::Edges(part, _) => lacking.contains(part),
            Job::Frames(FrameJob::Render(FramesShelf::Originals, order)) => {
                self.wants_original(order.print)
            }
            Job::Frames(FrameJob::Render(FramesShelf::Playback, order)) => {
                settings.frames != FrameChoice::Off
                    && !is_urgent()
                    && self.frames_ahead.still_wants(order.print)
            }
            // Правка меняет и отпечатки: взвешенное после неё ничего бы не сказало.
            Job::Frames(FrameJob::Weigh { .. }) => {
                settings.frames == FrameChoice::Smart
                    && !is_urgent()
                    && self.frames_ahead.survey().is_some()
            }
        };
        if !is_wanted {
            self.cache_desk.running = None;
        }
    }

    fn choose_work(&mut self, lacking: &[EdgePart], style: FilmStyle, permit: Permit) {
        if !self.cache_desk.is_free() || permit == Permit::Nothing {
            return;
        }
        let settings = self.workspace.settings().render_cache;
        let job = self
            .cache_desk
            .next_trial()
            .or_else(|| {
                // Экспорт достраивает края всегда, поэтому проверке они нужны раньше кадров.
                let is_time = permit == Permit::Everything && settings.in_background;
                let edges = (is_time || self.checks_originals())
                    .then(|| self.cache_desk.next_edges(lacking, style));
                edges.flatten()
            })
            .or_else(|| self.next_original(style).map(Job::Frames))
            .or_else(|| {
                (permit == Permit::Everything && !self.is_cache_full())
                    .then(|| self.next_frames(style))?
            });
        if let Some(job) = job {
            let project = self.controller.document();
            let refused = self.cache_desk.start(job, project).err();
            if let Some(Job::Frames(FrameJob::Weigh { parts, size })) = refused {
                // Цена так и осталась неизвестной: второй раз не спрашиваем.
                self.frames_ahead.weighed(&parts, size.width);
            }
        }
    }

    /// Есть ли работа, которая ждёт только тишины.
    fn has_calm_work(&self, lacking: &[EdgePart], style: FilmStyle) -> bool {
        let settings = self.workspace.settings().render_cache;
        self.cache_desk.running.is_some()
            || settings.in_background && self.cache_desk.next_edges(lacking, style).is_some()
            || self.next_frames(style).is_some()
    }

    fn next_frames(&self, style: FilmStyle) -> Option<Job> {
        let job = self.with_circumstances(style, |now| self.frames_ahead.next(now))??;
        // Пока ищут путь камеры, картинка ещё не окончательная.
        let is_settled = !self.playback.is_steadying(self.controller.document());
        is_settled.then_some(Job::Frames(job))
    }

    /// `None` — документа сейчас нет на экране.
    fn with_circumstances<T>(
        &self,
        style: FilmStyle,
        ask: impl FnOnce(Circumstances<'_>) -> T,
    ) -> Option<T> {
        let (_, shown) = self.playback.document_montage()?;
        let has_failed = |print| self.cache_desk.has_failed_frames(print, style.format);
        Some(ask(Circumstances {
            settings: &self.workspace.settings().render_cache,
            style,
            shown,
            playhead: self.playback.position(),
            has_failed: &has_failed,
        }))
    }

    /// Обновляет полосу готового и сведения о проверке по исходникам.
    fn show_readiness(&mut self, style: FilmStyle) {
        let rendering = self.cache_desk.rendering(FramesShelf::Originals);
        if let Some(strip) = self.follow_originals(rendering, style) {
            self.state.ready_strip = strip;
            return;
        }
        let rendering = self.cache_desk.rendering(FramesShelf::Playback);
        let strip = self.with_circumstances(style, |now| self.frames_ahead.strip(now, rendering));
        // Правка под мышью полосу не гасит: прежняя вернётся через мгновение.
        if let Some(strip) = strip {
            self.state.ready_strip = strip;
            self.state.ready_strip.is_stuck = self.is_cache_full();
        }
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
