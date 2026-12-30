//! Кого снимают, что держат наготове и что пора прочесть. Ни потоков, ни видеокарты здесь нет: только решения.
//!
//! *Съёмка* — это кадры вокруг одного происшествия. Кадры до него есть, лишь пока захват держат наготове: их снимки лежат на
//! видеокарте, и процессор за ними не ходит, пока не понадобятся.
use super::{
    Refusal,
    describe::{point_of, snap_of},
    journal,
};
use media_engine::snaps::{FrameSnaps, HeardSound, SnapOrder, SoundTape};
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

/// Звук ленты считают по этой частоте и числу каналов: настоящие узнают, только когда карта открыта.
const SOUND_RATE: f64 = 96_000.0;
const SOUND_CHANNELS: f64 = 2.0;

/// Чего хотят от съёмки. Не названное — как в настройках, а больше, чем в них, не бывает.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureWish {
    pub points: Option<BTreeSet<CapturePoint>>,
    /// Только этот клип.
    pub clip: Option<u64>,
    pub before_frames: Option<u32>,
    pub after_frames: Option<u32>,
    pub longest_side: Option<u32>,
}

/// Кадр, который показали, вместе с его снимками.
#[derive(Clone)]
pub(super) struct Shown {
    pub snaps: Arc<FrameSnaps>,
    pub at: Moment,
}

/// Что осталось сделать потоку съёмки.
pub(super) enum Errand {
    Frame {
        shown: Shown,
        of: Vec<Wanted>,
    },
    Sound {
        heard: HeardSound,
        of: FragmentId,
        taken: Moment,
    },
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
}

struct Shot {
    wanted: Wanted,
    fired: Moment,
    frames_left: u32,
    longest_side: u32,
    /// Раньше звук ещё не кончился.
    sound_until: Option<Moment>,
    /// Дольше кадров не ждут.
    until: Moment,
}

pub(super) struct Desk {
    settings: Settings,
    order: Option<Arc<SnapOrder>>,
    ready: VecDeque<Shown>,
    shots: Vec<Shot>,
    tape: Option<Arc<SoundTape>>,
    pub errands: VecDeque<Errand>,
    /// Сколько снимков не получилось и почему последний.
    pub refused: u64,
    pub last_refusal: Option<Refusal>,
}

impl Desk {
    pub fn new(settings: Settings) -> Self {
        let mut desk = Self {
            settings: settings.clone(),
            order: None,
            ready: VecDeque::new(),
            shots: Vec::new(),
            tape: None,
            errands: VecDeque::new(),
            refused: 0,
            last_refusal: None,
        };
        desk.apply(settings);
        desk
    }

    pub fn apply(&mut self, settings: Settings) {
        self.settings = settings;
        if !self.settings.enabled {
            self.ready = VecDeque::new();
        }
        self.renew();
    }

