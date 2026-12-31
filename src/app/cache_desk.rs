//! Края кадров из соседних: последнее, что готовит впрок само окно, а не служба `cache.prepare`.
//!
//! Помощник у всех один: кодер берут под расписку, и служба берёт его там же. Сначала идут пробы форматов: от них зависит, чем писать остальное, а края нужны раньше всего другого —
//! экспорт достраивает их всегда. Воспроизведению помощник уступает, а на время экспорта закрывается совсем.
use super::EditorApp;
use crate::{
    cache_making::{CacheEvent, CacheMaker, CacheRun, CacheTask, Stop},
    engine::{coder::Coder, steady_making::need_of},
    session::{services::ahead::films::KnownFilms, works::attention::Heavy},
    state::prepared::PreparedView,
    ui::notices,
};
use media_engine::{
    films::{FilmFormat, FilmStyle},
    steady::EdgePart,
};

pub(super) struct CacheDesk {
    maker: Box<dyn CacheMaker>,
    running: Option<Running>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишем: итог был бы прежним.
    failed: Vec<(EdgePart, FilmFormat)>,
    /// Что известно о форматах видеокарты.
    films: KnownFilms,
    /// Сколько раз кеш очищали, когда стол вспоминал готовое.
    clearings: u64,
}

struct Running {
    part: EdgePart,
    style: FilmStyle,
    progress: f32,
    run: Box<dyn CacheRun>,
}

impl CacheDesk {
    pub(super) const fn new(maker: Box<dyn CacheMaker>, films: KnownFilms) -> Self {
        Self {
            maker,
            running: None,
            failed: Vec::new(),
            films,
            clearings: 0,
        }
    }

    /// Останавливает помощника: он закроется сам, ждать его незачем.
    pub(super) fn stop(&mut self) {
        self.running = None;
    }

    /// Очищали ли кеш с прошлого раза. `clearings` — сколько раз это делали всего.
    pub(super) fn notices_clearing(&mut self, clearings: u64) -> bool {
        std::mem::replace(&mut self.clearings, clearings) != clearings
    }

    /// Кеш очистили или сменился проект: неудачи тоже забываются.
    pub(super) fn forget(&mut self) {
        self.stop();
        self.failed.clear();
    }

    /// Забирает события. Отдаёт то, что легло на диск.
    fn collect(&mut self) -> Vec<EdgePart> {
        let mut ready = Vec::new();
        while let Some(running) = &mut self.running {
            match running.run.poll() {
                None => break,
                Some(CacheEvent::Progress(done)) => running.progress = done,
                Some(CacheEvent::Ended(outcome)) => {
                    let (part, format) = (running.part.clone(), running.style.format);
                    self.running = None;
                    match outcome {
                        Ok(()) => ready.push(part),
                        // Остановили сами: понадобится — посчитается снова. А о незапустившемся помощнике поток, который его ведёт, говорит той же неудачей, что и о деле.
                        Err(Stop::Cancelled | Stop::NotStarted(_) | Stop::Skipped(_)) => {}
                        Err(Stop::Failed(failure)) => {
                            let reason = notices::helper_failure_text(&failure);
                            eprintln!("Края {} не достроены: {reason}", part.source.display());
                            // Виноват может быть и сам формат: проба это покажет, и автоматика возьмёт другой.
                            self.films.suspect(format);
                            self.failed.push((part, format));
                        }
                    }
                }
            }
        }
        ready
    }

    fn has_failed(&self, part: &EdgePart, format: FilmFormat) -> bool {
        let mut failed = self.failed.iter();
        failed.any(|(lost, with)| lost == part && *with == format)
    }

    /// Место для новой работы: идущей нет, а попросить о чём-то можно.
    pub(super) fn is_free(&self) -> bool {
        self.running.is_none()
    }

    fn next(&self, lacking: &[EdgePart], style: FilmStyle) -> Option<EdgePart> {
        let mut waiting = lacking.iter();
        let part = waiting.find(|part| !self.has_failed(part, style.format));
        part.cloned()
    }

    fn start(&mut self, part: EdgePart, style: FilmStyle, coder: Coder) {
        self.running = Some(Running {
            run: self.maker.start(CacheTask::edges(&part, style), coder),
            part,
            style,
            progress: 0.0,
        });
    }

