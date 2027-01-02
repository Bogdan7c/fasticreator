//! Службы, которые готовят и проверяют заранее: проба эффектов, работа впрок, физика.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`effects`] | `effect.check`: проба незнакомых эффектов, и чтение `effect.trials` |
//! | [`measure`] | `cache.measure`: какие форматы даются видеокарте, и чтение `cache.formats` |
//! | [`tries`] | `proxy.try`: проба записи, выбранной для лёгких копий |
//! | [`prepare`], [`choice`] | `cache.prepare` и за что взяться сейчас |
//! | [`making`] | Как это делают: одно дело и всё, чего не хватает монтажу |
//! | [`edges`] | Края кадров: сколько их нужно и что не вышло |
//! | [`pieces`] | Одно дело: задание помощнику и имя, под которым его помнят |
//! | [`shelf_news`] | Полку пополнили, свой помощник или экспорт: кому об этом знать |
//! | [`told`] | Чтения `cache.progress`, `cache.clips` и `cache.frames` |
//! | [`range`] | Кадры отрезка, о котором попросили |
//! | [`pace`], [`stopwatch`] | Сколько ждать прибавления деталей |
//! | [`turns`] | Чья очередь к помощнику кеша и что мешает готовить впрок |
//! | [`unseen`] | Монтаж, которого окно не показало: его собирают для планов сами |
//! | [`films`] | Что известно о записи плёнок кеша |
//! | [`physics`] | Физика файлом: `physics.keep`, `physics.forget`, `physics.move` и чтение `physics.kept` |
//! | [`helper`] | Помощник кеша: когда ему начинать, когда замереть и когда уйти |
//! | [`nurse`] | Помощник движка под присмотром ряда |
//!
//! Чем эти службы работают, лежит в [`Ahead`], одном поле общих инструментов, а что помнят — в [`KnownAhead`]. Окно спрашивает память отсюда же, без диска и без замка ядра.
mod choice;
pub mod edges;
pub mod effects;
pub mod films;
mod helper;
pub mod making;
pub mod measure;
mod nurse;
pub mod pace;
pub mod physics;
pub mod pieces;
pub mod postponed;
pub mod prepare;
pub mod range;
pub mod shelf_news;
pub mod stopwatch;
pub mod told;
#[cfg(test)]
mod trials;
pub mod tries;
pub mod turns;
pub mod unseen;

use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    cache_making::{self, CacheTask, Minder, Stop},
    effect_trial::{HelperJudge, Judge, KnownEffects},
    engine::{
        ahead::{AheadRules, KnownFootage, KnownFrames, KnownProxies, frames::FramesShelf},
        cache_gate::CacheGates,
        cache_kind::CacheKind,
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{Served, attention::Attention, underway::Underway},
};
use kernel::ProjectTurn;
use media_engine::{films::FilmStyle, playback::Wake};
use physics::{place::Homestead, recorder::Recorder};
use protocol::{Place, Refusal};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};
use unseen::Assembling;

fn edition_in(replaced: &HashMap<PathBuf, u64>, piece: &pieces::Piece) -> u64 {
    let times = piece.file().and_then(|file| replaced.get(file));
    times.copied().unwrap_or_default()
}

pub(super) fn all() -> Vec<Served> {
    let urgent = turns::Urgent::default();
    let mut all = vec![
        Served::by(effects::Check::default()),
        Served::by(measure::Measure {
            urgent: urgent.clone(),
        }),
        Served::by(tries::Try {
            urgent: urgent.clone(),
        }),
        Served::by(prepare::Prepare::beside(urgent)),
        Served::by(postponed::Forget),
    ];
    all.extend(physics::all());
    all
}

/// Монтаж, каким его видно из этого места.
fn seen_from(document: &Project, knowledge: &Knowledge, from: &Place) -> Result<Project, Refusal> {
    let place = operations::place_of(from).map_err(Refusal::from)?;
    let seen = document.seen_from(place, knowledge);
    seen.map_err(|gone| operations::fault_of_place(gone).into())
}

