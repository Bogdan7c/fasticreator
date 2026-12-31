//! Что на экране и что слышно у живого окна: чтения `preview.shown`, `player.levels` и `window.notice`.
//!
//! «Правку приняли», «кадр посчитан» и «кадр на экране» — три разных события, и здесь они разведены. Рассказывает о них само окно: кладёт
//! снимок на стол, когда рисует себя и когда его кадр ушёл в показ. Чтение окна не будит. Чего кадру ещё не хватает, выясняют уже в потоке
//! того, кто спросил.
use super::window::{absent, moment, parsed};
use crate::{
    engine::ports::awaited_by,
    model::{
        ids::{ClipId, TrackId},
        time::Time,
    },
};
use kernel::{Reading, ReadingAsked, Readings, reasons};
use media_engine::timeline::{PixelSize, Timeline};
use operations::{Content, wire::ids::Numbered as _};
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, NoInput, Place, Refusal, RefusalCode,
    Revision, Right, Value, input_schema, output_schema,
};
use schemars::JsonSchema;
use serde::Serialize;
use std::{
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, Instant},
};
use trace::FrameId;

pub const SHOWN: &str = "preview.shown";
pub const LEVELS: &str = "player.levels";
pub const NOTICE: &str = "window.notice";

/// Что показывает кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    /// Подтверждённый документ.
    Document,
    /// Правку, которую человек ещё не отпустил: в документе её нет.
    Attempt,
    /// Пробу монтажа без найденных пауз: её время короче, а сам документ прежний.
    WithoutGaps,
}

/// Нарисованный кадр.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnFrame {
    /// Номер в журнале. `None` — журнал кадра не знает.
    pub frame: Option<FrameId>,
    /// Версия документа, ради которой кадр заказали. `None` — с тех пор монтаж сменился столько раз, что её уже не помнят.
    pub ordered_for: Option<(Revision, Shows)>,
    pub at: Time,
    pub size: PixelSize,
    /// Облегчён: по лёгким копиям или по готовым кадрам мельче экрана.
    pub is_rough: bool,
    /// Клипы, которые не нарисовались.
    pub failed: Vec<ClipId>,
}

/// Что с картинкой, словами самого окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScreenStatus {
    /// Показывать нечего.
    NoFrame,
    /// Первый кадр ещё не готов.
    Loading,
    /// Плейхед ведут, и кадр нового места ещё не готов.
    Seeking,
    /// Виден прежний кадр, а нужен уже другой.
    Stale,
    /// Показ стоит: ждёт картинку или звук.
    Buffering,
    /// Виден нужный кадр.
    Ready,
    /// Кадр виден, но часть клипов не нарисовалась.
    Failed,
    /// Файла нет на месте.
    Offline,
}

/// Чего ждёт само окно. Остальное видно по кадру.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAwaits {
    /// Кадра этой версии и этого мига.
    Frame,
    /// Картинки или звука, чтобы продолжить показ.
    Playback,
    /// Пробы незнакомого эффекта: до её итога эффекта в кадре нет.
    EffectTrial,
    /// Пути камеры без дрожи у какого-то клипа.
    SteadyPath,
}

impl WindowAwaits {
    const fn name(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Playback => "playback",
            Self::EffectTrial => "effect_trial",
            Self::SteadyPath => "steady_path",
        }
    }
}

/// Снимок того, что видно и слышно.
#[derive(Clone)]
pub struct ScreenTold {
    pub place: Place,
    pub status: ScreenStatus,
    /// Версия документа, которую видит окно, что вместо неё показано и где плейхед.
    pub accepted: (Revision, Shows, Time),
    /// Последний кадр, который отдал проигрыватель.
    pub drawn: Option<DrawnFrame>,
    /// Кадр, который ушёл в показ вместе с окном, и когда.
    pub on_screen: Option<(DrawnFrame, Instant)>,
    /// Кадр на экране нарисован по последнему монтажу и для нынешнего мига.
    pub is_current: bool,
    pub awaits: Vec<WindowAwaits>,
    /// Монтаж, по которому рисуют, и размер кадра проекта.
    pub montage: Option<(Arc<Timeline>, PixelSize)>,
    pub is_playing: bool,
    pub levels: ShownLevels,
    /// Последнее сообщение внизу окна и подробность к нему.
    pub notice: Option<Notice>,
}