    /// Как идут дела с кусками `wanted`: их просит выделенный клип.
    fn view(&self, lacking: &[EdgePart], wanted: &[EdgePart], outlook: Outlook) -> PreparedView {
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) =
            missing.partition(|part| self.has_failed(part, outlook.format));
        if !failed.is_empty() && !self.films.is_in_doubt() {
            return PreparedView::Failed;
        }
        if waiting.is_empty() && failed.is_empty() {
            return PreparedView::Settled;
        }
        let share = self.running.as_ref().map_or(0.0, |running| {
            if waiting.contains(&&running.part) {
                running.progress
            } else {
                0.0
            }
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
    /// Раз в кадр: показывает монтаж службам, которые готовят впрок, двигает края и рассказывает человеку, что готово. Можно ли занимать видеокарту, решает
    /// [`Attention`](crate::session::works::attention::Attention).
    pub(super) fn follow_cache_making(&mut self, context: &egui::Context) {
        for part in self.cache_desk.collect() {
            // Пришло всё, чего не хватало, — служба посчитает путь заново: с краями картинку приближают меньше.
            if self.engine_ports.objects().steady().edges_arrived(&part) {
                self.engine_ports.afresh().ask_again();
            }
        }
        let settings = self.workspace.settings().render_cache;
        let style = settings.style(&self.format_trials);
        let lacking = self.engine_ports.objects().steady().lacking_edges();
        self.follow_edges(&lacking, style, context);
        // Планы прежнего проекта забывают раньше, чем покажут новый монтаж.
        self.engine_ports
            .ahead()
            .opens(self.controller.project_turn());
        // Раньше самих вопросов: ответ мог бы прийти раньше, чем службы узнают, что им мешает.
        self.tell_obstacles(self.needs_helper(&lacking, style));
        self.follow_proxies();
        self.follow_frames(style);
        self.follow_footage(style);
        let outlook = Outlook {
            format: style.format,
            in_background: settings.in_background,
        };
        self.state.steady_edges = self.selected_edges(&lacking, outlook);
        self.show_footage();
        self.show_readiness();
    }

    fn follow_edges(&mut self, lacking: &[EdgePart], style: FilmStyle, context: &egui::Context) {
        let attention = self.engine_ports.attention().clone();
        let running = self.cache_desk.running.as_ref();
        let is_wanted = running.is_none_or(|running| lacking.contains(&running.part));
        // Экспорт достраивает нужное сам, и второй кодер рядом с ним ни к чему.
        if attention.is_exporting() || !is_wanted {
            self.cache_desk.stop();
        }
        let pause = self.workspace.settings().render_cache.start_after();
        self.start_edges(lacking, style, attention.heavy(pause));
        if let Some(running) = &mut self.cache_desk.running {
            running.run.hold(attention.eyes_wait());
        }
        if let Some(left) = attention.calm_in(pause)
            && self.needs_helper(lacking, style)
        {
            // Правок больше не будет, а начать всё равно надо.
            context.request_repaint_after(left);
        }
    }

    fn start_edges(&mut self, lacking: &[EdgePart], style: FilmStyle, permit: Heavy) {
        // Пробы делает служба, и сначала они: от них зависит, чем писать остальное.
        let is_ours = self.cache_desk.is_free() && !self.awaits_trials();
        if !is_ours || self.cache_desk.films.is_in_doubt() || permit == Heavy::Nothing {
            return;
        }
        let in_background = self.workspace.settings().render_cache.in_background;
        let is_time = permit == Heavy::Everything && in_background;
        // Экспорт достраивает края всегда, поэтому проверке по исходникам они нужны раньше кадров.
        if !is_time && !self.checks_originals() {
            return;
        }
        let part = self.cache_desk.next(lacking, style);
        // Кодер ещё у прежнего помощника или у службы: спросят в следующем кадре.
        let coder = part
            .is_some()
            .then(|| self.exports.borrow_coder())
            .flatten();
        if let Some((part, coder)) = part.zip(coder) {
            self.cache_desk.start(part, style, coder);
        }
    }

    /// Занят ли помощник окном или вот-вот понадобится ему: края важнее работы служб, экспорт достраивает их всегда.
    fn needs_helper(&self, lacking: &[EdgePart], style: FilmStyle) -> bool {
        let settings = self.workspace.settings().render_cache;
        let is_first = settings.in_background || self.checks_originals();
        !self.cache_desk.is_free() || is_first && self.cache_desk.next(lacking, style).is_some()
    }

    fn selected_edges(&self, lacking: &[EdgePart], outlook: Outlook) -> PreparedView {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        // Все куски краёв, которые нужны клипу с такой просьбой, а не только недостающие.
        let wanted = order.map(|order| {
            let fill = need_of(document, &order).and_then(|need| need.fill);
            fill.map_or_else(Vec::new, |filmed| EdgePart::covering(&filmed))
        });
        wanted.map_or(PreparedView::Settled, |wanted| {
            self.cache_desk.view(lacking, &wanted, outlook)
        })
    }
}

#[cfg(test)]
#[path = "cache_desk_tests.rs"]
mod tests;
