//! Улучшенные кадры файлов открытого монтажа: последний план и всё, что не вышло.
use super::{
    footage::{FileFrames, FootageJob, FootagePlan, FootageShelves, Hopeless, plan},
    planned::{Planned, Planning},
};
use crate::{
    helper_channel::HelperFailure, model::project::Project, refusal::EngineRefusal,
    shelves::Shelves,
};
use media_engine::{
    films::FilmFormat,
    playback::Wake,
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    path::{Path, PathBuf},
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

    /// То же, но `None`, пока считают: за новое берутся только по досчитанному.
    pub fn settled_of_shown(&self) -> Option<Arc<FootagePlan>> {
        self.0.settled_of_shown()
    }

    /// О том ли монтаже последний план, который на экране: новый могли ещё не досчитать.
    pub fn is_of_shown(&self) -> bool {
        self.0.is_of_shown()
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
    pub fn seek(
        &self,
        seen: Option<(&Arc<Timeline>, &Project)>,
        shelves: &Shelves,
        format: FilmFormat,
    ) {
        let known = self.0.asked();
        let known = known.map(|asked| (asked.montage, asked.files));
        let about = match (seen, known) {
            // Тот же монтаж — те же файлы: второй раз их не обходят.
            (Some((montage, _)), Some((known, files))) if Arc::ptr_eq(montage, &known) => {
                (known, files)
            }
            (Some((montage, document)), _) => {
                (Arc::clone(montage), Arc::new(FileFrames::of(document)))
            }
            (None, Some(known)) => known,
            (None, None) => return,
        };
        self.0.seek(Question::of(about, None, shelves, format));
    }

    /// Недостающее пишут теперь этим форматом: прежний не дался, или выбрали другой. Зовёт служба: окно могли и свернуть.
    pub fn writes_with(&self, format: FilmFormat) {
        self.0.asks_again(|asked| asked.format = format);
    }

    /// То же о монтаже, которого на экране нет, целом или об одном его отрезке: ответ придёт один раз.
    pub fn plan_of(
        &self,
        (montage, within): (Arc<Timeline>, Option<MediaRange>),
        document: &Project,
        shelves: &Shelves,
        format: FilmFormat,
    ) -> Receiver<Arc<FootagePlan>> {
        let about = (montage, Arc::new(FileFrames::of(document)));
        let question = Question::of(about, within, shelves, format);
        self.0.ask_once(question)
    }

    /// Что вышло по [`plan_of`](Self::plan_of): без окна чтения рассказывают об этом. Зовут, убедившись, что проект тот же.
    pub fn planned(&self, plan: &Arc<FootagePlan>) {
        self.0.shows_unasked(plan);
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
        // План пересчитают сразу: от готового зависит следующее дело, а кадра окна можно и не дождаться.
        let is_shown = self
            .0
            .asks_again(|asked| asked.editions = asked.shelves.editions());
        if !is_shown {
            self.0.call();
        }
    }

    /// Этого не вышло. Другим форматом попробуют снова.
    pub fn lost(&self, job: &FootageJob, format: FilmFormat, why: &HelperFailure) {
        self.0.tell(News::Lost(Box::new(Lost {
            job: job.clone(),
            format,
            is_about_file: is_about_file(why),
        })));
    }

    /// Файл переписали под прежним именем: ни готовое, ни неудачи прежнего к нему не относятся.
    pub fn file_is_replaced(&self, source: &Path) {
        self.look_again();
        self.0.tell(News::Replaced(source.to_owned()));
    }

    /// Кеш чистили: и увиденное на полках, и неудачи забываются.
    pub fn look_at_disk(&self) {
        self.look_again();
        self.0.tell(News::Afresh);
    }

    /// С полок убрали лишнее: что на них осталось, смотрят заново. Неудачи помнят дальше.
    pub fn look_again(&self) {
        self.0.asks_again(|asked| {
            let FootageShelves {
                clean,
                detail,
                smooth,
            } = &asked.shelves;
            clean.look_again();
            detail.look_again();
            smooth.look_again();
            asked.editions = asked.shelves.editions();
        });
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        self.0.forget();
        self.0.tell(News::Closed);
    }
}

/// Беда ли это самого файла: его нет, не открыть или в нём нет картинки. С остальными его кусками выйдет то же, и пробовать их незачем.
const fn is_about_file(why: &HelperFailure) -> bool {
    match why {
        HelperFailure::MissingFiles(_) => true,
        HelperFailure::Told(_) => false,
        HelperFailure::Engine(why) => matches!(
            why,
            EngineRefusal::FileMissing { .. }
                | EngineRefusal::CannotOpen { .. }
                | EngineRefusal::NoPicture { .. }
        ),
    }
}

#[derive(Clone)]
struct Question {
    montage: Arc<Timeline>,
    files: Arc<FileFrames>,
    /// `None` — весь монтаж.
    within: Option<MediaRange>,
    shelves: FootageShelves,
    /// Которые по счёту перемены на полках.
    editions: [u64; 3],
    format: FilmFormat,
}

impl Question {
    fn of(
        (montage, files): (Arc<Timeline>, Arc<FileFrames>),
        within: Option<MediaRange>,
        shelves: &Shelves,
        format: FilmFormat,
    ) -> Self {
        let shelves = FootageShelves::of(shelves);
        Self {
            montage,
            files,
            within,
            editions: shelves.editions(),
            shelves,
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
    Lost(Box<Lost>),
    /// Под этим именем теперь другой файл.
    Replaced(PathBuf),
    /// Кеш чистили.
    Afresh,
    /// Проект закрыли.
    Closed,
}

struct Lost {
    job: FootageJob,
    format: FilmFormat,
    is_about_file: bool,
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
            News::Lost(lost) if lost.is_about_file => self.hopeless.add_file(&lost.job),
            News::Lost(lost) => self.hopeless.add(lost.job, lost.format),
            News::Replaced(source) => self.hopeless.forget_file(&source),
            // Причину могли и устранить: в другом проекте с тем же файлом пробуют снова.
            News::Afresh | News::Closed => self.hopeless = Hopeless::default(),
        }
    }

    fn plan(&mut self, question: &Question, _: &dyn Fn() -> bool) -> Option<FootagePlan> {
        let montage = &question.montage;
        let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
        let within = question.within.unwrap_or(whole);
        Some(plan(
            (montage, within),
            &question.files,
            &question.shelves,
            question.format,
            &self.hopeless,
        ))
    }
}
