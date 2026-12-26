//! Частицы документа на языке движка.
//!
//! Движок спрашивает запись на каждый шаг расчёта, в том числе до начала клипа: снежинка на первом кадре вылетела
//! раньше него. Пока ни одна ручка не движется, все записи одинаковы, и ручки читаются один раз.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::{
        simulation::{
            Force, ForcePush, MOST_FORCES, ParticleKnob as Knob, ParticleOrigin, ParticleShape,
            Simulation,
        },
        time::{TICKS_PER_SECOND, Time},
    },
};
use media_engine::timeline::{
    DUST_COLORS, DustColoring, DustForce, DustLook, DustOrigin, DustPlan, DustPush, DustShape,
    DustSource, DustStep, MOST_GRAINS, Moment, STEPS_PER_SECOND,
};
use std::sync::Arc;

const _: () = assert!(MOST_FORCES == media_engine::timeline::MOST_FORCES);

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
}

impl ClipDust {
    pub(super) fn new(clip: &PlaybackClip, picture: Option<[f64; 4]>) -> Self {
        let mut own = Self {
            clip: clip.clone(),
            steady: None,
            picture,
        };
        let is_steady = |simulation: &Simulation| {
            // Чужая фигура может ехать сама по себе.
            !simulation.changes_over_time() && simulation.source().is_empty()
        };
        if clip.simulation().is_some_and(is_steady) && !clip.changes_from_outside() {
            own.steady = own.step_of(clip, Time::ZERO);
        }
        own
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
        let guide = origin.needs_clip().then(|| {
            let start = clip.timeline().start().ticks();
            clip.particle_guide_at(Time::from_ticks(start.saturating_add(at.ticks())))
        });
        let (origin, rate) = match (origin, guide.flatten()) {
            (ParticleOrigin::Point, _) => (DustOrigin::Point, 1.0),
            (ParticleOrigin::Line, _) => (DustOrigin::Line, 1.0),
            (ParticleOrigin::Ellipse, _) => (DustOrigin::Ellipse, 1.0),
            (ParticleOrigin::Box, _) => (DustOrigin::Box, 1.0),
            (ParticleOrigin::Edge, Some(guide)) => (DustOrigin::Edge(guide), 1.0),
            (ParticleOrigin::Inside, Some(guide)) => (DustOrigin::Inside(guide), 1.0),
            // Фигуру ещё не выбрали: лететь неоткуда.
            (ParticleOrigin::Edge | ParticleOrigin::Inside, None) => (DustOrigin::Point, 0.0),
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
            gravity: number(Knob::Gravity),
            swirl: share(Knob::Flutter) * swirl_size * full::FLUTTER,
            swirl_size,
            swirl_pace: share(Knob::FlutterPace),
            forces: own.forces_at(at).iter().map(engine_force).collect(),
        })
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
        let (mut rate, mut burst, mut life) = (0.0_f64, 0.0_f64, 0.0_f64);
        let mut soonest = f64::INFINITY;
        for look in 0..=looks {
            let at = Time::from_ticks(length * look / looks.max(1));
            let number = |knob| f64::from(own.number_at(knob, at));
            let amount = number(Knob::Amount) / 100.0;
            rate = rate.max(number(Knob::Rate) * amount);
            burst = burst.max(number(Knob::Burst) * amount);
            life = life.max(number(Knob::Life) * (1.0 + number(Knob::LifeRandom) / 100.0));
            let every = number(Knob::BurstEvery);
            if every > 0.0 {
                soonest = soonest.min(every);
            }
        }
        // Пока живёт первый залп, вылетают и следующие.
        let shots = (life / soonest).floor() + 1.0;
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
        DustStep { burst, ..step }
    }

    fn look_at(&self, at: Moment<'_>) -> DustLook {
        let clip = self.clip.worn_at(at);
        let own = clip.simulation();
        let at = clip.local_time(to_project_time(at.at));
        let own = own.map_or_else(|| look(&Simulation::default(), at), |own| look(own, at));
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
        self.clip.changes_from_outside()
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
        gravity: 0.0,
        swirl: 0.0,
        swirl_size: 1.0,
        swirl_pace: 0.0,
        forces: Vec::new(),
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
    }
}
