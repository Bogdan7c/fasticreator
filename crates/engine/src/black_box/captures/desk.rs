//! Кого снимают, что держат наготове и что пора прочесть. Ни потоков, ни видеокарты здесь нет: только решения.
//!
//! *Съёмка* — это кадры вокруг одного происшествия. Кадры до него есть, лишь пока захват держат наготове: их снимки лежат на
//! видеокарте, и процессор за ними не ходит, пока не понадобятся.
//!
//! Кадры бывают двух родов: те, что видит человек, и те, что программа рисует клиентам. Съёмка берёт одни или другие, а не всё
//! подряд ([`Whose`]). Экран к тому же бывает неподвижен ([`Screen`]): следующего кадра на нём не будет, и ждать его незачем.
use super::{
    Refusal,
    describe::{point_of, snap_of},
    front::Seen,
    journal,
    lane::{Errand, Lane},
    tape::{Hearing, Made, Tape, TapeOrder},
};
use media_engine::snaps::{FrameSnaps, SnapOrder, SnapRefusal, SnapRoom, SoundTape};
use protocol::{ClientId, VariantId};
use recorder::{CapturePoint, Captures as Settings, Fired, FragmentId};
use std::{
    collections::{BTreeSet, VecDeque},
    num::NonZeroU32,
    sync::Arc,
    time::Duration,
};
use trace::{FrameTrace, Moment};

/// Сколько кадров с запасом держат сверх обещанных: о беде узнают чуть позже, чем она случилась, и за это время успевают
/// показать ещё несколько. Не настройка: столько нужно, чтобы «кадры до» были до беды, а не после.
const NOTICE_DELAY: Duration = Duration::from_millis(400);

/// Для скольких кадров держат свободное место, вытесняя старые: один плеер уже рисует, второй закажет, как только заберут
/// показанный. Не настройка: меньше — и следующему кадру отказали бы, хотя есть чем пожертвовать.
const COMING_FRAMES: u64 = 2;

/// Чьи кадры нужны съёмке.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    /// Те, что видит человек. У программы без окна — все, которые она рисует клиентам: других у неё нет.
    #[default]
    OnScreen,
    /// Те, которые просит этот клиент.
    Client(ClientId),
}

/// Чего хотят от съёмки. Не названное — как в настройках, а больше, чем в них, не бывает.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureWish {
    pub whose: Whose,
    pub points: Option<BTreeSet<CapturePoint>>,
    /// Только этот клип.
    pub clip: Option<u64>,
    pub before_frames: Option<u32>,
    pub after_frames: Option<u32>,
    pub longest_side: Option<u32>,
}

/// Что делается на экране окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Идёт игра: следующий кадр придёт сам.
    Moves,
    /// Пауза: кадр один, новый нарисуют, только если попросить, а звука нет.
    Stands,
    /// Показывать нечего: монтаж пуст.
    Blank,
}

/// Кто попросил кадр и о какой ветке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameClient {
    pub client: ClientId,
    pub variant: VariantId,
}

/// Кому показали кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Viewer {
    Window,
    Client(FrameClient),
}

/// Что окно показало в этот раз.
#[derive(Clone, Debug)]
pub enum Shows {
    /// На экране прежний кадр.
    TheSame,
    /// Новый. Снимки у него есть, если их заказали до того, как он нарисован.
    New(Option<Arc<FrameSnaps>>),
}

/// Кадр, который показали, вместе с его снимками.
#[derive(Clone)]
pub(super) struct Shown {
    pub snaps: Arc<FrameSnaps>,
    pub at: Moment,
    pub viewer: Viewer,
}

/// Ради кого и что из кадра взять.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wanted {
    pub fragment: FragmentId,
    points: BTreeSet<CapturePoint>,
    clip: Option<u64>,
}

impl Wanted {
    pub fn takes(&self, point: CapturePoint, clip: &[u64]) -> bool {
        let is_own = self.clip.is_none_or(|own| clip.contains(&own));
        self.points.contains(&point) && (is_own || point == CapturePoint::Frame)
    }