/// Кто пробует эффекты. Судью заводят на работу: итог зависит от видеокарты, а она бывает и своя, и окна.
pub type Judging = Arc<dyn Fn(&Underway<'_>) -> Result<Box<dyn Judge>, Refusal> + Send + Sync>;

/// Кто пишет плёнки кеша. Настоящий исполнитель — отдельный процесс.
pub type Making = Arc<
    dyn Fn(
            &CacheTask,
            &mut cache_making::Helper,
            &dyn Minder,
            &mut dyn FnMut(f32),
        ) -> Result<(), Stop>
        + Send
        + Sync,
>;

/// Память служб этой папки: ни диска, ни видеокарты в ней нет. Копия — о том же самом.
#[derive(Clone)]
pub struct KnownAhead {
    /// Что известно об эффектах, которых программа не знает сама.
    pub effects: KnownEffects,
    /// Что известно о записи плёнок кеша.
    pub films: films::KnownFilms,
    /// Каким файлам монтажа нужны лёгкие копии и чего ещё нет.
    pub proxies: KnownProxies,
    /// Сколько краёв нужно клипам, которым убирают тряску, и что не вышло.
    pub edges: edges::KnownEdges,
    /// Чего не хватает клипам, которые просили улучшить кадры файлов.
    pub footage: KnownFootage,
    /// Какие куски монтажа готовы и каких не хватает.
    pub frames: KnownFrames,
    /// Как быстро видеокарта прибавляет детали.
    pub detail_pace: pace::KnownDetailPace,
    /// За что помощник уже взялся и что ему мешает.
    pub preparing: turns::Preparing,
    /// Какая физика уже лежит файлом и что с ней делают.
    pub physics: physics::known::KnownPhysics,
    /// Просьбы, которым сейчас не хватает места в кеше или чужой работы.
    pub postponed: postponed::Postponed,
    /// О каком проекте всё это.
    opened: Arc<Mutex<OfProject>>,
    /// Сколько раз переписали каждый файл, пока программа открыта.
    replaced: Arc<Mutex<HashMap<PathBuf, u64>>>,
    /// Сколько раз на полку приходило то, из чего рисуют кадры файлов.
    arrivals: Arc<AtomicU64>,
    /// Кто показывает монтаж планам прямо сейчас.
    showing: Arc<Mutex<()>>,
}

/// Право показать планам монтаж: [`KnownAhead::showing`].
#[must_use]
pub struct Showing<'a>(
    #[expect(dead_code, reason = "нужно не значение, а то, что оно живо")] MutexGuard<'a, ()>,
);

impl KnownAhead {
    fn new(proxies: KnownProxies, frames: KnownFrames) -> Self {
        Self {
            effects: KnownEffects::default(),
            films: films::KnownFilms::default(),
            proxies,
            edges: edges::KnownEdges::default(),
            footage: KnownFootage::default(),
            frames,
            detail_pace: pace::KnownDetailPace::default(),
            preparing: turns::Preparing::default(),
            physics: physics::known::KnownPhysics::default(),
            postponed: postponed::Postponed::default(),
            opened: Arc::default(),
            replaced: Arc::default(),
            arrivals: Arc::default(),
            showing: Arc::default(),
        }
    }

