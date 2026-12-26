//! Частицы документа на языке движка.
//!
//! Движок спрашивает запись на каждый шаг расчёта, в том числе до начала клипа: снежинка на первом кадре вылетела
//! раньше него. Пока ни одна ручка не движется, все записи одинаковы, и ручки читаются один раз.
use super::{dust_air::Air, to_media_time};
use crate::{
    engine::{
        copies_guide::{LedGuide, whole},
        motion,
        plan::track::PlaybackClip,
        to_project_time,
    },
    model::{
        simulation::{
            Force, ForcePush, MOST_FORCES, ParticleKnob as Knob, ParticleLanding, ParticleOrigin,
            ParticleShape, Simulation,
        },
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
};
use media_engine::timeline::{
    Carrier, DUST_COLORS, DustColoring, DustForce, DustLanding, DustLook, DustMeeting, DustOrigin,
    DustPlan, DustPush, DustRide, DustShape, DustSource, DustStep, Guide, GuideLead, LandingKind,
    MOST_GRAINS, Moment, RideScope, STEPS_PER_SECOND,
};
use std::sync::Arc;

/// Своим силам места хватает всегда, а половина остаётся силам кадра.
const _: () = assert!(MOST_FORCES * 2 == media_engine::timeline::MOST_FORCES);

/// Что значат сто процентов. Все скорости отсчитаны от размера самой силы или завихрения: у большой и у
/// маленькой частицы ведут себя одинаково, и в 4K всё выглядит так же, как в 1080p.
mod full {
    /// Притяжение, радиусов в секунду за секунду.
    pub(super) const PULL: f64 = 4.0;
    /// Вихрь и вентилятор, радиусов в секунду.
    pub(super) const VORTEX: f64 = 1.5;
    pub(super) const FAN: f64 = 1.5;
    /// Завихрения воздуха, своих размеров в секунду.
    pub(super) const FLUTTER: f64 = 0.8;
    /// Вытянутость, секунд пути.
    pub(super) const STRETCH: f64 = 0.1;
}

/// Клип с частицами.
#[derive(Debug)]
pub(super) struct ClipDust {
    clip: PlaybackClip,
    /// Запись любого шага, кроме залпов. `None` — ручки движутся.
    steady: Option<DustStep>,
    /// Где лежит картинка частицы: середина и стороны.
    picture: Option<[f64; 4]>,
    /// Когда рядом те, на кого частицы садятся.
    met: Presence,
    /// Когда рядом и они, и клип, с картинки которого частицы летят.
    nearby: Presence,
    is_born_on_picture: bool,
    /// Ветер и другие силы монтажа.
    air: Air,
}

/// Когда чужие клипы стоят на таймлайне.
#[derive(Debug, Default)]
pub(super) struct Presence(Vec<TimeRange>);

impl Presence {
    /// Куда смотреть в момент `at`, если частицы на таймлайне появляются в `appears`. Часть расчёта идёт раньше
    /// клипа: пока предмета ещё нет, он стоит таким, каким войдёт в кадр, иначе снег на первом кадре лежал бы
    /// уже внутри него.
    fn looked_at(&self, at: Time, appears: Time) -> Time {
        if at >= appears || self.0.iter().any(|range| range.contains(at)) {
            return at;
        }
        let first = self.0.iter().map(|range| range.start()).min();
        let first = first.filter(|first| *first <= appears);
        first.map_or(at, |first| first.max(at))
    }

    pub(super) fn of(ranges: impl Iterator<Item = TimeRange>) -> Self {
        Self(ranges.collect())
    }
}

impl ClipDust {
    pub(super) fn new(clip: &PlaybackClip, picture: Option<[f64; 4]>) -> Self {
        let mut own = Self {
            clip: clip.clone(),
            steady: None,
            picture,
            met: Presence::default(),
            nearby: Presence::default(),
            is_born_on_picture: false,
            air: Air::default(),
        };
        let is_steady = |simulation: &Simulation| {
            // Чужая фигура может ехать сама по себе.
            !simulation.changes_over_time()
                && simulation.source().is_empty()
                && !simulation.leaves_trail()
        };
        if clip.simulation().is_some_and(is_steady) && !clip.changes_from_outside() {
            own.steady = own.step_of(clip, Time::ZERO);
        }
        own
    }

    /// Те же частицы рядом с клипами, на которые они садятся и с картинки которых летят.
    pub(super) fn among(self, met: Presence, birthplace: Option<Presence>) -> Self {
        let is_born_on_picture = birthplace.is_some();
        let mut nearby = met.0.clone();
        nearby.extend(birthplace.into_iter().flat_map(|own| own.0));
        Self {
            met,
            nearby: Presence(nearby),
            is_born_on_picture,
            ..self
        }
    }

    pub(super) fn in_air(self, air: Air) -> Self {
        Self { air, ..self }
    }

    /// Время от начала клипа в начале шага `number`.
    fn local_time(clip: &PlaybackClip, number: u32) -> Time {
        const STEP: i64 = TICKS_PER_SECOND / STEPS_PER_SECOND;
        let since = i64::from(number) * STEP - earlier(clip).ticks();
        clip.local_time_of_source(Time::from_ticks(Simulation::ORIGIN.ticks() + since))
    }

    /// Запись шага, каким его задают ручки в момент `at` от начала клипа, без залпов.
    fn step_of(&self, clip: &PlaybackClip, at: Time) -> Option<DustStep> {
        let own = clip.simulation()?;
        let number = |knob| f64::from(own.number_at(knob, at));
        let share = |knob| number(knob) / 100.0;
        let pair = |knob| {
            let place = own.vector_at(knob, at);
            [f64::from(place.x), f64::from(place.y)]
        };
        let origin = own.origin_at(at);
        let from_picture = |origin| (origin, if self.is_born_on_picture { 1.0 } else { 0.0 });
        let flies_from_shape = matches!(origin, ParticleOrigin::Edge | ParticleOrigin::Inside);
        let guide = (flies_from_shape && !self.is_born_on_picture).then(|| {
            let start = clip.timeline().start().ticks();
            clip.particle_guide_at(Time::from_ticks(start.saturating_add(at.ticks())))
        });
        let (guide, lead) = match guide.flatten() {
            Some(LedGuide { guide, lead }) => (Some(guide), lead),
            None => (None, None),
        };
        let (origin, rate) = match (origin, guide) {
            (ParticleOrigin::Point, _) => (DustOrigin::Point, 1.0),
            (ParticleOrigin::Line, _) => (DustOrigin::Line, 1.0),
            (ParticleOrigin::Ellipse, _) => (DustOrigin::Ellipse, 1.0),
            (ParticleOrigin::Box, _) => (DustOrigin::Box, 1.0),
            (ParticleOrigin::Edge, Some(guide)) => (DustOrigin::Edge(guide), 1.0),
            (ParticleOrigin::Inside, Some(guide)) => (DustOrigin::Inside(guide), 1.0),
            // Удары расставляет сам шаг, а между ними никто не рождается.
            (ParticleOrigin::Hits, _) => (DustOrigin::Point, 0.0),
            // Когда клипа ещё не выбрали, лететь неоткуда.
            (ParticleOrigin::Edge, None) => from_picture(DustOrigin::PictureEdge),
            (ParticleOrigin::Inside, None) => from_picture(DustOrigin::PictureInside),
        };
        let wind_turn = number(Knob::WindTurn).to_radians();
        let wind = number(Knob::Wind);
        let swirl_size = number(Knob::FlutterSize);
        Some(DustStep {
            rate: rate * number(Knob::Rate) * share(Knob::Amount),
            burst: 0,
            origin,
            place: pair(Knob::Place),
            sides: pair(Knob::Sides),
            turn_degrees: number(Knob::Turn),
            depth: number(Knob::Depth),
            // Снег закрывает весь кадр на любой глубине, а искры летят из одной точки.
            fills_view: own.origin_at(at) != ParticleOrigin::Point,
            wraps: own.wraps_at(at),
            camera: number(Knob::Camera),
            direction_degrees: number(Knob::Course),
            spread_degrees: number(Knob::Spread) / 2.0,
            speed: number(Knob::OwnSpeed) * share(Knob::Speed),
            speed_random: share(Knob::SpeedRandom),
            life: number(Knob::Life),
            life_random: share(Knob::LifeRandom),
            wind: [wind * wind_turn.cos(), wind * wind_turn.sin()],
            drag: share(Knob::Drag),
            gravity: [0.0, number(Knob::Gravity)],
            swirl: share(Knob::Flutter) * swirl_size * full::FLUTTER,
            swirl_size,
            swirl_pace: share(Knob::FlutterPace),
            forces: own.forces_at(at).iter().map(engine_force).collect(),
            outer: Vec::new(),
            meeting: None,
            lead,
            ride: None,
        })
    }

    /// Встреча на шаге `number` с теми, кто рядом.
    fn meeting_of(&self, clip: &PlaybackClip, number: u32, laid: [f64; 6]) -> DustMeeting {
        let own = clip.simulation();
        let appears = clip.timeline().start();
        // Силуэты берут тридцать раз в секунду, а между ними ведут по прямой.
        let first = number & !1;
        let seen_at = |number| {
            let at = montage_time(clip, Self::local_time(clip, number));
            to_media_time(self.nearby.looked_at(at, appears))
        };
        let at = Self::local_time(clip, number);
        DustMeeting {
            from: seen_at(first),
            to: seen_at(first + 2),
            laid,
            landing: landing(own.unwrap_or(&Simulation::default()), at),
        }
    }

    /// Сколько частиц вылетает залпом на шаге `number`.
    fn burst(clip: &PlaybackClip, number: u32, at: Time) -> u32 {
        let Some(own) = clip.simulation() else {
            return 0;
        };
        let count = f64::from(own.number_at(Knob::Burst, at));
        let count = count * f64::from(own.number_at(Knob::Amount, at)) / 100.0;
        let every = f64::from(own.number_at(Knob::BurstEvery, at)) * STEPS_PER_SECOND as f64;
        let is_shot = if every < 1.0 {
            number == 0
        } else {
            let shots = |step: f64| (step / every).floor();
            number == 0 || shots(f64::from(number)) > shots(f64::from(number) - 1.0)
        };
        if is_shot { count.round() as u32 } else { 0 }
    }
}

/// Искры от ударов, которые пришлись на этот шаг: чем сильнее удар, тем их больше.
fn strike(
    step: &mut DustStep,
    own: &Simulation,
    (clip, at): (&PlaybackClip, Time),
    laid: impl Fn() -> [f64; 6],
) {
    const STEP: i64 = TICKS_PER_SECOND / STEPS_PER_SECOND;
    (step.burst, step.rate) = (0, 0.0);
    let start = montage_time(clip, at);
    let end = Time::from_ticks(start.ticks().saturating_add(STEP));
    let strikes = clip.strikes_of(own.source(), TimeRange::assume(start, end));
    if strikes.is_empty() {
        return;
    }
    let [a, b, c, d, x, y] = laid();
    let area = a * d - b * c;
    if area.abs() < 1e-9 {
        return;
    }
    let number = |knob| f64::from(own.number_at(knob, at));
    let whole: f64 = strikes
        .iter()
        .map(|strike| f64::from(strike.effect()))
        .sum();
    let count = number(Knob::Burst) * number(Knob::Amount) / 100.0 * whole;
    step.burst = count.round().min(f64::from(MOST_GRAINS)) as u32;
    // Каждый удар — короткий отрезок, длинный у сильного: на него попадёт и больше искр.
    const LONGEST: f64 = 6.0;
    let segments = strikes.iter().map(|strike| {
        let away = [f64::from(strike.place.x) - x, f64::from(strike.place.y) - y];
        // Место удара известно в кадре, а частицам нужно место в клипе.
        let place = [
            (away[0] * d - away[1] * b) / area,
            (away[1] * a - away[0] * c) / area,
        ];
        let half = LONGEST * f64::from(strike.effect());
        [place[0] - half, place[1], place[0] + half, place[1]].map(|side| side as f32)
    });
    match Guide::new(segments.collect()) {
        Some(guide) => step.origin = DustOrigin::Edge(Arc::new(guide)),
        None => step.burst = 0,
    }
}

/// Насколько расчёт старше клипа.
fn earlier(clip: &PlaybackClip) -> Time {
    let seconds = clip
        .simulation()
        .map_or(0.0, |own| own.number_at(Knob::Earlier, Time::ZERO));
    Time::from_ticks((f64::from(seconds) * TICKS_PER_SECOND as f64).round() as i64)
}

fn engine_force(force: &Force) -> DustForce {
    let (push, full) = match force.push {
        ForcePush::Attract => (DustPush::Attract, full::PULL),
        ForcePush::Vortex => (DustPush::Vortex, full::VORTEX),
        ForcePush::Blow => (DustPush::Blow, full::FAN),
    };
    let radius = f64::from(force.radius);
    DustForce {
        push,
        place: [force.place.x, force.place.y].map(f64::from),
        radius,
        strength: f64::from(force.strength) * radius * full,
        direction_degrees: f64::from(force.turn_degrees),
    }
}

impl DustSource for ClipDust {
    /// Место отводится сразу под самую густую минуту клипа: иначе новые частицы гасили бы ещё живых.
    fn plan(&self, shown: Moment<'_>) -> DustPlan {
        /// Ручки с ключами спрашивают столько раз в секунду.
        const LOOKS_PER_SECOND: i64 = 4;
        /// Место растёт такими порциями: пока крутят ручку, расчёт не начинается заново на каждый процент.
        const PORTION: u32 = 1024;
        let clip = self.clip.worn_at(shown);
        let Some(own) = clip.simulation() else {
            return DustPlan {
                crowd: 0,
                longest_life: 0.0,
                seed: 0,
            };
        };
        let length = clip.timeline().duration().ticks();
        let looks = if own.changes_over_time() {
            length * LOOKS_PER_SECOND / TICKS_PER_SECOND + 1
        } else {
            0
        };
        let (mut rate, mut burst, mut life, mut stays) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        let mut soonest = f64::INFINITY;
        for look in 0..=looks {
            let at = Time::from_ticks(length * look / looks.max(1));
            let number = |knob| f64::from(own.number_at(knob, at));
            let amount = number(Knob::Amount) / 100.0;
            rate = rate.max(number(Knob::Rate) * amount);
            burst = burst.max(number(Knob::Burst) * amount);
            life = life.max(number(Knob::Life) * (1.0 + number(Knob::LifeRandom) / 100.0));
            if !self.met.0.is_empty() {
                // Севшая перед самой смертью ещё полежит.
                stays = stays.max(rest(own, at));
            }
            let every = number(Knob::BurstEvery);
            if every > 0.0 {
                soonest = soonest.min(every);
            }
        }
        life += stays;
        // Пока живёт первый залп, вылетают и следующие.
        // Ударов заранее не сосчитать: места хватит на столько сразу, а дальше новые искры гасят самые старые.
        const HITS_AT_ONCE: f64 = 256.0;
        let at_hits = own.origin_at(Time::ZERO) == ParticleOrigin::Hits;
        let shots = if at_hits {
            rate = 0.0;
            HITS_AT_ONCE
        } else {
            (life / soonest).floor() + 1.0
        };
        let crowd = rate * life + burst * shots;
        let crowd = crowd.ceil().min(f64::from(MOST_GRAINS)) as u32;
        DustPlan {
            crowd: crowd.next_multiple_of(PORTION).min(MOST_GRAINS),
            longest_life: life,
            seed: own.number_at(Knob::Seed, Time::ZERO) as u32,
        }
    }

    fn clock(&self, at: Moment<'_>) -> i64 {
        let source = self.clip.source_time_at(to_project_time(at.at)).ticks();
        let since = source.saturating_sub(Simulation::ORIGIN.ticks());
        since.saturating_add(earlier(&self.clip).ticks())
    }

    fn step(&self, number: u32, shown: Moment<'_>) -> DustStep {
        let clip = self.clip.worn_at(shown);
        let at = Self::local_time(&clip, number);
        let burst = Self::burst(&clip, number, at);
        let step = self.steady.clone().or_else(|| self.step_of(&clip, at));
        // Источник есть только у клипа с частицами, и сменить содержимое в копии некому.
        let step = step.unwrap_or_else(nothing_happens);
        let mut step = DustStep { burst, ..step };
        let Some(own) = clip.simulation() else {
            return step;
        };
        let laid = || motion::look_at(&clip, to_media_time(montage_time(&clip, at))).flat_place();
        if own.origin_at(at) == ParticleOrigin::Hits {
            strike(&mut step, own, (&clip, at), laid);
        }
        let is_met = !self.nearby.0.is_empty();
        let carrier = clip.carrier_posture_at(montage_time(&clip, at)).map(whole);
        let ride = |scope| carrier.clone().map(|carrier| DustRide { carrier, scope });
        if own.leaves_trail() {
            let meeting = is_met.then(|| self.meeting_of(&clip, number, still::PLACE));
            let step = self
                .air
                .blown(carried(step, laid()), &clip, at, still::PLACE);
            return DustStep {
                meeting,
                ride: ride(RideScope::Source),
                ..step
            };
        }
        let step = if self.air.is_still() {
            step
        } else {
            self.air.blown(step, &clip, at, laid())
        };
        DustStep {
            meeting: is_met.then(|| self.meeting_of(&clip, number, laid())),
            // Картинку облака увезёт рисование, а расчёту тело нужно, только чтобы встретиться с соседями.
            ride: ride(RideScope::Cloud).filter(|_| is_met),
            lead: match &carrier {
                Some(carrier) => held_in_frame(&step, carrier, laid()),
                None => step.lead,
            },
            ..step
        }
    }

    fn look_at(&self, at: Moment<'_>) -> DustLook {
        let clip = self.clip.worn_at(at);
        let own = clip.simulation();
        let at = clip.local_time(to_project_time(at.at));
        let shown = at;
        let mut own = own.map_or_else(|| look(&Simulation::default(), at), |own| look(own, at));
        if clip.simulation().is_some_and(Simulation::leaves_trail) {
            let place = motion::look_at(&clip, to_media_time(montage_time(&clip, shown)));
            own.size *= growth(place.flat_place());
        }
        if self.picture.is_none() && own.shape == DustShape::Picture {
            // Картинку ещё не выбрали: место частиц видно и так.
            return DustLook {
                shape: DustShape::Square,
                ..own
            };
        }
        own
    }

    fn picture_place(&self, _: Moment<'_>) -> Option<[f64; 4]> {
        self.picture
    }

    fn listens_outside(&self) -> bool {
        self.clip.changes_from_outside() || self.air.changes_from_outside()
    }
}

/// Шаг, на котором ничего не рождается и ничего не действует.
fn nothing_happens() -> DustStep {
    DustStep {
        rate: 0.0,
        burst: 0,
        origin: DustOrigin::Point,
        place: [0.0; 2],
        sides: [0.0; 2],
        turn_degrees: 0.0,
        depth: 0.0,
        fills_view: false,
        wraps: false,
        camera: 1.0,
        direction_degrees: 0.0,
        spread_degrees: 0.0,
        speed: 0.0,
        speed_random: 0.0,
        life: 0.0,
        life_random: 0.0,
        wind: [0.0; 2],
        drag: 0.0,
        gravity: [0.0; 2],
        swirl: 0.0,
        swirl_size: 1.0,
        swirl_pace: 0.0,
        forces: Vec::new(),
        outer: Vec::new(),
        meeting: None,
        lead: None,
        ride: None,
    }
}

fn look(own: &Simulation, at: Time) -> DustLook {
    let number = |knob| f64::from(own.number_at(knob, at));
    let share = |knob| number(knob) / 100.0;
    let mut colors = [[1.0; 4]; DUST_COLORS];
    if let Some(gradient) = own.colors_at(at) {
        for (place, color) in colors.iter_mut().enumerate() {
            *color = gradient.color_at(place as f32 / (DUST_COLORS - 1) as f32);
        }
    }
    DustLook {
        shape: match own.shape_at(at) {
            ParticleShape::Soft => DustShape::Soft,
            ParticleShape::Disc => DustShape::Disc,
            ParticleShape::Square => DustShape::Square,
            ParticleShape::Flake => DustShape::Flake,
            ParticleShape::Ring => DustShape::Ring,
            ParticleShape::Spark => DustShape::Spark,
            // Картинку ещё не выбрали: вместо пустых квадратов летят кружки того же размера.
            ParticleShape::Picture if own.picture().is_none() => DustShape::Disc,
            ParticleShape::Picture => DustShape::Picture,
        },
        size: number(Knob::OwnSize) * share(Knob::Size),
        size_random: share(Knob::SizeRandom),
        size_end: share(Knob::SizeEnd),
        fade_in: share(Knob::FadeIn),
        fade_out: share(Knob::FadeOut),
        stretch: share(Knob::Stretch) * full::STRETCH,
        spin: number(Knob::Spin),
        tumble: share(Knob::Tumble),
        softness: share(Knob::Softness),
        depth_blur: number(Knob::DepthBlur),
        depth: number(Knob::Depth),
        camera: number(Knob::Camera),
        coloring: if own.is_mixed_at(at) {
            DustColoring::Mixed
        } else {
            DustColoring::OverLife
        },
        colors: Arc::new(colors),
        opacity: 1.0,
        stands_at: stands_at(own, at),
        hides_from: 0.0,
    }
}

/// Где в толще облака стоит предмет.
fn stands_at(own: &Simulation, at: Time) -> f64 {
    let half = f64::from(own.number_at(Knob::Depth, at)) / 2.0;
    f64::from(own.number_at(Knob::Stands, at)) / 100.0 * half
}

/// Сколько секунд частица остаётся на предмете.
fn rest(own: &Simulation, at: Time) -> f64 {
    let knob = match own.landing_at(at) {
        ParticleLanding::Stays => Knob::StayTime,
        ParticleLanding::Melts => Knob::MeltTime,
        ParticleLanding::Bounces => return 0.0,
    };
    f64::from(own.number_at(knob, at))
}

fn landing(own: &Simulation, at: Time) -> DustLanding {
    let number = |knob| f64::from(own.number_at(knob, at));
    let share = |knob| number(knob) / 100.0;
    DustLanding {
        kind: match own.landing_at(at) {
            ParticleLanding::Stays => LandingKind::Stays,
            ParticleLanding::Melts => LandingKind::Melts,
            ParticleLanding::Bounces => LandingKind::Bounces,
        },
        stands_at: stands_at(own, at),
        reach: share(Knob::Catch) * number(Knob::Depth) / 2.0,
        bounce: share(Knob::Bounce),
        grip: share(Knob::Grip),
        push: share(Knob::Push),
        melts: number(Knob::MeltTime),
        stays: number(Knob::StayTime),
        heap: share(Knob::Heap) * number(Knob::OwnSize) * share(Knob::Size) / 2.0,
    }
}

/// Место клипа, который не двигали.
mod still {
    pub(super) const PLACE: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
}

/// Во сколько раз клип крупнее себя обычного.
fn growth([a, b, c, d, ..]: [f64; 6]) -> f64 {
    (a * d - b * c).abs().sqrt()
}

/// Шаг, у которого источник и силы стоят там, где сейчас клип, а сами частицы летят уже в кадре.
fn carried(step: DustStep, laid: [f64; 6]) -> DustStep {
    let [a, b, c, d, x, y] = laid;
    let growth = growth(laid);
    let turned = c.atan2(a).to_degrees();
    let place =
        |[from_x, from_y]: [f64; 2]| [a * from_x + b * from_y + x, c * from_x + d * from_y + y];
    let forces = step.forces.into_iter().map(|force| DustForce {
        place: place(force.place),
        radius: force.radius * growth,
        strength: force.strength * growth,
        direction_degrees: force.direction_degrees + turned,
        ..force
    });
    // Фигура и тот, кто её везёт, переходят в кадр вместе. `None` — клип сжат в точку.
    let placed = |guide: &Guide| {
        let guide = guide.placed(laid).map(Arc::new)?;
        Some(match &step.lead {
            Some(lead) => (guide, Some(lead.placed(laid)?)),
            None => (guide, None),
        })
    };
    let nowhere = (DustOrigin::Point, 0.0, None);
    let from = |guide: &Guide, origin: fn(Arc<Guide>) -> DustOrigin| {
        placed(guide).map_or(nowhere, |(guide, lead)| (origin(guide), step.rate, lead))
    };
    let (origin, rate, lead) = match &step.origin {
        DustOrigin::Edge(guide) => from(guide, DustOrigin::Edge),
        DustOrigin::Inside(guide) => from(guide, DustOrigin::Inside),
        other => (other.clone(), step.rate, None),
    };
    DustStep {
        rate,
        origin,
        place: place(step.place),
        sides: step.sides.map(|side| side * growth),
        turn_degrees: step.turn_degrees + turned,
        direction_degrees: step.direction_degrees + turned,
        speed: step.speed * growth,
        gravity: step.gravity.map(|pull| pull * growth),
        forces: forces.collect(),
        lead,
        ..step
    }
}

/// Кто везёт чужую фигуру или место удара, которые не едут вместе с облаком: `carrier` увозит его картинку, а они стоят в
/// кадре. `None` — частицы летят не с фигуры.
fn held_in_frame(
    step: &DustStep,
    carrier: &Carrier,
    [a, b, c, d, x, y]: [f64; 6],
) -> Option<GuideLead> {
    if !matches!(step.origin, DustOrigin::Edge(_) | DustOrigin::Inside(_)) {
        return None;
    }
    let nobody = GuideLead {
        line: None,
        source: None,
        own: None,
        to_frame: [[a, b, x], [c, d, y]].map(|row| row.map(|number| number as f32)),
        pace: 0.0,
    };
    let lead = step.lead.clone().unwrap_or(nobody);
    Some(GuideLead {
        own: Some(carrier.clone()),
        ..lead
    })
}

/// Момент монтажа, который отстоит от начала клипа на `local`; у частиц до начала клипа он тоже бывает.
pub(super) fn montage_time(clip: &PlaybackClip, local: Time) -> Time {
    let start = clip.timeline().start().ticks();
    Time::from_ticks(start.saturating_add(local.ticks()))
}
