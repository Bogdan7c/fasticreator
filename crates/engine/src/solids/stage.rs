//! Тела мира глазами клипов: рисованию — позы для видеокарты, процессору — удары и короткие ответы.
use super::{
    Units,
    actor::{moment_of, step_at},
    answers::{Answer, Question, Topic},
    failure,
    rig::Owner,
    track::{Course, Progress},
    works::Office,
};
use crate::model::{
    ids::{ClipId, EffectId},
    knowledge::Told,
    mask::MaskVector,
    physics::{Basis, Bodies, Broken, Readiness, Ride, Rings, Strike},
    project::{Clip, ClipSights},
    ruler::is_led_line,
    time::{Time, TimeRange},
};
use gpu::Buffer;
use media_engine::timeline::{GasFlow, MatterFlow, Posture, TapeKeeper, WaveFlow};
use media_engine::{playback::Wake, stacks::Absent};
use physics::{Reel, ReelShape};
use std::{
    any::Any,
    collections::BTreeSet,
    sync::{Arc, MutexGuard},
    time::Duration,
};

/// Терпение того, кто спрашивает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
    /// Плеер и экспорт: без ответа кадра не будет.
    Waits,
    /// Интерфейс: ему хватит последнего, что есть.
    TakesWhatIsReady,
}

/// Что из записей одного куска ленты нужно рисованию.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Track {
    Bodies,
    Shards,
    Grains,
    Gas,
    Waves,
}

impl Track {
    pub(super) fn of(self, reel: &Reel) -> Option<&Buffer> {
        match self {
            Self::Bodies => Some(reel.records()),
            Self::Shards => reel.cells(),
            Self::Grains => reel.grains(),
            Self::Gas => reel.gas(),
            Self::Waves => reel.waves(),
        }
    }

    /// Есть ли такая запись в кусках этого вида.
    pub(super) const fn is_in(self, shape: ReelShape) -> bool {
        match self {
            Self::Bodies => true,
            Self::Shards => shape.shards > 0,
            Self::Grains => shape.grains > 0,
            Self::Gas => shape.gas > 0,
            Self::Waves => shape.waves > 0,
        }
    }
}

/// Откуда рисование возьмёт ленту.
#[derive(Clone, Copy)]
pub(super) enum Bring<'a> {
    /// Только из видеопамяти. Так спрашивает сам расчёт: ждать ему было бы некого.
    Ready,
    /// Выброшенное вернут, когда до него дойдёт рисование.
    Later(&'a WayToTape),
}

/// Дорога к ленте мира для кадра в момент `at`.
#[derive(Clone)]
pub(super) struct WayToTape {
    course: Arc<Course>,
    office: Arc<Office>,
    at: Time,
}

impl WayToTape {
    pub(super) fn to(&self, reel: usize, track: Track) -> KeptPiece {
        KeptPiece {
            way: self.clone(),
            reel,
            track,
        }
    }
}

/// Одна запись одного куска ленты.
pub(super) struct KeptPiece {
    way: WayToTape,
    reel: usize,
    track: Track,
}

impl TapeKeeper for KeptPiece {
    fn bring(&self) -> Option<Buffer> {
        let WayToTape { course, office, at } = &self.way;
        let reel = course.wait_for_reel(*at, self.reel, || office.wonder(course))?;
        self.track.of(&reel).cloned()
    }

    fn key(&self) -> [usize; 3] {
        let world = Arc::as_ptr(&self.way.course).addr();
        [world, self.reel, self.track as usize]
    }
}

/// Тела мира глазами клипов.
pub(crate) struct Fallen {
    course: Arc<Course>,
    patience: Patience,
    _ticket: Arc<()>,
    /// Пока на тела смотрят, поток расчёта не закрывают.
    office: Arc<Office>,
}

/// Поза клипа и как быстро, в пикселях кадра в секунду, движется самая быстрая его точка.
pub(crate) struct Posed {
    pub(crate) posture: Posture,
    pub(crate) pace: f64,
}

/// Расчёт, который понимает рисование. `None` — тела посчитал кто-то другой: такие бывают только в проверках.
pub(crate) fn stage_of(bodies: &Arc<dyn Bodies>) -> Option<Arc<Fallen>> {
    bodies.stage()?.downcast().ok()
}

/// Чего не было, когда собирали эти тела. Пусто — падение такое, каким и останется.
pub(crate) fn absent_in(bodies: &Arc<dyn Bodies>) -> BTreeSet<Absent> {
    let stage = stage_of(bodies);
    stage.map_or_else(BTreeSet::new, |stage| stage.course.world.absent.clone())
}