/// Пик левого и правого каналов: 1 — предел цифрового звука.
type StereoPeaks = [f32; 2];

/// Уровни, какими их рисуют индикаторы.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownLevels {
    pub output: StereoPeaks,
    /// На сколько децибел предел убавил самое громкое место.
    pub reduction_db: f32,
    /// Громкость на слух, LUFS: за три секунды и с начала игры.
    pub short_term: Option<f64>,
    pub integrated: Option<f64>,
    /// Дорожки, о которых есть что сказать.
    pub tracks: Vec<(TrackId, StereoPeaks)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub detail: Option<String>,
}

/// Стол, на который окно кладёт этот снимок.
#[derive(Default)]
pub struct ScreenDesk(Mutex<Option<Arc<ScreenTold>>>);

impl ScreenDesk {
    pub fn tell(&self, told: ScreenTold) {
        let told = Some(Arc::new(told));
        let mut place = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let former = std::mem::replace(&mut *place, told);
        // С прежним снимком может уйти целый монтаж: освобождают его уже без замка.
        drop(place);
        drop(former);
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.told().is_err()
    }

    fn told(&self) -> Result<Arc<ScreenTold>, Refusal> {
        let told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let not_ready = || Refusal::new(RefusalCode::NotReady).because(reasons::WINDOW_NOT_READY);
        told.clone().ok_or_else(not_ready)
    }
}

#[derive(Serialize, JsonSchema)]
struct ShownTold {
    place: Place,
    status: ScreenStatus,
    /// Что окно приняло: эту версию оно видит, и этот миг просят показать.
    accepted: AcceptedTold,
    /// Последний посчитанный кадр. На экран он ещё мог не попасть.
    drawn: Option<FrameTold>,
    /// Кадр, который система показа приняла вместе с окном. Увидел ли его глаз, она не говорит: окно могли закрыть другим.
    on_screen: Option<OnScreenTold>,
    /// На экране то, что нужно: последний монтаж и нынешний миг. Правка, от которой картинка не меняется, нового кадра не просит, и версия
    /// кадра тогда меньше принятой.
    is_current: bool,
    /// Чем кадр на экране отличается от того, что ляжет в файл. Пусто — ничем.
    draft_because: Vec<DraftBecause>,
    /// Чего ждут: «frame», «playback», «effect_trial», «steady_path», «clean_voice», «improved_copy», «smooth_frame», «object_mask»,
    /// «cover», «physics». Докуда физика посчитана, говорит engine.physics.
    awaits: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct AcceptedTold {
    revision: Revision,
    shows: Shows,
    /// Где плейхед.
    at: String,
}

#[derive(Serialize, JsonSchema)]
struct FrameTold {
    /// Имя кадра в журнале: его судьбу и причину расскажут diagnostics.journal и diagnostics.explain.
    frame: Option<String>,
    /// Версия документа, ради которой кадр заказали.
    revision: Option<Revision>,
    shows: Option<Shows>,
    at: String,
    width: u32,
    height: u32,
}

#[derive(Serialize, JsonSchema)]
struct OnScreenTold {
    #[serde(flatten)]
    frame: FrameTold,
    /// Сколько он уже на экране.
    for_ms: u64,
    /// Клипы, которые не нарисовались.
    failed: Vec<String>,
}

/// Почему кадр черновой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DraftBecause {
    /// Нарисован по лёгким копиям или по готовым кадрам мельче экрана.
    LightCopies,
    /// Мельче кадра проекта: так просит качество просмотра.
    Smaller,
    /// Чего-то ещё ждут: оно названо в `awaits`.
    Waits,
    /// Часть клипов не нарисовалась.
    FailedClips,
    /// Это не документ, а проба.
    NotTheDocument,
}