    /// Что снимать в следующем кадре. `None` — ничего.
    pub fn order(&self) -> Option<Arc<SnapOrder>> {
        self.order.clone()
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

    /// Сколько кадров держат наготове и сколько видеопамяти занимают все снимки, которые ещё не прочитаны.
    pub fn waiting(&self) -> (usize, u64) {
        let errands = self.errands.iter().filter_map(|errand| match errand {
            Errand::Frame { shown, .. } => Some(shown),
            Errand::Sound { .. } => None,
        });
        let bytes = self.ready.iter().chain(errands);
        let bytes = bytes.map(|shown| shown.snaps.bytes()).sum();
        (self.ready.len(), bytes)
    }

    /// Начинает съёмку ради фрагмента. Второй раз ради него же — ничего не меняет.
    pub fn begin(&mut self, fragment: FragmentId, fired: Moment, now: Moment, wish: &CaptureWish) {
        if self
            .shots
            .iter()
            .any(|shot| shot.wanted.fragment == fragment)
        {
            return;
        }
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
        let has_sound = wanted.points.contains(&CapturePoint::Sound);
        let has_pictures = wanted.points.iter().any(|point| snap_of(*point).is_some());
        let shot = Shot {
            fired,
            frames_left: if has_pictures {
                no_more(wish.after_frames, settings.after_frames)
            } else {
                0
            },
            longest_side: no_more(wish.longest_side, settings.longest_side),
            sound_until: has_sound.then(|| fired + settings.sound_after),
            until: now + settings.wait.max(settings.sound_after),
            wanted,
        };
        let before = no_more(wish.before_frames, settings.before_frames) as usize;
        let earlier: Vec<Shown> = self.ready.iter().cloned().collect();
        let (before_it, after_it): (Vec<_>, Vec<_>) =
            earlier.into_iter().partition(|shown| shown.at <= fired);
        let skipped = before_it.len().saturating_sub(before);
        self.shots.push(shot);
        for shown in before_it.into_iter().skip(skipped) {
            self.errands.push_back(Errand::Frame {
                shown,
                of: self.last_wanted(),
            });
        }
        // Пока о беде узнавали, успели показать ещё кадры: это уже «после».
        for shown in after_it {
            if let Some(shot) = self.shots.last_mut().filter(|shot| shot.frames_left > 0) {
                shot.frames_left -= 1;
                let of = self.last_wanted();
                self.errands.push_back(Errand::Frame { shown, of });
            }
        }
        self.renew();
        self.settle(now);
    }

    fn last_wanted(&self) -> Vec<Wanted> {
        self.shots
            .last()
            .map(|shot| shot.wanted.clone())
            .into_iter()
            .collect()
    }

    pub fn refuse(&mut self, point: CapturePoint, why: Refusal, frame: FrameTrace) {
        self.refused += 1;
        self.last_refusal = Some(why);
        journal::refused(point, why, frame);
    }

    /// Кадр показан. Он нужен открытым съёмкам, а если захват наготове — ещё и будущим.
    pub fn shown(&mut self, shown: Shown) {
        let frame = shown.snaps.frame;
        for (point, why) in &shown.snaps.refused {
            self.refuse(point_of(*point), (*why).into(), frame);
        }
        // Поток съёмки не успевает: кадр пропускается, а не копится.
        let is_behind = !self.errands.is_empty() && self.waiting().1 > self.settings.memory_bytes;
        if is_behind {
            self.refuse(CapturePoint::Frame, Refusal::Behind, frame);
            return self.settle(shown.at);
        }
        let mut of = Vec::new();
        for shot in self.shots.iter_mut().filter(|shot| shot.frames_left > 0) {
            shot.frames_left -= 1;
            of.push(shot.wanted.clone());
        }
        if !of.is_empty() {
            let shown = shown.clone();
            self.errands.push_back(Errand::Frame { shown, of });
        }
        let now = shown.at;
        if self.settings.enabled {
            self.ready.push_back(shown);
            self.drop_old(now);
        }
        self.settle(now);
    }

    /// Оставляет обещанные кадры и те, что показали, пока о беде могли ещё не знать. Больше отведённого не держит.
    fn drop_old(&mut self, now: Moment) {
        let before = self.settings.before_frames as usize;
        loop {
            let recent = self.ready.iter().rev();
            let is_recent = |shown: &&Shown| shown.at + NOTICE_DELAY > now;
            let fresh = recent.take_while(is_recent).count();
            let is_crowded = self.waiting().1 > self.settings.memory_bytes;
            let is_spare = self.ready.len() > before + fresh;
            // Кадр, который только что показали, держат, даже если места мало: иначе не осталось бы ни одного.
            if !(is_spare || is_crowded && self.ready.len() > 1) {
                return;
            }
            self.ready.pop_front();
        }
    }

    /// Заканчивает съёмки, которым больше нечего ждать.
    pub fn settle(&mut self, now: Moment) {
        let is_over = |shot: &Shot| {
            let is_heard = shot.sound_until.is_none_or(|until| now >= until);
            now >= shot.until || (shot.frames_left == 0 && is_heard)
        };
        let over: Vec<Shot> = self.shots.extract_if(.., |shot| is_over(shot)).collect();
        if over.is_empty() {
            return;
        }
        for shot in over {
            if shot.sound_until.is_some()
                && let Some(tape) = &self.tape
            {
                self.errands.push_back(Errand::Sound {
                    heard: tape.heard(),
                    of: shot.wanted.fragment,
                    taken: shot.fired,
                });
            }
        }
        self.renew();
    }

    /// Когда заглянуть снова, даже если кадров больше не будет.
    pub fn next_deadline(&self) -> Option<Moment> {
        let ends = self.shots.iter().map(|shot| match shot.sound_until {
            Some(until) if shot.frames_left == 0 => until.min(shot.until),
            _ => shot.until,
        });
        ends.min()
    }

    /// Собирает заказ заново. Прежний остаётся тем же самым, если ничего не изменилось: новый велел бы перерисовать кадр.
    fn renew(&mut self) {
        let settings = &self.settings;
        let mut points = BTreeSet::new();
        let mut sides = Vec::new();
        let mut clips = Vec::new();
        if settings.enabled {
            points.extend(settings.points.iter().copied());
            sides.push(settings.longest_side);
            clips.push(None);
        }
        for shot in &self.shots {
            // Съёмка, которой кадров хватило, ждёт одного звука.
            let is_waiting =
                |point: &&CapturePoint| shot.frames_left > 0 || **point == CapturePoint::Sound;
            points.extend(shot.wanted.points.iter().filter(is_waiting).copied());
            sides.push(shot.longest_side);
            clips.push(shot.wanted.clip);
        }
        let has_sound = points.contains(&CapturePoint::Sound);
        if !has_sound {
            self.tape = None;
        } else if self.tape.is_none() {
            let length = settings.sound_before + settings.sound_after + NOTICE_DELAY;
            let samples = length.as_secs_f64() * SOUND_RATE * SOUND_CHANNELS;
            self.tape = Some(Arc::new(SoundTape::of(samples as usize)));
        }
        let snaps: BTreeSet<_> = points.iter().filter_map(|point| snap_of(*point)).collect();
        let order = (!points.is_empty()).then(|| SnapOrder {
            points: snaps,
            clip: match clips.as_slice() {
                [first, rest @ ..] if rest.iter().all(|own| own == first) => *first,
                _ => None,
            },
            longest_side: at_least_one(sides.iter().copied().max().unwrap_or(1)),
            most_numbers: settings.numbers_bytes,
            most_bytes: settings.memory_bytes,
            every: at_least_one(settings.every_frame),
            sound: self.tape.clone(),
        });
        if self.order.as_deref() != order.as_ref() {
            self.order = order.map(Arc::new);
        }
    }

    /// Звук вокруг события: от `sound_before` до него и до `sound_after` после.
    pub fn sound_window(&self) -> (Duration, Duration) {
        (self.settings.sound_before, self.settings.sound_after)
    }
}

fn at_least_one(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap_or(NonZeroU32::MIN)
}
