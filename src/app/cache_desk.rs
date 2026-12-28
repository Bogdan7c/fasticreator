//! Работа впрок: что считать сейчас, что подождёт и что уже готово.
//!
//! Видеокарта одна, а два кодера разом она не терпит, поэтому помощник в любой миг один. Сначала
//! идут пробы форматов: от них зависит, чем писать остальное. Кадры считаются, когда правки
//! стихли. Воспроизведению помощник уступает, а на время экспорта закрывается совсем.
pub(super) mod detail_wait;
mod prepared;
mod stopwatch;

use stopwatch::{Stopwatch, Timing};

use super::window_controller::SeenVersion;
use super::{
    EditorApp,
    frame_desk::{Circumstances, FrameJob, Shown},
    proxy_desk::ProxyJob,
};
use crate::{
    cache_making::{
        CacheEvent, CacheMaker, CacheRun, CacheTask, FramesShelf, FramesTask, OpenMontage,
        ProxiesInUse, Stop, WeighTask,
    },
    engine::{
        format_trials::{FormatTrials, Verdict},
        frame_costs::{Footage, SeenAs},
        recipe_check,
        shelves::Shelves,
    },
    model::project::Project,
    state::{
        prepared::PreparedView,
        settings_window::{Measuring, RecipeCheck},
    },
    ui::notices,
    workspace::FrameChoice,
};
use media_engine::{
    denoise::CleanPart,
    detail::DetailPart,
    films::{FilmCoder, FilmFormat, FilmRecipe, FilmStyle},
    playback::PaceNews,
    proxies::ProxyPart,
    smooth::SmoothPart,
    stacks::StackPrint,
    steady::EdgePart,
};
use std::{collections::VecDeque, path::PathBuf, time::Instant};

pub(super) struct CacheDesk {
    maker: Box<dyn CacheMaker>,
    running: Option<Running>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишем: итог был бы прежним.
    failed: Vec<(Film, FilmFormat)>,
    /// Форматы, которые ждут пробы.
    untried: VecDeque<FilmFormat>,
    trials: FormatTrials,
    /// Запись, которую просили проверить, и что вышло.
    check: Option<(FilmRecipe, RecipeCheck)>,
    /// Какую версию документа видели последней и с какого времени она не меняется.
    calm: Option<(SeenVersion, f64)>,
    /// Играл ли монтаж в прошлом кадре окна.
    was_playing: bool,
}

struct Running {
    job: Job,
    progress: f32,
    watch: Stopwatch,
    run: Box<dyn CacheRun>,
}

/// Ролик, который пишет помощник.
#[derive(Clone, Debug, PartialEq)]
enum Film {
    Edges(EdgePart),
    /// Файл без шума: если с одним куском не вышло, не выйдет и с остальными.
    Clean(PathBuf),
    /// Файл с деталями: то же самое.
    Detail(PathBuf),
    /// Плавные кадры файла: если с одним куском не вышло, не выйдет и с остальными.
    Smooth(PathBuf),
    Frames(StackPrint),
}

#[derive(Clone, PartialEq)]
enum Job {
    Trial(FilmFormat),
    /// Проба записи, которую владелец описал сам.
    Check(FilmRecipe),
    Edges(EdgePart, FilmStyle),
    Clean(CleanPart, FilmStyle),
    Detail(DetailPart, FilmStyle),
    Smooth(SmoothPart, FilmStyle),
    Frames(FrameJob),
    Proxy(ProxyJob),
}

impl Job {
    /// Ролик и его формат. `None` — работа ничего не пишет.
    fn film(&self) -> Option<(Film, FilmFormat)> {
        match self {
            Self::Edges(part, style) => Some((Film::Edges(part.clone()), style.format)),
            Self::Clean(part, style) => Some((Film::Clean(part.source.clone()), style.format)),
            Self::Detail(part, style) => Some((Film::Detail(part.source.clone()), style.format)),
            Self::Smooth(part, style) => Some((Film::Smooth(part.source.clone()), style.format)),
            Self::Frames(FrameJob::Render(_, order)) => {
                Some((Film::Frames(order.print), order.style.format))
            }
            // О неудачах копий и проб помнят те, кто их просил.
            Self::Trial(_)
            | Self::Check(_)
            | Self::Proxy(_)
            | Self::Frames(FrameJob::Weigh { .. }) => None,
        }
    }