impl FrameTold {
    fn of(frame: &DrawnFrame) -> Self {
        let (revision, shows) = frame.ordered_for.unzip();
        Self {
            frame: frame.frame.map(|frame| trace::Id::from(frame).to_string()),
            revision,
            shows,
            at: moment(frame.at),
            width: frame.size.width,
            height: frame.size.height,
        }
    }
}

impl ScreenTold {
    /// `missing` — чего не хватает кадру на экране, см. [`ScreenPort::awaited`].
    fn shown(&self, now: Instant, missing: Vec<String>) -> ShownTold {
        let (revision, shows, at) = self.accepted;
        let mut awaits: Vec<String> = self.awaits.iter().map(|own| own.name().into()).collect();
        let on_screen = self.on_screen.as_ref();
        // Путь камеры назвало само окно: по готовому монтажу его не видно.
        awaits.extend(missing);
        ShownTold {
            place: self.place.clone(),
            status: self.status,
            accepted: AcceptedTold {
                revision,
                shows,
                at: moment(at),
            },
            drawn: self.drawn.as_ref().map(FrameTold::of),
            on_screen: on_screen.map(|(frame, since)| OnScreenTold {
                frame: FrameTold::of(frame),
                for_ms: u64::try_from(now.saturating_duration_since(*since).as_millis())
                    .unwrap_or(u64::MAX),
                failed: frame.failed.iter().map(|clip| clip.name()).collect(),
            }),
            is_current: self.is_current,
            draft_because: on_screen
                .map(|(frame, _)| self.draft_because(frame, !awaits.is_empty()))
                .unwrap_or_default(),
            awaits,
        }
    }

    fn draft_because(&self, frame: &DrawnFrame, waits: bool) -> Vec<DraftBecause> {
        let project = self.montage.as_ref().map(|(_, project)| *project);
        let is_smaller = project.is_some_and(|own| frame.size.width < own.width);
        let is_document = frame
            .ordered_for
            .is_none_or(|(_, own)| own == Shows::Document);
        [
            (frame.is_rough, DraftBecause::LightCopies),
            (is_smaller, DraftBecause::Smaller),
            (waits, DraftBecause::Waits),
            (!frame.failed.is_empty(), DraftBecause::FailedClips),
            (!is_document, DraftBecause::NotTheDocument),
        ]
        .into_iter()
        .filter_map(|(is_so, why)| is_so.then_some(why))
        .collect()
    }

    fn notice(&self, content: Content) -> NoticeTold {
        let shown = self.notice.as_ref();
        let open = shown.filter(|_| content == Content::Shown);
        NoticeTold {
            is_shown: shown.is_some(),
            text: open.map(|own| own.text.clone()),
            detail: open.and_then(|own| own.detail.clone()),
        }
    }

    fn heard(&self) -> LevelsTold {
        let levels = &self.levels;
        LevelsTold {
            at: moment(self.accepted.2),
            is_playing: self.is_playing,
            peaks: levels.output,
            reduction_db: levels.reduction_db,
            short_term_lufs: levels.short_term,
            integrated_lufs: levels.integrated,
            tracks: levels
                .tracks
                .iter()
                .map(|(track, peaks)| TrackTold {
                    track: track.name(),
                    peaks: *peaks,
                })
                .collect(),
        }
    }
}

/// Сообщение внизу окна: чем кончилось последнее дело человека.
#[derive(Serialize, JsonSchema)]
struct NoticeTold {
    /// Висит ли оно сейчас. Прочитанное гаснет само.
    is_shown: bool,
    /// Слова, какими их видит человек. В них бывают имена файлов и клипов, поэтому без права на содержимое здесь пусто. Программе, которой
    /// нужен исход, лучше слушать события и читать отказы: у них есть постоянные имена.
    text: Option<String>,
    detail: Option<String>,
}

