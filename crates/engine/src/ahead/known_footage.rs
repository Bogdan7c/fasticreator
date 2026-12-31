//! Улучшенные кадры файлов открытого монтажа: последний план и всё, что не вышло.
use super::{
    footage::{FootageJob, FootageKind, FootagePlan, FootageShelves, Hopeless, plan},
    planned::{Planned, Planning},
};
use crate::shelves::Shelves;
use media_engine::{
    films::FilmFormat,
    playback::Wake,
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc::Receiver},
};

/// Копия указывает на ту же память.
#[derive(Clone)]
pub struct KnownFootage(Planned<Planner>);

impl Default for KnownFootage {
    fn default() -> Self {
        Self(Planned::new(Planner::default))
    }
}

impl KnownFootage {
    /// Кого звать, когда план монтажа на экране готов, пусть и прежний.
    pub fn calls(&self, wake: Wake) {
        self.0.calls(wake);
    }

    /// Чего не хватает монтажу на экране. `None` — его там нет, и готовить кадры самим не для кого.
    pub fn of_shown(&self) -> Option<Arc<FootagePlan>> {
        self.0.of_shown()
    }

    /// Последний составленный план, о каком бы монтаже ни спрашивали.
    pub fn plan(&self) -> Arc<FootagePlan> {
        self.0.plan()
    }

    /// То же, но `None`, пока считают: судить по прежнему рано.
    pub fn settled(&self) -> Option<Arc<FootagePlan>> {
        self.0.settled()
    }

    /// Чего не хватает этому монтажу. Спрашивает окно, в каждом кадре. `None` — на экране сейчас не документ, и прежний план ещё годится. `format` — чем писать недостающее.
    pub fn seek(&self, montage: Option<&Arc<Timeline>>, shelves: &Shelves, format: FilmFormat) {
        let known = || self.0.asked().map(|asked| asked.montage);
        if let Some(montage) = montage.cloned().or_else(known) {
            self.0.seek(Question::of(montage, None, shelves, format));
        }
    }

    /// То же о монтаже, которого на экране нет, целом или об одном его отрезке: ответ придёт один раз.
    pub fn plan_of(
        &self,
        (montage, within): (Arc<Timeline>, Option<MediaRange>),
        shelves: &Shelves,
        format: FilmFormat,
    ) -> Receiver<Arc<FootagePlan>> {
        let question = Question::of(montage, within, shelves, format);
        self.0.ask_once(question)
    }

    /// Готовое легло на диск: пишет его другой процесс, и полки о нём ещё не знают. `shelves` — те, для которых делали; у окна они могли уже смениться.
    pub fn arrived(&self, job: &FootageJob, shelves: &Shelves) {
        let shown = self.0.asked().map(|asked| asked.shelves);
        let all = [Some(FootageShelves::of(shelves)), shown];
        for shelves in all.into_iter().flatten() {
            match job {
                FootageJob::Clean(part) => shelves.clean.arrived(part),
                FootageJob::Detail(part) => shelves.detail.arrived(part),
                FootageJob::Smooth(part) => shelves.smooth.arrived(part),
            }
        }
        // Новый план окно спросит само: перемену видно по номеру полки.
        self.0.call();
    }

    /// С этим файлом не вышло. Другим форматом попробуют снова.
    pub fn lost(&self, job: &FootageJob, format: FilmFormat) {
        let source = job.source().to_owned();
        self.0.tell(News::Lost(job.kind(), source, format));
    }

    /// Кеш чистили: неудачи забываются. Сами полки забывает тот, чьи они.
    pub fn look_at_disk(&self) {
        self.0.tell(News::Afresh);
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        self.0.forget();
    }
}

impl FootageShelves {
    fn of(shelves: &Shelves) -> Self {
        Self {
            clean: shelves.clean.clone(),
            detail: shelves.detail.clone(),
            smooth: shelves.smooth.clone(),
        }
    }
}

#[derive(Clone)]
struct Question {
    montage: Arc<Timeline>,
    /// `None` — весь монтаж.
    within: Option<MediaRange>,
    shelves: FootageShelves,
    /// Которые по счёту перемены на полках.
    editions: [u64; 3],
    format: FilmFormat,
}

impl Question {
    fn of(
        montage: Arc<Timeline>,
        within: Option<MediaRange>,
        shelves: &Shelves,
        format: FilmFormat,
    ) -> Self {
        Self {
            montage,
            within,
            editions: [
                shelves.clean.edition(),
                shelves.detail.edition(),
                shelves.smooth.edition(),
            ],
            shelves: FootageShelves::of(shelves),
            format,
        }
    }
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.montage, &other.montage)
            && self.within == other.within
            && self.shelves == other.shelves
            && self.editions == other.editions
            && self.format == other.format
    }
}

enum News {
    Lost(FootageKind, PathBuf, FilmFormat),
    /// Кеш чистили.
    Afresh,
}

#[derive(Default)]
struct Planner {
    hopeless: Hopeless,
}

impl Planning for Planner {
    type Question = Question;
    type Plan = FootagePlan;
    type News = News;

    const NAME: &'static str = "footage-plan";

    fn is_about(one: &Question, other: &Question) -> bool {
        Arc::ptr_eq(&one.montage, &other.montage)
    }

    fn note(&mut self, news: News) {
        match news {
            News::Lost(kind, source, format) => self.hopeless.add(kind, source, format),
            News::Afresh => self.hopeless = Hopeless::default(),
        }
    }

    fn plan(&mut self, question: &Question, _: &dyn Fn() -> bool) -> Option<FootagePlan> {
        let montage = &question.montage;
        let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
        let within = question.within.unwrap_or(whole);
        Some(plan(
            (montage, within),
            &question.shelves,
            question.format,
            &self.hopeless,
        ))
    }
}
