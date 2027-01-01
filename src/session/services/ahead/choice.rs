//! За что взяться сейчас и бросать ли начатое.
//!
//! Порядок сложился живыми проверками: пробы форматов, края, улучшенные файлы, проверка по исходникам, лёгкие копии, готовые кадры. Кадры рисуют по улучшенным файлам, поэтому и проверка, и
//! готовые кадры ждут их, а с копиями многие куски успевают и сами.
use super::{
    KnownAhead,
    helper::Pace,
    pieces::Piece,
    turns::{Drops, Obstacles},
};
use crate::engine::ahead::{
    AheadRules,
    frames::{FrameJob, FramesShelf},
};
use media_engine::{films::FilmStyle, steady::EdgePart, time::MediaTime};
use std::time::Duration;

/// Улучшенный файл дорог, и начатый кусок доделывают, что бы ни делала рука. А копия и готовые кадры уступают ей и посреди дела. Отрезок проверяют по исходникам — и файлы, и кадры
/// нужны сейчас.
pub(super) const fn pace_of(piece: &Piece, obstacles: Obstacles, calm: Duration) -> Pace {
    if piece.is_light() {
        Pace {
            before: calm,
            during: calm,
        }
    } else if obstacles.checks.is_some() {
        Pace::ASKED
    } else {
        Pace {
            before: calm,
            during: Duration::ZERO,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Choice<'a> {
    pub known: &'a KnownAhead,
    pub rules: AheadRules,
    pub obstacles: Obstacles,
    /// Кеш полон, и убирать из него больше нечего.
    pub is_cache_full: bool,
    pub drops: Option<Drops>,
    pub playhead: MediaTime,
    /// Каких кусков краёв не хватает стабилизации.
    pub lacking_edges: &'a [EdgePart],
    /// Чем писать. `None` — о видеокарте ещё ничего не известно.
    pub style: Option<FilmStyle>,
}

impl Choice<'_> {
    /// Ушёл ли человек от куска, который выбрали, глядя на `chosen_at`: тогда первым был он, а теперь другой. Не бывший первым и тогда (впереди стоящее не
    /// выходит) не уступает, иначе его заказывали бы и бросали без конца.
    pub fn has_left(&self, piece: &Piece, chosen_at: MediaTime) -> bool {
        let first = |playhead| Choice { playhead, ..*self }.pieces().into_iter().next();
        let now = first(self.playhead);
        now.is_some_and(|other| other != *piece) && first(chosen_at).as_ref() == Some(piece)
    }

    /// Доделывать ли начатое.
    pub fn keeps(&self, begun: &Piece) -> bool {
        let known = self.known;
        // Проверку по исходникам просят прямо сейчас: фоновое начнётся заново после неё.
        let is_free = || self.drops.is_none() && self.originals().is_empty();
        match begun {
            Piece::Edges(part, _) => {
                self.drops != Some(Drops::Everything) && self.lacking_edges.contains(part)
            }
            Piece::Footage(job, _) => {
                let plan = known.footage.of_shown();
                self.drops != Some(Drops::Everything)
                    && plan.is_some_and(|plan| plan.still_wants(job))
            }
            Piece::Proxy(job) => {
                let plan = known.proxies.of_shown();
                is_free() && plan.is_some_and(|plan| plan.still_wants(job))
            }
            Piece::Frames(FrameJob::Render(FramesShelf::Originals, order)) => {
                let is_checked = self.obstacles.checks.is_some_and(|range| {
                    let plan = known.frames.settled();
                    // Пока монтаж разбирают, решать рано.
                    plan.is_none_or(|plan| {
                        let mut parts = plan.within(range);
                        parts.any(|part| part.whole == order.print)
                    })
                });
                is_checked && self.drops != Some(Drops::Everything)
            }
            Piece::Frames(job) => {
                let plan = known.frames.settled();
                is_free() && plan.is_none_or(|plan| plan.still_wants(job))
            }
            // За такое сами не берутся.
            Piece::UnseenFrames(_) => false,
        }
    }

    /// Всё новое, по срочности.
    pub fn pieces(&self) -> Vec<Piece> {
        let obstacles = self.obstacles;
        // От проб форматов зависит, чем писать остальное.
        if self.drops.is_some() || self.known.films.is_in_doubt() {
            return Vec::new();
        }
        // Края экспорт достраивает всегда, и остальное ждёт их, даже если кеш полон: без них другими вышли бы и готовые кадры.
        let edges = self.edges();
        if !edges.is_empty() {
            return edges;
        }
        let mut pieces = if self.is_cache_full {
            Vec::new()
        } else {
            self.footage()
        };
        let originals = self.originals();
        if !originals.is_empty() {
            if !self.awaits_footage() {
                pieces.extend(originals);
            }
            // Остальное уступает проверке, даже пока она сама ждёт файлов.
            return pieces;
        }
        if self.is_cache_full {
            return pieces;
        }
        // Чего не хватает файлам, ещё считают: начатый замер или копия задержали бы их.
        let knows_footage = !self.improves_footage() || self.known.footage.settled().is_some();
        if !obstacles.is_being_set_up && knows_footage {
            pieces.extend(self.copies());
        }
        if !self.awaits_footage() && !self.awaits_copies() {
            pieces.extend(self.frames());
        }
        pieces
    }

    /// Улучшать ли файлы сейчас: без просьбы и в фоне это сделает экспорт.
    const fn improves_footage(&self) -> bool {
        self.rules.in_background || self.obstacles.checks.is_some()
    }

    /// Готовят ли ещё файлы, по которым рисуют кадры. Пока это считают, думают, что готовят.
    fn awaits_footage(&self) -> bool {
        let plan = self.known.footage.settled();
        self.improves_footage() && !self.is_cache_full && plan.is_none_or(|plan| plan.has_work())
    }

    /// Пока открыты настройки, копий не пишут, и ждать их нечего.
    fn awaits_copies(&self) -> bool {
        let plan = self.known.proxies.settled();
        !self.obstacles.is_being_set_up && plan.is_none_or(|plan| plan.has_work())
    }

    fn edges(&self) -> Vec<Piece> {
        let Some(style) = self.style.filter(|_| self.improves_footage()) else {
            return Vec::new();
        };
        let lacking = self.lacking_edges;
        let waiting = self.known.edges.tally(lacking, lacking).waiting.into_iter();
        waiting.map(|part| Piece::Edges(part, style)).collect()
    }

    fn footage(&self) -> Vec<Piece> {
        let plan = self.known.footage.settled_of_shown();
        let plan = plan.filter(|_| self.improves_footage());
        let Some((plan, format)) = plan.and_then(|plan| {
            let format = plan.format()?;
            Some((plan, format))
        }) else {
            return Vec::new();
        };
        let style = FilmStyle {
            format,
            quality: self.rules.quality,
        };
        let jobs = plan.in_order(self.playhead).into_iter();
        jobs.map(|job| Piece::Footage(job, style)).collect()
    }

    /// Чего не хватает отрезку, который проверяют по исходникам.
    fn originals(&self) -> Vec<Piece> {
        let range = self.obstacles.checks;
        let range = range.filter(|_| !self.obstacles.shows_a_try);
        let plan = self.known.frames.settled();
        let jobs = range.zip(plan);
        let jobs = jobs.map(|(range, plan)| plan.originals_within(range));
        let jobs = jobs.into_iter().flatten();
        jobs.map(Piece::Frames).collect()
    }

    fn copies(&self) -> Vec<Piece> {
        let Some(plan) = self.known.proxies.settled_of_shown() else {
            return Vec::new();
        };
        let jobs = plan.in_order(self.playhead).into_iter();
        let jobs = jobs.filter(|job| !(self.obstacles.reads_files && job.is_measuring()));
        jobs.map(Piece::Proxy).collect()
    }

    fn frames(&self) -> Vec<Piece> {
        let obstacles = self.obstacles;
        if obstacles.shows_a_try || obstacles.is_steadying {
            return Vec::new();
        }
        let Some(plan) = self.known.frames.settled() else {
            return Vec::new();
        };
        let jobs = plan.in_order(self.playhead).into_iter();
        let pieces = jobs.map(Piece::Frames);
        // Пока программа сама читает файлы, замер подождёт, и всё, что после него, тоже: оно от него зависит.
        let pieces =
            pieces.take_while(|piece| !(obstacles.reads_files && piece.is_weighing_frames()));
        pieces.collect()
    }
}