    /// Есть ли в кадре то, ради чего снимают. Кадр, где названного клипа не видно, съёмке ничего не даёт.
    fn is_met_by(&self, snaps: &FrameSnaps) -> bool {
        let Some(clip) = self.clip else {
            return true;
        };
        let is_of_clip =
            |point: &CapturePoint| !matches!(point, CapturePoint::Frame | CapturePoint::Sound);
        !self.points.iter().any(is_of_clip)
            || !snaps.refused.is_empty()
            || snaps.pieces.iter().any(|piece| piece.clip.contains(&clip))
    }
}

struct Shot {
    wanted: Wanted,
    whose: Whose,
    fired: Moment,
    frames_left: u32,
    longest_side: u32,
    sound: Hearing,
    /// Дольше кадров не ждут.
    until: Moment,
    /// Снят ли кадр, который сейчас на экране.
    has_the_screen: bool,
    /// Просили ли уже нарисовать стоящий кадр заново.
    is_screen_asked: bool,
}

impl Shot {
    fn takes_from(&self, viewer: Viewer, has_window: bool) -> bool {
        match (self.whose, viewer) {
            (Whose::OnScreen, Viewer::Window) => true,
            (Whose::OnScreen, Viewer::Client(_)) => !has_window,
            (Whose::Client(own), Viewer::Client(asked)) => own == asked.client,
            (Whose::Client(_), Viewer::Window) => false,
        }
    }

    /// Новых кадров и звука не будет: хватит того, что есть.
    fn finish(&mut self, now: Moment) {
        self.frames_left = 0;
        self.sound.finish(now);
    }
}

/// Что стало лишним: снимки на видеокарте и мегабайты звука. Освобождают это без замка.
#[derive(Default)]
pub(super) struct Spent {
    frames: Vec<Shown>,
    errands: VecDeque<Errand>,
    tapes: Vec<Arc<SoundTape>>,
}

impl Spent {
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty() && self.errands.is_empty() && self.tapes.is_empty()
    }

    /// Сколько видеопамяти вернётся, когда лишние кадры отпустят. Тот, который держит кто-то ещё, места не вернёт.
    fn frame_bytes(&self) -> u64 {
        let last = |shown: &&Shown| Arc::strong_count(&shown.snaps) == 1;
        let frames = self.frames.iter().filter(last);
        frames.map(|shown| shown.snaps.bytes()).sum()
    }
}

pub(super) struct Desk {
    settings: Settings,
    /// Место под всё снятое и ещё не прочитанное, где бы оно ни лежало.
    room: Arc<SnapRoom>,
    /// Что на экране. `None` — у программы нет окна.
    window: Option<Screen>,
    /// Снят ли кадр, который сейчас на экране.
    is_screen_taken: bool,
    /// Заказ для кадров окна.
    order: Option<Arc<SnapOrder>>,
    /// Который раз просят нарисовать стоящий кадр заново.
    turn: u64,
    ready: VecDeque<Shown>,
    shots: Vec<Shot>,
    tape: Tape,
    spent: Spent,
    pub errands: VecDeque<Errand>,
    /// Взятые снимки ещё читают: они занимают место.
    pub is_reading: bool,
    /// Сколько снимков не получилось и почему последний.
    pub refused: u64,
    pub last_refusal: Option<Refusal>,
}

impl Desk {
    pub fn new(settings: Settings) -> Self {
        let mut desk = Self {
            settings: settings.clone(),
            room: SnapRoom::of(settings.memory_bytes),
            window: None,
            is_screen_taken: false,
            order: None,
            turn: 0,
            ready: VecDeque::new(),
            shots: Vec::new(),
            tape: Tape::Idle,
            spent: Spent::default(),
            errands: VecDeque::new(),
            is_reading: false,
            refused: 0,
            last_refusal: None,
        };
        desk.apply(settings);
        desk
    }

    pub fn apply(&mut self, settings: Settings) {
        self.settings = settings;
        self.room.allow(self.settings.memory_bytes);
        self.tape.try_again();
        if !self.settings.enabled {
            self.spent.frames.extend(self.ready.drain(..));
        }
        self.renew();
    }

    /// Что окно показало, пока столу до этого не было дела. Появилось окно — и кадры на экране теперь его, а не клиентов.
    pub fn look_at(&mut self, seen: Option<Seen>) {
        let had_window = self.has_window();
        self.window = seen.map(|seen| seen.screen);
        self.is_screen_taken = seen.is_some_and(|seen| seen.is_taken);
        if self.has_window() != had_window {
            self.renew();
        }
    }