/// То, что рисуют индикаторы под просмотром и в микшере.
#[derive(Serialize, JsonSchema)]
struct LevelsTold {
    /// Где плейхед.
    at: String,
    /// Пока показ стоит, уровни спадают до нуля.
    is_playing: bool,
    /// Пик левого и правого каналов на выходе: 1 — предел цифрового звука.
    peaks: StereoPeaks,
    /// На сколько децибел предел убавил самое громкое место.
    reduction_db: f32,
    /// Громкость на слух за последние три секунды.
    short_term_lufs: Option<f64>,
    /// Громкость на слух с начала игры.
    integrated_lufs: Option<f64>,
    /// Дорожки, у которых есть звук.
    tracks: Vec<TrackTold>,
}

#[derive(Serialize, JsonSchema)]
struct TrackTold {
    track: String,
    peaks: StereoPeaks,
}

/// Чаще этого кадр на экране не перепроверяют: чтобы узнать, чего ему не хватает, обходят его слои и заглядывают на диск, а спрашивают о
/// показе и по многу раз за кадр. Не настройка: готовое копится секундами, и на ответе эта доля секунды не видна.
const LOOKS_EVERY: Duration = Duration::from_millis(250);

/// Чего не хватало кадру, когда его проверяли последний раз.
struct Awaited {
    /// Монтаж уже могли закрыть: держать его ради ответа незачем.
    montage: Weak<Timeline>,
    at: Time,
    looked: Instant,
    names: Vec<String>,
}

/// Порт живого окна.
pub struct ScreenPort {
    desk: Arc<ScreenDesk>,
    awaited: Mutex<Option<Awaited>>,
}

impl ScreenPort {
    pub fn new(desk: Arc<ScreenDesk>) -> Self {
        Self {
            desk,
            awaited: Mutex::default(),
        }
    }

    /// Чего ждёт кадр на экране, кроме названного самим окном.
    fn awaited(&self, told: &ScreenTold, now: Instant) -> Vec<String> {
        let (Some((montage, _)), Some((frame, _))) = (&told.montage, &told.on_screen) else {
            return Vec::new();
        };
        let known = || self.awaited.lock().unwrap_or_else(PoisonError::into_inner);
        let is_fresh = |own: &&Awaited| {
            let is_same = own.montage.as_ptr() == Arc::as_ptr(montage) && own.at == frame.at;
            is_same && now.saturating_duration_since(own.looked) < LOOKS_EVERY
        };
        if let Some(own) = known().as_ref().filter(is_fresh) {
            return own.names.clone();
        }
        // Замка здесь уже нет: соседняя программа взгляда на диск не ждёт.
        let names = awaited_by(montage, frame.at);
        *known() = Some(Awaited {
            montage: Arc::downgrade(montage),
            at: frame.at,
            looked: now,
            names: names.clone(),
        });
        names
    }
}

impl Readings for ScreenPort {
    fn list(&self) -> Vec<Capability> {
        described()
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.desk.told().map(drop)
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        parsed::<NoInput>(asked.input)?;
        let told = self.desk.told()?;
        let items = match asked.query {
            LEVELS => serde_json::to_value(told.heard()),
            NOTICE => serde_json::to_value(told.notice(asked.content)),
            _ => {
                let now = Instant::now();
                serde_json::to_value(told.shown(now, self.awaited(&told, now)))
            }
        };
        Ok(Reading {
            items: items.map_err(|_| Refusal::new(RefusalCode::Failed))?,
            next: None,
        })
    }
}

/// Программа без окна: экрана и колонок у неё нет.
pub struct NoScreen;

impl Readings for NoScreen {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn why_absent(&self, query: &str) -> Option<Refusal> {
        [SHOWN, LEVELS, NOTICE].contains(&query).then(absent)
    }

    fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Err(absent())
    }
}