/// Поза того, чьё тело везёт клип: его самого или того, кому он принадлежит. `None` — клип стоит.
pub(crate) fn carrier_posture_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Posed> {
    let (carrier, bodies) = clip.carried_by(at, sights)?;
    // Чужой предмет висит на теле где угодно: дальше половины диагонали кадра его не видно.
    let frame = sights.frame();
    let far = (frame.width() as f32).hypot(frame.height() as f32) / 2.0;
    let reach = (carrier != clip.id()).then_some(far);
    stage_of(&bodies)?.posture_at(carrier, at, reach)
}

/// Поза верёвки или пружины. `None` — линию физика не ведёт.
pub(crate) fn line_posture_at(clip: &Clip, at: Time, sights: &ClipSights) -> Option<Posed> {
    let bodies = sights.bodies().filter(|_| is_led_line(clip, at, sights))?;
    stage_of(&bodies)?.posture_at(clip.id(), at, None)
}

impl Fallen {
    pub(super) fn waiting(course: Arc<Course>, office: Arc<Office>) -> Self {
        Self {
            office,
            _ticket: course.ticket(),
            course,
            patience: Patience::Waits,
        }
    }

    pub(super) const fn course(&self) -> &Arc<Course> {
        &self.course
    }

    /// Будит расчёт: о мире узнали новое.
    pub(super) fn wakes(&self) -> Wake {
        self.office.wakes()
    }

    fn with_patience(&self, patience: Patience) -> Arc<Self> {
        Arc::new(Self {
            course: self.course.clone(),
            _ticket: self.course.ticket(),
            patience,
            office: self.office.clone(),
        })
    }

    /// Как рисование достанет ленту. Тому, кто не ждёт, годится только лежащее в видеопамяти.
    fn bring<'a>(&'a self, way: &'a WayToTape) -> Bring<'a> {
        match self.patience {
            Patience::Waits => Bring::Later(way),
            Patience::TakesWhatIsReady => Bring::Ready,
        }
    }

    fn way(&self, at: Time) -> WayToTape {
        WayToTape {
            course: self.course.clone(),
            office: self.office.clone(),
            at,
        }
    }

    fn progress(&self, at: Time) -> MutexGuard<'_, Progress> {
        match self.patience {
            Patience::Waits => self.course.wait_for(at),
            Patience::TakesWhatIsReady => self.course.progress(),
        }
    }

    /// Поза клипа для рисования. `reach` — насколько далеко от середины своего тела картинка заходит, в пикселях кадра;
    /// `None` — не дальше края самого тела. Ответ `None` — клип не участвует.
    pub(crate) fn posture_at(&self, clip: ClipId, at: Time, reach: Option<f32>) -> Option<Posed> {
        let way = self.way(at);
        let progress = self.progress(at);
        let layout = progress.layout()?;
        let owner: &Owner = layout.owners.get(&clip)?;
        let (posture, pace) = progress.posture(owner, at, reach, self.bring(&way))?;
        Some(Posed { posture, pace })
    }

    /// Где в видеопамяти крупинки вещества этого клипа. `None` — их ещё нет.
    pub(crate) fn flow_at(&self, clip: ClipId, at: Time) -> Option<MatterFlow> {
        let way = self.way(at);
        let progress = self.progress(at);
        let pour = progress.layout()?.pours.get(&clip)?.clone();
        progress.flow(&pour, at, self.bring(&way))
    }

    /// Дым клипа в этот момент. `None` — его ещё нет.
    pub(crate) fn smoke_at(&self, clip: ClipId, at: Time) -> Option<GasFlow> {
        let way = self.way(at);
        let progress = self.progress(at);
        let puff = progress.layout()?.puffs.get(&clip)?.clone();
        progress.smoke(&puff, at, self.bring(&way))
    }

    /// Вода ряби в этот момент. `None` — её ещё нет.
    pub(crate) fn waves_at(&self, owner: (ClipId, EffectId), at: Time) -> Option<WaveFlow> {
        let way = self.way(at);
        let progress = self.progress(at);
        let layer = *progress.layout()?.waters.get(&owner)?;
        progress.waves(layer, at, self.bring(&way))
    }

    /// Последний ответ на вопрос. Ждать его нельзя: окно перерисуют, когда он придёт.
    fn asked(&self, clip: ClipId, topic: Topic, moments: Vec<Time>) -> Told<Answer> {
        // Рисованию места на процессоре не нужны: спрашивает о них только окно.
        if self.patience == Patience::Waits {
            return Told::NotReady;
        }
        let question = Question {
            clip,
            topic,
            moments,
        };
        let (answer, is_new) = self.course.answers.ask(question);
        if is_new {
            self.office.wonder(&self.course);
        }
        answer
    }
}