    /// Нужно ли столу знать о каждом кадре окна: без этого не обойтись, лишь пока снимают или держат наготове.
    pub fn awaits_the_window(&self) -> bool {
        self.settings.enabled || !self.shots.is_empty()
    }

    pub fn take_spent(&mut self) -> Spent {
        std::mem::take(&mut self.spent)
    }

    pub const fn has_window(&self) -> bool {
        self.window.is_some()
    }

    /// Что снимать в следующем кадре окна и в звуке. `None` — ничего.
    pub fn order(&self) -> Option<Arc<SnapOrder>> {
        self.order.clone()
    }

    /// Что снимать в кадре, который попросил клиент.
    pub fn order_for(&self, asked: FrameClient) -> Option<Arc<SnapOrder>> {
        let (_, order) = self.compose(Viewer::Client(asked))?;
        order.takes_still().then(|| Arc::new(order))
    }

    /// Снимать ли при такой беде самому.
    pub fn answers(&self, fired: Fired) -> bool {
        self.settings.on_trouble.contains(&fired.kind)
    }

    pub fn is_ready(&self) -> bool {
        self.settings.enabled
    }

    pub fn shots(&self) -> usize {
        self.shots.len()
    }

    /// Сколько кадров держат наготове и сколько видеопамяти занимают все снимки, которые ещё не прочитаны, где бы они ни были.
    pub fn waiting(&self) -> (usize, u64) {
        let read = self.errands.iter().filter_map(|errand| match errand {
            Errand::Sound { tape, .. } => Some(tape),
            _ => None,
        });
        let mut tapes: Vec<_> = self.tape.here().into_iter().chain(read).collect();
        tapes.dedup_by(|one, other| Arc::ptr_eq(one, other));
        let tapes: u64 = tapes.into_iter().map(|tape| tape.bytes()).sum();
        (self.ready.len(), self.room.used().saturating_sub(tapes))
    }

    /// Начинает съёмку ради фрагмента. Второй раз ради него же — ничего не меняет.
    pub fn begin(&mut self, fragment: FragmentId, fired: Moment, now: Moment, wish: &CaptureWish) {
        let mut shots = self.shots.iter();
        if shots.any(|shot| shot.wanted.fragment == fragment) {
            return;
        }
        let mut shot = self.shot_of(fragment, (fired, now), wish);
        let has_window = self.has_window();
        let own = |shown: &&Shown| shot.takes_from(shown.viewer, has_window);
        let earlier: Vec<Shown> = self.ready.iter().filter(own).cloned().collect();
        let (before_it, after_it): (Vec<_>, Vec<_>) =
            earlier.into_iter().partition(|shown| shown.at <= fired);
        // Стоящий кадр держат наготове последним. Он и есть тот, ради которого снимают, сколько бы кадров «до» ни просили.
        let stands = self.window == Some(Screen::Stands) && shot.whose == Whose::OnScreen;
        shot.has_the_screen = stands && self.is_screen_taken && !self.ready.is_empty();
        let most = |wanted: Option<u32>, own: u32| wanted.map_or(own, |wanted| wanted.min(own));
        let before = most(wish.before_frames, self.settings.before_frames) as usize;
        let before = before.max(shot.has_the_screen.into());
        let skipped = before_it.len().saturating_sub(before);
        for shown in before_it.into_iter().skip(skipped) {
            let of = vec![shot.wanted.clone()];
            self.errands.push_back(Errand::Frame { shown, of });
        }
        // Пока о беде узнавали, успели показать ещё кадры: это уже «после».
        for shown in after_it {
            if shot.frames_left > 0 {
                shot.frames_left -= 1;
                let of = vec![shot.wanted.clone()];
                self.errands.push_back(Errand::Frame { shown, of });
            }
        }
        self.shots.push(shot);
        self.renew();
        self.see_the_screen(now);
        self.settle(now);
    }