    /// Показать планам монтаж вправе один за раз: окно или служба вместо него. Держат ответ, пока не показали всем планам: иначе у одних остался бы монтаж одного, а у других — другого.
    pub fn showing(&self) -> Showing<'_> {
        Showing(self.showing.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Открыт этот проект. Планы и неудачи прежнего забывают: его монтаж ничего больше не просит, а причину неудачи могли и устранить. Говорят об этом и окно, раньше чем показать
    /// новый монтаж, и службы: окна может и не быть ([`Memory::opens`](crate::session::works::tools::Memory)).
    pub fn opens(&self, project: ProjectTurn) {
        // Замок держат до конца: узнавший вторым не должен показать новый монтаж, пока первый забывает прежний.
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if opened.turn_to(project) == Turned::Newer {
            self.proxies.forget_project();
            self.edges.forget();
            self.footage.forget_project();
            self.frames.forget_project();
            self.postponed.forget();
            self.physics.forget_project();
            self.preparing.forget_project();
        }
    }

    /// Рассказывает памяти о неудаче работы, которую делали для `project`. Открыт уже другой — молчит: о его файлах она ничего не говорит, хотя бы они и были теми же самыми.
    pub(in crate::session) fn hears_of(
        &self,
        project: Option<ProjectTurn>,
        tell: impl FnOnce(&Self),
    ) {
        // Под этим замком прежний проект и забывают: между вопросом и рассказом его не сменят.
        let opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if !opened.is_former(project) {
            tell(self);
        }
    }

    /// Чем пишут недостающее: формат выбирают настройки и пробы, и без кадра окна он тоже бывает другим.
    /// `None` — о видеокарте ещё ничего не известно.
    fn writes_with(&self, rules: &AheadRules) -> Option<FilmStyle> {
        let trials = self.films.trials()?;
        let style = rules.style(&trials);
        self.edges.writes_with(style.format);
        self.footage.writes_with(style.format);
        self.frames.writes_with(style);
        self.proxies.writes_with(trials.best());
        Some(style)
    }

    /// Кого звать, когда узнали новое.
    pub fn calls(&self, wake: &Wake) {
        self.effects.calls(Arc::clone(wake));
        self.films.calls(Arc::clone(wake));
        self.proxies.calls(Arc::clone(wake));
        self.footage.calls(Arc::clone(wake));
        self.frames.calls(Arc::clone(wake));
        self.physics.calls(Arc::clone(wake));
    }

    /// Файл переписали под прежним именем: что посчитали и что не вышло по прежнему, к нему не относится. Планы составят заново.
    pub(in crate::session) fn file_is_replaced(&self, file: &Path) {
        // Раньше планов: дело, которое попросят по ним, обязано называться уже по-новому.
        *self.replaced().entry(file.to_owned()).or_default() += 1;
        self.edges.file_is_replaced(file);
        self.proxies.file_is_replaced(file);
        self.footage.file_is_replaced(file);
    }

    fn replaced(&self) -> MutexGuard<'_, HashMap<PathBuf, u64>> {
        self.replaced.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Под каким именем помнят дело. По переписанному файлу оно другое: прежнее сделали или бросили, а за это ещё не брались.
    fn key_of(&self, piece: &pieces::Piece) -> String {
        match self.edition_of(piece) {
            0 => piece.key(),
            times => format!("{times}@{}", piece.key()),
        }
    }

    /// Которая это версия файла, из которого делают дело: сколько раз его переписали при открытой программе.
    fn edition_of(&self, piece: &pieces::Piece) -> u64 {
        edition_in(&self.replaced(), piece)
    }

    /// Рассказывает о неудаче, если файл дела с тех пор не переписали: к новому она не относится. `edition` — по какой версии работали.
    fn fails_with(&self, piece: &pieces::Piece, edition: u64, tell: impl FnOnce()) {
        // Под этим замком версия и меняется, а прежние неудачи забывают сразу после: запоздать с рассказом не выйдет.
        let replaced = self.replaced();
        if edition_in(&replaced, piece) == edition {
            tell();
        }
    }

    /// На полку легло то, из чего рисуют кадры файлов.
    fn has_arrived(&self) {
        self.arrivals.fetch_add(1, Ordering::AcqRel);
    }

    /// Сколько раз такое было. Число выросло — того, чего не хватало, может уже и хватать.
    fn arrivals(&self) -> u64 {
        self.arrivals.load(Ordering::Acquire)
    }

    /// С этой полки убрали лишнее: увиденному на ней больше не верят. Неудачи помнят дальше: места от них не убыло. Читает папку.
    pub fn swept(&self, kind: CacheKind) {
        match kind {
            CacheKind::Proxies => self.proxies.look_again(),
            CacheKind::Frames => self.frames.look_at(FramesShelf::Playback),
            CacheKind::Originals => self.frames.look_at(FramesShelf::Originals),
            CacheKind::CleanFootage | CacheKind::DetailedFootage | CacheKind::SmoothFrames => {
                self.footage.look_again();
            }
            _ => {}
        }
    }

    /// Эту полку чистили: увиденное на ней и прежние неудачи забывают. Читает папку, поэтому зовут из работы или по просьбе человека.
    pub fn cleared(&self, kind: CacheKind) {
        match kind {
            CacheKind::Proxies => self.proxies.look_at_disk(),
            CacheKind::Frames => self.frames.look_at_disk(FramesShelf::Playback),
            CacheKind::Originals => self.frames.look_at_disk(FramesShelf::Originals),
            CacheKind::CleanFootage | CacheKind::DetailedFootage | CacheKind::SmoothFrames => {
                self.footage.look_at_disk();
            }
            // Чего на ней теперь нет, посмотрит стабилизация.
            CacheKind::Edges => self.edges.forget(),
            // О том, что лежит на этих полках, службы впрок не помнят.
            CacheKind::CleanVoices
            | CacheKind::Cutouts
            | CacheKind::Covers
            | CacheKind::CameraMotion
            | CacheKind::Transcripts => {}
        }
    }
}

/// Чьими руками работают эти службы.
#[derive(Clone)]
pub struct Makers {
    pub judging: Judging,
    pub making: Making,
    pub recorder: Recorder,
    /// Кто соберёт монтаж, пока окно свёрнуто.
    pub assembling: Assembling,
}

impl Makers {
    /// Настоящие помощники.
    pub fn of_helpers() -> Self {
        Self {
            judging: judging_by_helpers(),
            making: Arc::new(|task, helper, minder, say| helper.make(task, minder, say)),
            recorder: physics::recorder::by_the_works(),
            assembling: unseen::by_the_workshop(),
        }
    }
}

/// Исполнители служб этой папки и то, что они помнят.
#[derive(Clone)]
pub struct Ahead {
    pub(super) judging: Judging,
    pub(super) making: Making,
    /// Кто считает физику и пишет её в файл.
    pub(super) recorder: Recorder,
    pub(super) assembling: Assembling,
    /// Чья папка рядом с проектом и на что он ссылается.
    pub(super) place: Arc<dyn Homestead>,
    /// Как запись в кеш расходится с его очисткой.
    pub gates: CacheGates,
    pub known: KnownAhead,
}

impl Ahead {
    /// `place` — папка рядом с проектом: чья она, знает тот, кто держит его файл. `gates` — те же полки кеша, что у остальных служб: очищают их у всех сразу. `attention` будит того, кто решает, чего службам не хватает: по документу всего не узнать.
    pub fn new(
        makers: Makers,
        (proxies, frames): (KnownProxies, KnownFrames),
        place: Arc<dyn Homestead>,
        gates: &CacheGates,
        attention: &Attention,
    ) -> Self {
        let known = KnownAhead::new(proxies, frames);
        let attention = attention.clone();
        let stir: Wake = Arc::new(move || attention.stir());
        known.calls(&stir);
        let Makers {
            judging,
            making,
            recorder,
            assembling,
        } = makers;
        Self {
            judging,
            making,
            recorder,
            assembling,
            place,
            gates: gates.clone(),
            known,
        }
    }

    /// Те же службы, но рядом с проектом хозяйничает этот.
    #[cfg(test)]
    pub fn living_at(self, place: Arc<dyn Homestead>) -> Self {
        Self { place, ..self }
    }
}

/// Проба в отдельном процессе, на той видеокарте, которая под рукой у служб.
fn judging_by_helpers() -> Judging {
    Arc::new(|underway| Ok(Box::new(HelperJudge::new(&underway.kit()?.gpu))))
}