impl Bodies for Fallen {
    fn ride_at(&self, clip: ClipId, at: Time) -> Told<Ride> {
        let told = self.asked(clip, Topic::Ride, vec![at]);
        told.and_then(|answer| match answer {
            Answer::Rides(rides) => rides.into_iter().next().flatten(),
            _ => None,
        })
    }

    fn rings_at(&self, clip: ClipId, at: Time) -> Told<Rings> {
        let told = self.asked(clip, Topic::Rings, vec![at]);
        told.and_then(|answer| match answer {
            Answer::Rings(rings) => Some(rings).filter(|rings| !rings.is_empty()),
            _ => None,
        })
    }

    fn ends_at(&self, link: ClipId, at: Time) -> Told<[Option<MaskVector>; 2]> {
        let told = self.asked(link, Topic::Ends, vec![at]);
        told.and_then(|answer| match answer {
            Answer::Ends(ends) => Some(ends),
            _ => None,
        })
    }

    fn way_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        let told = self.asked(clip, Topic::Way, moments.to_vec());
        told.and_then(|answer| match answer {
            Answer::Way(way) => Some(way),
            _ => None,
        })
    }

    fn rides_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Ride>> {
        let question = Question {
            clip,
            topic: Topic::Track,
            moments: moments.to_vec(),
        };
        self.course.answers.ask(question.clone());
        self.office.wonder(&self.course);
        let told = self.course.answers.wait(&question);
        told.and_then(|answer| match answer {
            Answer::Rides(rides) => rides.into_iter().collect(),
            _ => None,
        })
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        self.with_patience(Patience::TakesWhatIsReady)
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        Some(self.with_patience(self.patience))
    }

    fn strikes_of(&self, clip: ClipId, within: TimeRange) -> Vec<Strike> {
        /// Столько шагов тело после удара молчит: отскок тут же ударил снова — это тот же удар.
        const QUIET: i64 = 6;
        let progress = self.progress(within.end());
        let Some(layout) = progress.layout() else {
            return Vec::new();
        };
        let Some(owner) = layout.owners.get(&clip) else {
            return Vec::new();
        };
        // Тело, которое упало с высоты всего кадра, ударяется так.
        let full = (2.0 * super::GRAVITY * Units::FRAME_HEIGHT).sqrt();
        let struck = owner.struck.iter().cloned();
        let mut last: Vec<_> = struck.map(|own| (own, i64::MIN)).collect();
        // Недавний удар до начала отрезка тоже заставляет молчать.
        let first = (step_at(within.start()).0 - QUIET).max(layout.first);
        let end = step_at(within.end()).0 + 1;
        let mut strikes = Vec::new();
        for number in first..end {
            let Some(hits) = progress.hits_at(number) else {
                break;
            };
            let at = moment_of(number);
            for hit in hits {
                let own = last
                    .iter_mut()
                    .find(|(own, _)| own.bodies.contains(&hit.body));
                let Some((own, before)) = own else {
                    continue;
                };
                let is_new = number.saturating_sub(*before) > QUIET;
                *before = number;
                if is_new && within.contains(at) {
                    strikes.push(Strike {
                        at,
                        place: layout.units.on_frame(hit.place),
                        force: hit.speed / full,
                        share: own.share,
                    });
                }
            }
        }
        strikes
    }

    fn basis(&self) -> Option<Basis> {
        self.course.progress().basis().cloned()
    }

    fn broken(&self) -> Option<Broken> {
        failure::broken(&self.course)
    }

    fn recounted(&self) -> u64 {
        self.course.progress().round()
    }

    fn is_source_whole(&self, go_on: &dyn Fn() -> bool) -> bool {
        /// Тела собирают не мгновенно, а откуда возьмут ленту, видно только потом.
        const LOOKS_EVERY: Duration = Duration::from_millis(20);
        let kept = loop {
            let progress = self.course.progress();
            if progress.layout().is_some() || progress.is_over() {
                break progress.kept().cloned();
            }
            drop(progress);
            if !go_on() {
                return true;
            }
            std::thread::sleep(LOOKS_EVERY);
        };
        // Посчитанному здесь файл ни к чему.
        let checked = kept.map(|kept| kept.is_whole(&|| !go_on()));
        match checked {
            None | Some(Ok(_)) => true,
            Some(Err(error)) => {
                eprintln!("Закреплённая физика не сошлась: {error}");
                // Негодным файл уже назван, и расчёт заметит это сам, но только если его разбудят.
                self.office.wonder(&self.course);
                false
            }
        }
    }

    fn is_ready_until(&self, at: Time) -> bool {
        self.course.progress().covers(at)
    }

    fn readiness(&self) -> Option<Readiness> {
        let progress = self.course.progress();
        let layout = progress.layout()?;
        Some(Readiness {
            start: moment_of(layout.first + 1),
            ready: progress.ready()?,
            end: moment_of(layout.last),
        })
    }
}