    fn shot_of(
        &self,
        fragment: FragmentId,
        (fired, now): (Moment, Moment),
        wish: &CaptureWish,
    ) -> Shot {
        let settings = &self.settings;
        let points = wish.points.as_ref();
        let points = points.map_or_else(
            || settings.points.clone(),
            |wanted| wanted.intersection(&settings.points).copied().collect(),
        );
        let no_more = |wanted: Option<u32>, most: u32| wanted.map_or(most, |own| own.min(most));
        let wanted = Wanted {
            fragment,
            points,
            clip: wish.clip,
        };
        // Звучит только окно: у кадра, который попросил клиент, звука нет.
        let has_sound = self.has_window()
            && wish.whose == Whose::OnScreen
            && wanted.points.contains(&CapturePoint::Sound);
        let has_pictures = wanted.points.iter().any(|point| snap_of(*point).is_some());
        Shot {
            whose: wish.whose,
            fired,
            frames_left: if has_pictures {
                no_more(wish.after_frames, settings.after_frames)
            } else {
                0
            },
            longest_side: no_more(wish.longest_side, settings.longest_side),
            sound: if has_sound {
                Hearing::Until(fired + settings.sound_after)
            } else {
                Hearing::Unwanted
            },
            until: now + settings.wait.max(settings.sound_after),
            has_the_screen: false,
            is_screen_asked: false,
            wanted,
        }
    }

    pub fn refuse(&mut self, point: CapturePoint, why: Refusal, frame: FrameTrace) {
        self.refused += 1;
        self.last_refusal = Some(why);
        journal::refused(point, why, frame);
    }

    /// Что окно показало и чего от него ждать дальше.
    pub fn window_shows(&mut self, shows: Shows, screen: Screen, now: Moment) {
        self.window = Some(screen);
        if let Shows::New(snaps) = shows {
            self.is_screen_taken = snaps.is_some();
            for shot in &mut self.shots {
                shot.has_the_screen = false;
            }
            if let Some(snaps) = snaps {
                let viewer = Viewer::Window;
                self.take(Shown {
                    snaps,
                    at: now,
                    viewer,
                });
            }
        }
        self.see_the_screen(now);
        self.settle(now);
    }

    /// Клиенту отдали кадр, который он просил.
    pub fn client_got(&mut self, snaps: Arc<FrameSnaps>, asked: FrameClient, now: Moment) {
        let viewer = Viewer::Client(asked);
        self.take(Shown {
            snaps,
            at: now,
            viewer,
        });
        self.settle(now);
    }

    /// Кадр показан. Он нужен открытым съёмкам, а если захват наготове — ещё и будущим.
    fn take(&mut self, shown: Shown) {
        for (point, why) in &shown.snaps.refused {
            // Места нет оттого, что прежние кадры ещё не прочитаны: дело не в пределе, а в скорости.
            let is_unread = self.is_reading || !self.errands.is_empty();
            let why = if *why == SnapRefusal::NoRoom && is_unread {
                Refusal::Behind
            } else {
                (*why).into()
            };
            self.refuse(point_of(*point), why, shown.snaps.frame);
        }
        let has_window = self.has_window();
        let is_on_screen = shown.viewer == Viewer::Window;
        // Стоящий кадр один: снимают и тот, где нужного клипа не видно, а не ждут другого.
        let is_the_only_one = is_on_screen && self.window == Some(Screen::Stands);
        let mut of = Vec::new();
        for shot in &mut self.shots {
            let is_useful = is_the_only_one || shot.wanted.is_met_by(&shown.snaps);
            if shot.frames_left > 0 && is_useful && shot.takes_from(shown.viewer, has_window) {
                shot.frames_left -= 1;
                shot.has_the_screen = is_on_screen;
                of.push(shot.wanted.clone());
            }
        }
        if !of.is_empty() {
            let shown = shown.clone();
            self.errands.push_back(Errand::Frame { shown, of });
        }
        if self.settings.enabled && (is_on_screen || !has_window) {
            self.ready.push_back(shown);
            self.drop_old();
        } else {
            self.spent.frames.push(shown);
        }
    }

    /// Экран стоит: следующего кадра и звука на нём не будет, пока не попросят. Съёмке, у которой нынешний кадр уже есть, ждать
    /// больше нечего, а для остальных его один раз просят нарисовать заново.
    fn see_the_screen(&mut self, now: Moment) {
        let is_blank = match self.window {
            Some(Screen::Stands) => false,
            Some(Screen::Blank) => true,
            Some(Screen::Moves) | None => return,
        };
        let on_screen = |shot: &&mut Shot| shot.whose == Whose::OnScreen;
        let mut is_drawing_needed = false;
        for shot in self.shots.iter_mut().filter(on_screen) {
            if is_blank || shot.frames_left == 0 || shot.has_the_screen {
                shot.finish(now);
            } else if !shot.is_screen_asked {
                shot.is_screen_asked = true;
                is_drawing_needed = true;
            }
        }
        if is_drawing_needed {
            self.turn += 1;
            self.renew();
        }
    }