    /// Замер скорости: пока видеокарта занята другим, он соврёт.
    const fn is_measuring(&self) -> bool {
        matches!(
            self,
            Self::Proxy(ProxyJob::Weigh { .. }) | Self::Frames(FrameJob::Weigh { .. })
        )
    }

    /// Задание помощнику. Кадрам нужен весь монтаж, каким он сейчас открыт.
    fn task(
        &self,
        project: &Project,
        shelves: &Shelves,
        proxies: Option<ProxiesInUse>,
    ) -> Result<CacheTask, String> {
        Ok(match self {
            Self::Trial(format) => CacheTask::Trial { format: *format },
            Self::Check(recipe) => CacheTask::Check {
                recipe: recipe.clone(),
            },
            Self::Edges(part, style) => CacheTask::edges(part, *style),
            Self::Clean(part, style) => CacheTask::Clean {
                part: part.clone(),
                style: *style,
            },
            Self::Detail(part, style) => CacheTask::Detail {
                part: part.clone(),
                style: *style,
            },
            Self::Smooth(part, style) => CacheTask::Smooth {
                part: part.clone(),
                style: *style,
            },
            Self::Proxy(ProxyJob::Weigh { source, from }) => CacheTask::WeighFile {
                source: source.clone(),
                from: from.ticks(),
            },
            Self::Proxy(ProxyJob::Make { part, recipe }) => CacheTask::Proxy {
                part: part.clone(),
                recipe: recipe.clone(),
            },
            Self::Frames(FrameJob::Render(shelf, order)) => {
                let montage = OpenMontage::of(project, shelves)?;
                CacheTask::Frames(FramesTask::new(montage, *shelf, order))
            }
            Self::Frames(FrameJob::Weigh { parts, shown }) => CacheTask::Weigh(WeighTask {
                montage: OpenMontage::of(project, shelves)?,
                parts: parts.clone(),
                width: shown.size.width,
                height: shown.size.height,
                proxies: proxies.filter(|_| shown.footage == Footage::Proxies),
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

/// Работа, которая кончилась: её итог лежит на диске.
enum Done {
    Edges(EdgePart),
    Clean(CleanPart),
    Detail(DetailPart, Option<Timing>),
    Smooth(SmoothPart),
    Frames(FramesShelf, StackPrint),
    Weighed {
        parts: Vec<i64>,
        seen: SeenAs,
    },
    /// Файл померили, удачно или нет.
    FileWeighed(PathBuf),
    Proxy(ProxyPart),
    ProxyLost {
        part: ProxyPart,
        recipe: FilmRecipe,
        reason: String,
    },
}

impl CacheDesk {
    pub(super) fn new(maker: Box<dyn CacheMaker>, trials: FormatTrials) -> Self {
        Self {
            maker,
            running: None,
            failed: Vec::new(),
            untried: VecDeque::new(),
            trials,
            check: None,
            calm: None,
            was_playing: false,
        }
    }

    pub(super) const fn trials(&self) -> &FormatTrials {
        &self.trials
    }

    /// Останавливает помощника: он закроется сам, ждать его незачем. Проба потом начнётся заново.
    pub(super) fn stop(&mut self) {
        match self.running.take().map(|running| running.job) {
            Some(Job::Trial(format)) => self.untried.push_front(format),
            Some(Job::Check(recipe)) => self.checked(recipe, Err(Stop::Cancelled)),
            _ => {}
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
            _ => None,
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
                Some(CacheEvent::Progress(done)) => {
                    running.progress = done;
                    running.watch.note(done, Instant::now());
                }
                Some(CacheEvent::Ended(outcome)) => {
                    let job = running.job.clone();
                    let timing = running.watch.timing();
                    self.running = None;
                    ready.extend(self.finish(job, timing, outcome));
                }
            }
        }
        ready
    }

    fn finish(
        &mut self,
        job: Job,
        timing: Option<Timing>,
        outcome: Result<(), Stop>,
    ) -> Option<Done> {
        let job = match job {
            Job::Trial(format) => {
                self.tried(format, outcome);
                return None;
            }
            Job::Check(recipe) => {
                self.checked(recipe, outcome);
                return None;
            }
            Job::Proxy(job) => return self.proxy_finished(job, outcome),
            job => job,
        };
        match outcome {
            Ok(()) => {}
            // Остановили сами: понадобится — посчитается снова.
            Err(Stop::Cancelled) => return None,
            Err(Stop::Failed(failure)) => {
                let reason = notices::helper_failure_text(&failure);
                if let Some((film, format)) = job.film() {
                    self.lost(film, format, &reason);
                    return None;
                }
                // Что успело взвеситься, лежит на диске, а об остальном узнаем при проигрывании.
                eprintln!("Кадры не взвешены: {reason}");
            }
        }
        Some(match job {
            Job::Trial(_) | Job::Check(_) | Job::Proxy(_) => return None,
            Job::Edges(part, _) => Done::Edges(part),
            Job::Clean(part, _) => Done::Clean(part),
            Job::Detail(part, _) => Done::Detail(part, timing),
            Job::Smooth(part, _) => Done::Smooth(part),
            Job::Frames(FrameJob::Render(shelf, order)) => Done::Frames(shelf, order.print),
            Job::Frames(FrameJob::Weigh { parts, shown }) => Done::Weighed {
                parts,
                seen: shown.seen(),
            },
        })
    }

    fn proxy_finished(&mut self, job: ProxyJob, outcome: Result<(), Stop>) -> Option<Done> {
        match (job, outcome) {
            (_, Err(Stop::Cancelled)) => None,
            (ProxyJob::Weigh { source, .. }, outcome) => {
                if let Err(Stop::Failed(failure)) = outcome {
                    let reason = notices::helper_failure_text(&failure);
                    eprintln!("Файл {} не измерен: {reason}", source.display());
                }
                Some(Done::FileWeighed(source))
            }
            (ProxyJob::Make { part, .. }, Ok(())) => Some(Done::Proxy(part)),
            (ProxyJob::Make { part, recipe }, Err(Stop::Failed(failure))) => {
                if let FilmCoder::Card(format) = recipe.coder {
                    self.suspect(format);
                }
                Some(Done::ProxyLost {
                    part,
                    recipe,
                    reason: notices::helper_failure_text(&failure),
                })
            }
        }
    }

    /// Просит проверить запись, которую владелец описал сам.
    pub(super) fn check_recipe(&mut self, recipe: FilmRecipe) {
        self.check = Some((recipe, RecipeCheck::Waiting));
    }

    pub(super) const fn last_check(&self) -> Option<&(FilmRecipe, RecipeCheck)> {
        self.check.as_ref()
    }

    /// Что известно об этой записи. `None` — её не проверяли.
    pub(super) fn check_of(&self, recipe: &FilmRecipe) -> Option<&RecipeCheck> {
        let (known, check) = self.check.as_ref()?;
        (known == recipe).then_some(check)
    }

    fn checked(&mut self, recipe: FilmRecipe, outcome: Result<(), Stop>) {
        let check = match outcome {
            Ok(()) => recipe_check::last(&recipe).map_or_else(
                || RecipeCheck::Fails("The result was not saved".to_owned()),
                RecipeCheck::Works,
            ),
            Err(Stop::Cancelled) => RecipeCheck::Waiting,
            Err(Stop::Failed(failure)) => {
                RecipeCheck::Fails(notices::helper_failure_text(&failure))
            }
        };
        // Пока проверяли, могли попросить о другом.
        if self.check_of(&recipe).is_some() {
            self.check = Some((recipe, check));
        }
    }

    /// Владелец нажал кнопку пробы и ждёт.
    fn awaits_check(&self) -> bool {
        matches!(self.check, Some((_, RecipeCheck::Waiting)))
    }

    fn next_check(&mut self) -> Option<Job> {
        let (recipe, check) = self.check.as_mut()?;
        (*check == RecipeCheck::Waiting).then(|| {
            *check = RecipeCheck::Working;
            Job::Check(recipe.clone())
        })
    }

    fn tried(&mut self, format: FilmFormat, outcome: Result<(), Stop>) {
        match outcome {
            Ok(()) => self.trials.refresh(format),
            Err(Stop::Cancelled) => {}
            Err(Stop::Failed(failure)) => {
                let reason = notices::helper_failure_text(&failure);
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
            Film::Clean(source) => {
                eprintln!("Шум в {} не убран: {reason}", source.display());
            }
            Film::Detail(source) => {
                eprintln!("Детали {} не прибавлены: {reason}", source.display());
            }
            Film::Smooth(source) => {
                eprintln!("Плавные кадры {} не нарисованы: {reason}", source.display());
            }
            Film::Frames(print) => eprintln!("Кадры {print:?} не готовы: {reason}"),
        }
        self.suspect(format);
        self.failed.push((film, format));
    }

    /// Виноват может быть и сам формат: проба это покажет, и автоматика возьмёт другой.
    fn suspect(&mut self, format: FilmFormat) {
        if self.trials.of(format).is_none() && !self.untried.contains(&format) {
            self.untried.push_back(format);
        }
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

    /// Файлы, с которыми не вышло плавных кадров.
    fn not_smooth(&self, format: FilmFormat) -> Vec<PathBuf> {
        self.hopeless(format, |film| match film {
            Film::Smooth(source) => Some(source),
            _ => None,
        })
    }

    /// Файлы, из которых не вышло убрать шум.
    fn not_clean(&self, format: FilmFormat) -> Vec<PathBuf> {
        self.hopeless(format, |film| match film {
            Film::Clean(source) => Some(source),
            _ => None,
        })
    }

    /// Файлы, которым не вышло прибавить деталей.
    fn not_detailed(&self, format: FilmFormat) -> Vec<PathBuf> {
        self.hopeless(format, |film| match film {
            Film::Detail(source) => Some(source),
            _ => None,
        })
    }

    fn hopeless(&self, format: FilmFormat, file: fn(&Film) -> Option<&PathBuf>) -> Vec<PathBuf> {
        let failed = self.failed.iter().filter(|(_, with)| *with == format);
        failed.filter_map(|(film, _)| file(film).cloned()).collect()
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
    fn start(
        &mut self,
        job: Job,
        project: &Project,
        shelves: &Shelves,
        proxies: Option<ProxiesInUse>,
    ) -> Result<(), Job> {
        match job.task(project, shelves, proxies) {
            Ok(task) => {
                self.running = Some(Running {
                    run: self.maker.start(task),
                    job,
                    progress: 0.0,
                    watch: Stopwatch::started(Instant::now()),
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
    fn view(&self, lacking: &[EdgePart], wanted: &[EdgePart], outlook: Outlook) -> PreparedView {
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) =
            missing.partition(|part| self.has_failed_edges(part, outlook.format));
        if !failed.is_empty() && self.untried.is_empty() && self.measuring().is_none() {
            return PreparedView::Failed;
        }
        if waiting.is_empty() && failed.is_empty() {
            return PreparedView::Settled;
        }
        let share = self.running.as_ref().map_or(0.0, |running| {
            let is_wanted = matches!(&running.job, Job::Edges(part, _) if waiting.contains(&part));
            if is_wanted { running.progress } else { 0.0 }
        });
        if !outlook.in_background && self.running.is_none() {
            return PreparedView::OnExport;
        }
        let ready = (wanted.len() - waiting.len() - failed.len()) as f32;
        PreparedView::Working((ready + share) / wanted.len() as f32)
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
        self.follow_proxies();
        self.follow_frames(is_playing);
        let noisy = self.cache_desk.not_clean(style.format);
        self.follow_clean(&noisy);
        let plain = self.cache_desk.not_detailed(style.format);
        self.follow_detail(&plain, &noisy);
        let hopeless = self.cache_desk.not_smooth(style.format);
        self.follow_smooth([&hopeless, &noisy, &plain]);
        let lacking = self.playback.lacking_edges();
        let version = self.controller.seen_version();
        let since = match self.cache_desk.calm {
            Some((seen, since)) if seen == version && self.preview.is_none() => since,
            _ => now,
        };
        self.cache_desk.calm = Some((version, since));
        let pause = settings.start_after().as_secs_f64();
        let is_calm = now - since >= pause;
        // Кадр, которого ждут глаза, рисуется той же видеокартой.
        let is_awaited = self.playback.awaits_frame();
        let is_exporting = self.exports.queue().has_work();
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
                Job::Proxy(_)
                    | Job::Frames(
                        FrameJob::Weigh { .. } | FrameJob::Render(FramesShelf::Playback, _)
                    )
            );
            let is_held = is_playing || is_awaited || gives_way && !is_calm;
            running.watch.hold(is_held, Instant::now());
            running.run.hold(is_held);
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
        self.state.smooth_frames = self.selected_smooth(&hopeless, outlook);
        self.state.enhance.noise = self.selected_clean(&noisy, outlook);
        self.state.enhance.detail = self.selected_detail(&plain, outlook);
        self.state.enhance.detail_waits = self.detail_waits();
        self.show_readiness(style);
    }

    /// Диск от готовых роликов заполняется быстро, поэтому предел проверяется после каждого.
    fn take_ready(&mut self, done: Done) {
        match done {
            // Новый путь посчитает поток стабилизации, и он же разбудит окно.
            Done::Edges(part) => self.playback.edges_arrived(&part),
            Done::Clean(part) => {
                self.playback.shelves().clean.arrived(&part);
                self.tidy_cache_soon();
            }
            Done::Detail(part, timing) => {
                if let Some(timing) = timing {
                    self.learn_detail_pace(&part, timing);
                }
                self.playback.shelves().detail.arrived(&part);
                self.tidy_cache_soon();
            }
            Done::Smooth(part) => {
                self.playback.shelves().smooth.arrived(&part);
                self.tidy_cache_soon();
            }
            Done::Frames(FramesShelf::Playback, print) => {
                self.frames_ahead.shelf().arrived(print);
                self.tidy_cache_soon();
            }
            Done::Frames(FramesShelf::Originals, print) => {
                self.originals.shelf().arrived(print);
                self.originals.review(self.frames_ahead.survey());
                self.tidy_cache_soon();
            }
            Done::Weighed { parts, seen } => self.frames_ahead.weighed(&parts, seen),
            Done::FileWeighed(source) => self.proxies.weighed(&source),
            Done::Proxy(part) => {
                self.proxies.arrived(&part);
                self.tidy_cache_soon();
            }
            Done::ProxyLost {
                part,
                recipe,
                reason,
            } => self.proxy_lost(part, recipe, &reason),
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
        if let (Some(size), Some(footage)) = (shown, self.proxies.footage()) {
            let shown = Shown { size, footage };
            self.frames_ahead.learn(&pace, shown.seen());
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
        // Проверку по исходникам и пробу записи просят прямо сейчас: фоновое начнётся заново
        // после них.
        let is_urgent = || self.cache_desk.awaits_check() || self.next_original(style).is_some();
        let settings = self.workspace.settings().render_cache;
        let is_wanted = match &running.job {
            Job::Trial(_) => true,
            Job::Check(recipe) => self.cache_desk.check_of(recipe).is_some(),
            Job::Proxy(job) => !is_urgent() && self.proxies.still_wants(job),
            Job::Edges(part, _) => lacking.contains(part),
            Job::Clean(part, _) => self.clean.still_wants(part),
            Job::Detail(part, _) => self.detail.still_wants(part),
            Job::Smooth(part, _) => self.smooth.still_wants(part),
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
            .next_check()
            .or_else(|| self.cache_desk.next_trial())
            .or_else(|| {
                // Экспорт достраивает края всегда, поэтому проверке они нужны раньше кадров.
                let is_time = permit == Permit::Everything && settings.in_background;
                let edges = (is_time || self.checks_originals())
                    .then(|| self.cache_desk.next_edges(lacking, style));
                edges.flatten()
            })
            .or_else(|| {
                let is_time = permit == Permit::Everything && settings.in_background;
                (is_time || self.checks_originals()).then(|| self.next_enhanced(style))?
            })
            .or_else(|| self.next_original(style).map(Job::Frames))
            .or_else(|| {
                // Копии раньше кадров: с ними многие куски успевают и сами.
                (permit == Permit::Everything && !self.is_cache_full())
                    .then(|| self.next_proxy().or_else(|| self.next_frames(style)))?
            });
        // Ленты кадров и миниатюры рисует та же видеокарта. Их последний ответ разбудит окно.
        let job = job.filter(|job| self.media.is_idle() || !job.is_measuring());
        if let Some(job) = job {
            let project = self.controller.document();
            let proxies = Some(ProxiesInUse {
                scale: self.proxies.shelf().look(),
                without: self.workspace.settings().proxies.never.clone(),
            });
            let shelves = self.playback.shelves();
            let refused = self.cache_desk.start(job, project, shelves, proxies).err();
            if let Some(Job::Frames(FrameJob::Weigh { parts, shown })) = refused {
                // Цена так и осталась неизвестной: второй раз не спрашиваем.
                self.frames_ahead.weighed(&parts, shown.seen());
            }
        }
    }

    /// Есть ли работа, которая ждёт только тишины.
    fn has_calm_work(&self, lacking: &[EdgePart], style: FilmStyle) -> bool {
        let settings = self.workspace.settings().render_cache;
        self.cache_desk.running.is_some()
            || settings.in_background && self.cache_desk.next_edges(lacking, style).is_some()
            || settings.in_background && self.next_enhanced(style).is_some()
            || self.next_proxy().is_some()
            || self.next_frames(style).is_some()
    }

    /// Улучшение материала. Каждый шаг берёт готовое у прошлого: шум, детали, плавные кадры.
    fn next_enhanced(&self, style: FilmStyle) -> Option<Job> {
        if self.is_cache_full() {
            return None;
        }
        let clean = self.clean.lacking();
        let clean = clean.map(|part| Job::Clean(part.clone(), style));
        clean
            .or_else(|| Some(Job::Detail(self.detail.lacking()?.clone(), style)))
            .or_else(|| Some(Job::Smooth(self.smooth.lacking()?.clone(), style)))
    }

    fn next_proxy(&self) -> Option<Job> {
        // Пока открыты настройки, запись копий ещё описывают: полслова в ключах кодера — не выбор.
        let is_settled = !self.state.settings.is_open();
        let job = is_settled.then(|| self.proxies.next(self.playback.position()));
        job.flatten().map(Job::Proxy)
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
        let (_, size) = self.playback.document_montage()?;
        let shown = Shown {
            size,
            footage: self.proxies.footage().unwrap_or_default(),
        };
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

    fn selected_edges(&self, lacking: &[EdgePart], outlook: Outlook) -> PreparedView {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        let wanted = order.map(|order| self.playback.edges_of(document, &order));
        wanted.map_or(PreparedView::Settled, |wanted| {
            self.cache_desk.view(lacking, &wanted, outlook)
        })
    }
}

#[cfg(test)]
#[path = "cache_desk_tests.rs"]
mod tests;