fn described() -> Vec<Capability> {
    vec![
        reading(
            SHOWN,
            "Что сейчас на экране: порознь — что окно приняло, какой кадр посчитан и какой показан, той ли он версии и того ли мига, чем \
             отличается от файла и чего ждут. Окна чтение не будит.",
            output_schema::<ShownTold>(),
            Right::ReadProject,
        ),
        reading(
            LEVELS,
            "Измерители громкости, какими их видит человек: пики на выходе и у дорожек, громкость на слух и работа предела. Отрезок \
             монтажа целиком измеряет sound.measure.",
            output_schema::<LevelsTold>(),
            Right::ReadSound,
        ),
        reading(
            NOTICE,
            "Сообщение, которое человек видит внизу окна.",
            output_schema::<NoticeTold>(),
            Right::ReadProject,
        ),
    ]
}

fn reading(id: &str, summary: &str, output: Value, right: Right) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Query,
        summary: summary.to_owned(),
        input: input_schema::<NoInput>(),
        output,
        rights: vec![right],
        // Окно у программы одно, и к одной ветке его не привязать.
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: vec![reasons::WINDOW_NOT_READY.to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::{
        test_support::timeline as timeline_of, time::MediaTime, timeline::Reckoning,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// У службы экрана нет: в списке этих имён нет, а на прямой вопрос отвечают причиной.
    #[test]
    fn a_service_has_no_screen() {
        assert!(NoScreen.list().is_empty());
        let reason = |query: &str| NoScreen.why_absent(query)?.reason.map(String::from);
        for own in described() {
            assert_eq!(reason(&own.id).as_deref(), Some(reasons::WINDOW_ABSENT));
        }
        assert_eq!(reason("preview.nothing"), None);
    }

    /// Считает, сколько раз кадр проверяли.
    #[derive(Debug, Default)]
    struct Looks(AtomicUsize);

    impl Reckoning for Looks {
        fn is_done_until(&self, _: MediaTime) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            false
        }
    }

    /// Программа спрашивает о показе сто раз подряд, а кадр ради неё проверяют однажды. Сменился монтаж — проверяют сразу: старый ответ не о нём.
    #[test]
    fn a_question_asked_again_does_not_look_at_the_frame_again() {
        let port = ScreenPort::new(Arc::default());
        let looks = Arc::new(Looks::default());
        let count = || looks.0.load(Ordering::Relaxed);
        let montage = || {
            Arc::new(Timeline {
                reckoning: Some(looks.clone()),
                ..timeline_of(Vec::new())
            })
        };
        let now = Instant::now();
        let ask = |montage: &Arc<Timeline>, now: Instant| {
            let size = PixelSize {
                width: 2,
                height: 2,
            };
            let frame = DrawnFrame {
                frame: None,
                ordered_for: None,
                at: Time::ZERO,
                size,
                is_rough: false,
                failed: Vec::new(),
            };
            let told = ScreenTold {
                place: Place::root(protocol::VariantId::MAIN),
                status: ScreenStatus::Ready,
                accepted: (Revision(1), Shows::Document, Time::ZERO),
                drawn: Some(frame.clone()),
                on_screen: Some((frame, now)),
                is_current: true,
                awaits: Vec::new(),
                montage: Some((Arc::clone(montage), size)),
                is_playing: false,
                levels: ShownLevels::default(),
                notice: None,
            };
            port.awaited(&told, now)
        };
        let first = montage();
        for _ in 0..100 {
            assert_eq!(ask(&first, now), ["physics"]);
        }
        assert_eq!(count(), 1);
        ask(&first, now + LOOKS_EVERY);
        assert_eq!(count(), 2, "ответ состарился");
        ask(&montage(), now + LOOKS_EVERY);
        assert_eq!(count(), 3, "монтаж другой");
    }

    /// Пока окно не нарисовало ни одного кадра, рассказывать нечего, и это названо.
    #[test]
    fn a_window_that_has_shown_nothing_is_not_ready() {
        let port = ScreenPort::new(Arc::default());
        let refusal = port.ready(SHOWN).unwrap_err();
        assert_eq!(refusal.code, RefusalCode::NotReady);
        assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_NOT_READY));
    }
}