    /// Оставляет обещанные кадры и те, что показали, пока о беде могли ещё не знать, и освобождает место следующим.
    fn drop_old(&mut self) {
        let before = self.settings.before_frames as usize;
        let Some((now, newest)) = self.ready.back().map(|own| (own.at, own.snaps.bytes())) else {
            return;
        };
        loop {
            let recent = self.ready.iter().rev();
            let is_recent = |shown: &&Shown| shown.at + NOTICE_DELAY > now;
            let fresh = recent.take_while(is_recent).count();
            let left = self.room.left() + self.spent.frame_bytes();
            let is_crowded = left < COMING_FRAMES * newest;
            let is_spare = self.ready.len() > before + fresh;
            // Кадр, который только что показали, держат, даже если места мало: иначе не осталось бы ни одного.
            if !(is_spare || is_crowded && self.ready.len() > 1) {
                return;
            }
            self.spent.frames.extend(self.ready.pop_front());
        }
    }

    /// Забирает звук, срок которого настал, и заканчивает съёмки, которым больше нечего ждать.
    pub fn settle(&mut self, now: Moment) {
        for shot in &mut self.shots {
            if now >= shot.until {
                shot.finish(now);
            }
            if shot.sound.is_due(now)
                && let Some(tape) = self.tape.here()
            {
                self.errands.push_back(Errand::Sound {
                    tape: Arc::clone(tape),
                    of: shot.wanted.fragment,
                    fired: shot.fired,
                });
            }
        }
        let is_over = |shot: &mut Shot| shot.frames_left == 0 && shot.sound.deadline().is_none();
        if self.shots.extract_if(.., is_over).count() > 0 {
            self.renew();
        }
    }

    /// Поток съёмки упал: начатое им бросают. Продолжать с того же места нельзя, он упал бы снова. Чужого это не касается.
    pub fn abandon(&mut self, lane: Lane, now: Moment) {
        for shot in &mut self.shots {
            match lane {
                Lane::Frames => shot.frames_left = 0,
                Lane::Sound => shot.sound = Hearing::Taken,
            }
        }
        while let Some(own) = self.next_errand(lane) {
            self.spent.errands.push_back(own);
        }
        let point = match lane {
            Lane::Frames => {
                self.is_reading = false;
                CapturePoint::Frame
            }
            Lane::Sound => CapturePoint::Sound,
        };
        self.refuse(point, Refusal::Crashed, FrameTrace::UNKNOWN);
        self.settle(now);
        self.renew();
    }

    /// Что потоку прочесть сейчас.
    pub fn next_errand(&mut self, lane: Lane) -> Option<Errand> {
        let mut errands = self.errands.iter();
        let place = errands.position(|errand| errand.lane() == lane)?;
        self.errands.remove(place)
    }

    /// Есть ли дело потоку съёмки: прочесть снятое или дождаться срока.
    pub fn has_work(&self, lane: Lane) -> bool {
        self.errands.iter().any(|errand| errand.lane() == lane)
            || self.next_deadline(lane).is_some()
    }

    /// Когда потоку заглянуть снова, даже если за это время ничего не снимут.
    pub fn next_deadline(&self, lane: Lane) -> Option<Moment> {
        let shots = self.shots.iter();
        let ends = shots.filter_map(|shot| match lane {
            Lane::Frames => (shot.frames_left > 0).then_some(shot.until),
            Lane::Sound => shot.sound.deadline(),
        });
        ends.min()
    }

    /// Собирает заказ окна заново. Прежний остаётся тем же самым, если ничего не изменилось: новый велел бы перерисовать кадр.
    fn renew(&mut self) {
        let composed = self.window.and_then(|_| self.compose(Viewer::Window));
        let has_sound = composed
            .as_ref()
            .is_some_and(|(points, _)| points.contains(&CapturePoint::Sound));
        let left = self.tape.keep(has_sound);
        self.spent.tapes.extend(left);
        // Ленту ещё заводят. Заказ без неё, а следом за ним и с ней, велел бы перерисовать стоящий кадр дважды.
        if self.tape.is_coming() {
            return;
        }
        let order = composed.map(|(_, order)| SnapOrder {
            sound: self.tape.here().cloned(),
            ..order
        });
        let order = order.filter(|order| order.takes_still() || order.sound.is_some());
        if self.order.as_deref() != order.as_ref() {
            self.order = order.map(Arc::new);
        }
    }

    /// Ленты не хватает или она коротка: что с этим сделать. Отвечает один раз, потому что сделает это тот, кто спросил. Это мегабайты, и под
    /// замком стола их не выделяют.
    pub fn tape_to_make(&mut self) -> Option<TapeOrder> {
        let settings = &self.settings;
        let length = settings.sound_before + settings.sound_after + NOTICE_DELAY;
        let wanted = self.tape.order(length, &self.room)?;
        self.make_room(wanted.bytes());
        Some(wanted)
    }

    /// Отпускает кадры, которые держат наготове, если без них столько поместится: они наберутся снова, а ленту второй раз не попросят.
    fn make_room(&mut self, needed: u64) {
        let bytes = |shown: &Shown| shown.snaps.bytes();
        let mut left = self.room.left() + self.spent.frame_bytes();
        // Кадр, который только что показали, держат всегда.
        let spare: u64 = self.ready.iter().rev().skip(1).map(bytes).sum();
        if left + spare < needed {
            return;
        }
        while left < needed
            && let Some(shown) = self.ready.pop_front()
        {
            left += bytes(&shown);
            self.spent.frames.push(shown);
        }
    }

    /// За лентой сходили. Места не нашлось — об этом говорят один раз, а снимают дальше без звука или на прежнюю.
    pub fn give_tape(&mut self, made: Made) {
        let arrived = self.tape.arrive(made);
        self.spent.tapes.extend(arrived.left);
        if arrived.is_refused {
            self.refuse(CapturePoint::Sound, Refusal::NoRoom, FrameTrace::UNKNOWN);
        }
        self.renew();
    }

    /// Всё, чего хотят от кадров для такого зрителя, и сам заказ, пока без ленты звука. `None` — ничего.
    fn compose(&self, viewer: Viewer) -> Option<(BTreeSet<CapturePoint>, SnapOrder)> {
        let settings = &self.settings;
        let mut points = BTreeSet::new();
        let mut sides = Vec::new();
        let mut clips = Vec::new();
        if settings.enabled && (viewer == Viewer::Window || !self.has_window()) {
            points.extend(settings.points.iter().copied());
            sides.push(settings.longest_side);
            clips.push(None);
        }
        let has_window = self.has_window();
        let own = |shot: &&Shot| shot.takes_from(viewer, has_window);
        for shot in self.shots.iter().filter(own) {
            // Съёмка, которой кадров хватило, ждёт одного звука. А лента остаётся в заказе, пока съёмка идёт: заказ без неё был бы уже
            // другим, и на паузе ради него перерисовали бы кадр.
            let is_waiting = |point: &&CapturePoint| match point {
                CapturePoint::Sound => !matches!(shot.sound, Hearing::Unwanted),
                _ => shot.frames_left > 0,
            };
            points.extend(shot.wanted.points.iter().filter(is_waiting).copied());
            sides.push(shot.longest_side);
            clips.push(shot.wanted.clip);
        }
        let snaps: BTreeSet<_> = points.iter().filter_map(|point| snap_of(*point)).collect();
        let order = SnapOrder {
            points: snaps,
            clip: match clips.as_slice() {
                [first, rest @ ..] if rest.iter().all(|own| own == first) => *first,
                _ => None,
            },
            longest_side: at_least_one(sides.iter().copied().max().unwrap_or(1)),
            most_numbers: settings.numbers_bytes,
            room: Arc::clone(&self.room),
            every: at_least_one(settings.every_frame),
            turn: self.turn,
            sound: None,
        };
        (!points.is_empty()).then_some((points, order))
    }

    /// Звук вокруг события: от `sound_before` до него и до `sound_after` после.
    pub fn sound_window(&self) -> (Duration, Duration) {
        (self.settings.sound_before, self.settings.sound_after)
    }
}

fn at_least_one(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap_or(NonZeroU32::MIN)
}
