//! Вода, песок и снег: из клипов вещества получаются сетка, крупинки и запись каждого шага.
//!
//! Процессор знает, сколько крупинок появилось и откуда, а где они — нет: места лежат на ленте в видеопамяти.
use super::{
    Units,
    actor::{Actor, Stand, moment_of},
    cast::{Cast, CastBody},
    limp::{Link, Owner},
};
use crate::{
    model::{
        ids::ClipId,
        physics::{ComesFrom, HoldingEdges, MatterKind, Physics, PhysicsKnob as Knob},
        settings::FrameSize,
        time::Time,
    },
    plan::{Purpose, track::PlaybackClip},
};
use essence::Mark;
use physics::{Basin, Build, Form, Hold, Laid, Source, Stuff};
use std::{ops::Range, sync::Arc};

/// На сколько единиц сетка заходит за край кадра: четверть его высоты. Дальше вещества нет: оттуда на картинку оно уже
/// не вернётся, а считать его пришлось бы.
const BEYOND_FRAME: f32 = Units::FRAME_HEIGHT / 4.0;
/// Больше крупинок в мире не бывает: это защита памяти. Кому их не хватает, тот получает крупинки крупнее, а не меньше
/// вещества.
const MOST_GRAINS: usize = 400_000;
/// Место в памяти берут такими кусками: удлинённому клипу обычно хватает прежнего, и начало расчёта остаётся годным.
const GRAINS_TOGETHER: usize = 16_384;
/// Мелких шагов в шаге не больше: с густым веществом на мелкой сетке их понадобились бы сотни.
const MOST_SHARES: u32 = 128;
/// Во сколько раз крупнее клетка черновика: крупинок становится вчетверо меньше, а мелких шагов — вдвое.
pub(super) const DRAFT: f32 = 0.5;
/// С такой скоростью, единиц в секунду, по веществу идёт толчок. Быстрее — оно меньше сжимается, но считать его дольше.
const SOUND: f32 = 40.0;
const STEPS_PER_SECOND: f64 = physics::STEPS_PER_SECOND as f64;

/// Вещество одного клипа вместе с кусками, на которые его разрезали.
pub(super) struct Pour {
    link: Link,
    kind: MatterKind,
    /// Группа, по которой решают, сквозь что оно проходит.
    pub(super) group: usize,
    /// Какие крупинки мира его.
    pub(super) grains: Range<usize>,
    /// Сколько их появилось к концу каждого шага мира.
    poured: Arc<[u32]>,
    from: Spring,
    /// Тело предмета, чью форму оно берёт.
    object: Option<usize>,
}

essence::essence! {
    struct Pour { grains, object, from }
    apart {
        link: "как оно льётся, записано в шагах",
        kind: "какое оно, записано в шагах",
        group: "следует из места среди остальных",
        poured: "сколько его появилось, записано в шагах",
    }
}

/// Откуда вещество берётся. Длины — в единицах расчёта.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Spring {
    Stream,
    Box {
        sides: [f32; 2],
        row: u32,
    },
    Form {
        form: usize,
        corner: [f32; 2],
        sides: [f32; 2],
        row: u32,
        /// Заливают ли предмет понемногу и держит ли он вещество в себе.
        is_vessel: bool,
    },
}

essence::essence! {
    enum Spring { Stream, Box { sides, row }, Form { form, corner, sides, row, is_vessel } }
}

/// Сколько вещества выльется и как его раскладывать.
struct Amount {
    poured: Vec<u32>,
    from: Spring,
}

/// Вещество клипа глазами рисования.
pub(super) struct PourView {
    pub(super) grains: Range<usize>,
    pub(super) poured: Arc<[u32]>,
    /// Шаг, на котором вещество лежит уже готовым. `None` — оно вытекает понемногу.
    pub(super) stands_from: Option<i64>,
}

impl Pour {
    pub(super) fn ids(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.link.ids()
    }

    pub(super) fn physics(&self) -> Option<&Physics> {
        self.link.physics()
    }

    /// Шаги, на которых вещество есть.
    pub(super) fn steps(&self) -> Range<i64> {
        self.link.steps()
    }

    pub(super) fn view(&self) -> PourView {
        PourView {
            grains: self.grains.clone(),
            poured: self.poured.clone(),
            stands_from: (self.from != Spring::Stream).then(|| self.link.steps().start),
        }
    }

    /// Держит ли это вещество в себе такое тело.
    pub(super) fn is_held_in(&self, body: usize) -> bool {
        let is_vessel = matches!(self.from, Spring::Form { is_vessel, .. } if is_vessel);
        is_vessel && self.object == Some(body)
    }

    pub(super) const fn object(&self) -> Option<usize> {
        self.object
    }

    /// Запись вещества на шаге `number`. `first` — первый шаг мира.
    pub(super) fn stuff(&self, cast: &Cast, number: i64, first: i64) -> Stuff {
        let at = moment_of(number);
        let shown = self.link.shown_at(at);
        let clip = shown.unwrap_or(self.link.first());
        let physics = clip.physics().cloned().unwrap_or_default();
        let own = Mix::of(self.kind, &physics, clip.local_time(at));
        let ends = [number - 1, number].map(|step| {
            let place = usize::try_from(step - first).ok();
            let count = place.and_then(|place| self.poured.get(place.min(self.poured.len() - 1)));
            self.grains.start + count.map_or(0, |count| *count as usize)
        });
        let stands = [number, number + 1].map(|step| self.stand(clip, cast, step));
        Stuff {
            build: own.build,
            edges: match physics.edges() {
                HoldingEdges::Bottom => [true, false, false, false],
                HoldingEdges::All => [true; 4],
                HoldingEdges::None => [false; 4],
            },
            weight: own.weight,
            sound: SOUND,
            thickness: own.thickness,
            grip: own.grip,
            lively: own.lively,
            windage: physics.number_at(Knob::Air, clip.local_time(at)) / 100.0,
            sticky: own.sticky,
            grains: ends[0]..ends[1],
            source: self.source(&physics, clip.local_time(at), cast.units),
            stands: stands.map(|(hold, _)| hold),
            sizes: stands.map(|(_, size)| size),
            seed: physics.number_at(Knob::Pattern, Time::ZERO).max(0.0) as u32,
            vessel: self.object.filter(|body| self.is_held_in(*body)),
            is_gone: number >= self.link.steps().end,
        }
    }

    fn source(&self, physics: &Physics, local: Time, units: Units) -> Source {
        match self.from {
            Spring::Stream => {
                let number = |knob| units.length(physics.number_at(knob, local));
                Source::Spout {
                    width: number(Knob::JetWidth) * physics.number_at(Knob::Flow, local) / 100.0,
                    speed: number(Knob::JetSpeed),
                }
            }
            Spring::Box { sides, row } => Source::Box {
                sides,
                laid: Laid::Rows(row),
            },
            Spring::Form {
                form,
                corner,
                sides,
                row,
                is_vessel,
            } => Source::Form {
                form,
                corner,
                sides,
                laid: if is_vessel {
                    Laid::Rising {
                        row,
                        born: self.grains.start,
                    }
                } else {
                    Laid::Rows(row)
                },
            },
        }
    }

    fn stand(&self, clip: &PlaybackClip, cast: &Cast, step: i64) -> (Hold, f32) {
        let is_stream = self.from == Spring::Stream;
        stand_of_source((clip, self.object, is_stream), cast, step)
    }
}

/// Где источник вещества или дыма в начале шага и во сколько раз он больше. Струя смотрит туда, куда её направили.
pub(super) fn stand_of_source(
    (clip, object, is_stream): (&PlaybackClip, Option<usize>, bool),
    cast: &Cast,
    step: i64,
) -> (Hold, f32) {
    if let Some(body) = object.and_then(|body| cast.bodies.get(body)) {
        return stand_of_body(body, cast, step);
    }
    let at = moment_of(step);
    let (hold, size) = Stand::of_clip(clip, at).hold([0.0; 2], cast.units);
    if !is_stream {
        return (hold, size);
    }
    let physics = clip.physics();
    let aim = physics.map_or(0.0, |own| own.number_at(Knob::Aim, clip.local_time(at)));
    let turn = hold.turn + aim.to_radians();
    (Hold { turn, ..hold }, size)
}

/// Считают ли этот клип вчерне.
pub(super) fn is_draft(physics: &Physics, purpose: Purpose) -> bool {
    purpose == Purpose::Editing && physics.is_draft_while_editing()
}

fn stand_of_body(body: &CastBody, cast: &Cast, step: i64) -> (Hold, f32) {
    let stands = cast.actors[body.actor].stands_before(step);
    let stand = stands.get(body.part);
    stand.map_or((Hold::default(), 1.0), |stand| {
        stand.hold(body.middle, cast.units)
    })
}

/// Свойства вещества в числах расчёта.
struct Mix {
    build: Build,
    weight: f32,
    thickness: f32,
    grip: f32,
    lively: f32,
    sticky: f32,
}

impl Mix {
    /// Обычная вода вдвое тяжелее обычного предмета: он плавает, погрузившись наполовину.
    const WATER: f32 = 2.0;
    /// Мокрый снег рыхлый и легче предметов.
    const SNOW: f32 = 0.8;
    /// Вязкость воды и мёда, квадратных единиц в секунду. Плоская вода без брызг в глубину скакала бы выше настоящей, поэтому
    /// спокойную тормозит ещё и `CALM`.
    const THIN: f32 = 0.03;
    const CALM: f32 = 0.18;
    const THICK: f32 = 1.3;
    /// Упругость, при которой ручка «Firmness» стоит на своём обычном месте.
    const USUAL_FIRMNESS: f32 = 0.4;

    fn of(kind: MatterKind, physics: &Physics, local: Time) -> Self {
        let share = |knob| physics.number_at(knob, local) / 100.0;
        let firm = share(Knob::Firmness) / Self::USUAL_FIRMNESS;
        let grip = share(Knob::Grip);
        let water = Self {
            build: Build::Liquid,
            weight: Self::WATER * share(Knob::Density),
            thickness: Self::THIN * share(Knob::Thickness)
                + Self::CALM * (1.0 - share(Knob::Splash)).max(0.0),
            grip: 0.0,
            lively: 0.02 + 0.93 * share(Knob::Splash),
            sticky: 0.8,
        };
        match kind {
            // Дым сюда не попадает: его считают клетками, а не крупинками (`super::gas`).
            MatterKind::Water | MatterKind::Smoke | MatterKind::Fire => water,
            MatterKind::Honey => Self {
                thickness: Self::THICK * share(Knob::Thickness),
                lively: 0.05,
                sticky: 0.9,
                ..water
            },
            MatterKind::Jelly => Self {
                build: Build::Springy { shear: 0.2 * firm },
                thickness: 0.0,
                grip,
                lively: 0.5,
                sticky: 0.0,
                ..water
            },
            MatterKind::Clay => Self {
                build: Build::Plastic {
                    shear: 0.3,
                    hold: 0.04 * firm,
                },
                thickness: 0.0,
                grip,
                lively: 0.2,
                sticky: 0.0,
                ..water
            },
            MatterKind::Sand => Self {
                build: Build::Sand {
                    shear: 0.5,
                    slope: physics.number_at(Knob::Slope, local).to_radians(),
                },
                thickness: 0.0,
                // Песок цепляется за опору сильнее, чем скользит по самому себе: иначе куча расползалась бы целиком.
                grip: 1.5 * grip,
                lively: 0.2,
                sticky: 0.0,
                ..water
            },
            MatterKind::Snow => Self {
                build: Build::Snow {
                    shear: 0.45,
                    crush: 0.03,
                    split: 0.015,
                    harden: 10.0 * firm,
                },
                weight: Self::SNOW * share(Knob::Density),
                thickness: 0.0,
                grip,
                lively: 0.9,
                sticky: 0.0,
            },
        }
    }
}

impl Cast {
    /// Добавляет вещество, когда все тела уже на местах. `span` — первый и последний шаг мира.
    pub(super) fn add_matter(
        &mut self,
        links: Vec<Link>,
        (frame, purpose): (FrameSize, Purpose),
        span: (i64, i64),
    ) {
        let flows = links.into_iter().filter_map(|link| {
            let kind = link.physics()?.matter()?;
            Some((link, kind))
        });
        let flows: Vec<_> = flows
            .map(|(link, kind)| {
                let object = self.body_for(&link);
                (link, kind, object)
            })
            .collect();
        let details = flows.iter().filter_map(|(link, ..)| link.physics());
        let details = details.map(|own| {
            let share = if is_draft(own, purpose) { DRAFT } else { 1.0 };
            own.number_at(Knob::Detail, Time::ZERO) * share
        });
        let Some(detail) = details.reduce(f32::max) else {
            return;
        };
        let mut cell = Units::FRAME_HEIGHT / detail.max(1.0);
        let mut amounts = self.amounts(&flows, cell, span);
        let total = |amounts: &[Amount]| amounts.iter().map(Amount::whole).sum::<usize>();
        while total(&amounts) > MOST_GRAINS {
            // Крупинка вдвое шире занимает место четырёх.
            let extra = total(&amounts) as f32 / MOST_GRAINS as f32;
            cell *= extra.sqrt().max(1.01);
            amounts = self.amounts(&flows, cell, span);
        }
        let mut next = 0;
        for ((link, kind, object), amount) in flows.into_iter().zip(amounts) {
            let grains = next..next + amount.whole();
            next = grains.end;
            let group = self.new_group(Owner::Matter(self.pours.len()));
            self.pours.push(Pour {
                link,
                kind,
                group,
                grains,
                poured: amount.poured.into(),
                from: amount.from,
                object,
            });
        }
        let shares = self.shares(cell, span);
        self.basin = Some(basin_of(
            frame,
            self.units,
            (cell, shares),
            next,
            &self.pours,
        ));
    }

    /// Тело предмета, который назвали источником или сосудом.
    pub(super) fn body_for(&self, link: &Link) -> Option<usize> {
        let physics = link.physics()?;
        let grip = physics.grips()[0].as_ref();
        let grip = grip.filter(|_| physics.comes_from().needs_object())?;
        let is_own = |actor: &Actor| {
            actor.gives_form(physics.comes_from())
                && actor.ids().any(|own| grip.pieces.contains(&own))
        };
        let mut bodies = self.bodies.iter();
        bodies.position(|body| is_own(&self.actors[body.actor]))
    }

    fn amounts(
        &self,
        flows: &[(Link, MatterKind, Option<usize>)],
        cell: f32,
        span: (i64, i64),
    ) -> Vec<Amount> {
        let flows = flows.iter();
        flows
            .map(|(link, _, object)| self.amount(link, *object, cell, span))
            .collect()
    }

    fn amount(
        &self,
        link: &Link,
        object: Option<usize>,
        cell: f32,
        (first, last): (i64, i64),
    ) -> Amount {
        let steps = link.steps();
        let clip = link.first();
        let physics = clip.physics().cloned().unwrap_or_default();
        let from = physics.comes_from();
        // Крупинки в покое стоят через полклетки.
        let pitch = cell / 2.0;
        let lattice = |sides: [f32; 2], size: f32| sides.map(|side| (side * size / pitch) as u32);
        let start = steps.start;
        let at_once =
            |count: u32| (first..last).map(move |step| if step < start { 0 } else { count });
        match (from, object.and_then(|body| self.bodies.get(body))) {
            (ComesFrom::Stream, _) => Amount {
                poured: self.streamed(link, cell, (first, last)),
                from: Spring::Stream,
            },
            (ComesFrom::Box, _) => {
                let sides = self
                    .units
                    .point(physics.vector_at(Knob::BoxSides, Time::ZERO));
                let size = Stand::of_clip(clip, moment_of(steps.start));
                let (_, size) = size.hold([0.0; 2], self.units);
                let [row, rows] = lattice(sides, size);
                Amount {
                    poured: at_once(row * rows).collect(),
                    from: Spring::Box { sides, row },
                }
            }
            (ComesFrom::Object | ComesFrom::Fills, Some(body)) => {
                let form = body.living.as_ref().and_then(|own| own.at(steps.start));
                let form = form.map_or(body.form, |own| own.between[0]);
                let [low, high] = self.forms.get(form).map(Form::bounds).unwrap_or_default();
                let sides = [0, 1].map(|axis| (high[axis] - low[axis]).max(0.0));
                let (_, size) = stand_of_body(body, self, steps.start);
                let [row, rows] = lattice(sides, size);
                let is_vessel = from == ComesFrom::Fills;
                let count = f64::from(row) * f64::from(rows);
                let number = |knob| f64::from(physics.number_at(knob, Time::ZERO));
                let level = number(Knob::FillLevel) / 100.0;
                let fills = (number(Knob::FillTime) * STEPS_PER_SECOND).max(1.0);
                let rising = |step: i64| {
                    let part = ((step + 1 - steps.start) as f64 / fills).clamp(0.0, 1.0);
                    (count * level * part) as u32
                };
                Amount {
                    poured: if is_vessel {
                        (first..last).map(rising).collect()
                    } else {
                        at_once(row * rows).collect()
                    },
                    from: Spring::Form {
                        form,
                        corner: low,
                        sides,
                        row,
                        is_vessel,
                    },
                }
            }
            // Предмет ещё не выбрали: и вещества нет.
            (ComesFrom::Object | ComesFrom::Fills, None) => Amount {
                poured: at_once(0).collect(),
                from: Spring::Stream,
            },
        }
    }

    /// Сколько крупинок вылетело из источника к концу каждого шага: по ширине струи и её скорости.
    fn streamed(&self, link: &Link, cell: f32, (first, last): (i64, i64)) -> Vec<u32> {
        let steps = link.steps();
        let grain = f64::from(Basin::grain_area(cell));
        let mut area = 0.0;
        let counts = (first..last).map(|step| {
            let at = moment_of(step);
            let clip = link.shown_at(at).filter(|_| steps.contains(&step));
            if let Some((clip, physics)) = clip.and_then(|clip| Some((clip, clip.physics()?))) {
                let local = clip.local_time(at);
                let length = |knob| self.units.length(physics.number_at(knob, local)).max(0.0);
                let (_, size) = Stand::of_clip(clip, at).hold([0.0; 2], self.units);
                let open = physics.number_at(Knob::Flow, local).max(0.0) / 100.0;
                let flow = length(Knob::JetWidth) * size * open * length(Knob::JetSpeed);
                area += f64::from(flow) / STEPS_PER_SECOND;
            }
            (area / grain) as u32
        });
        counts.collect()
    }

    /// Сколько мелких шагов нужно самому требовательному веществу.
    fn shares(&self, cell: f32, (first, last): (i64, i64)) -> u32 {
        let thickest = self.pours.iter().flat_map(|pour| {
            (first..last).filter_map(move |step| {
                let at = moment_of(step);
                let clip = pour.link.shown_at(at)?;
                let own = Mix::of(pour.kind, clip.physics()?, clip.local_time(at));
                Some(own.thickness)
            })
        });
        let thickest = thickest.fold(0.0, f32::max);
        Basin::shares_for(cell, SOUND)
            .max(Basin::shares_for_thickness(cell, thickest))
            .min(MOST_SHARES)
    }

    /// Записи всего вещества на шаге.
    pub(super) fn stuffs(&self, number: i64, first: i64) -> Vec<Stuff> {
        let pours = self.pours.iter();
        pours.map(|pour| pour.stuff(self, number, first)).collect()
    }

    /// Сколько в мире мест под крупинки.
    pub(super) fn grains(&self) -> usize {
        self.basin.as_ref().map_or(0, |basin| basin.grains)
    }

    pub(super) fn note_matter(&self, mark: &mut Mark) {
        mark.tell(&self.basin);
        mark.tell(&self.pours);
    }
}

impl Amount {
    fn whole(&self) -> usize {
        self.poured.last().map_or(0, |count| *count as usize)
    }
}

fn basin_of(
    frame: FrameSize,
    units: Units,
    (cell, shares): (f32, u32),
    grains: usize,
    pours: &[Pour],
) -> Basin {
    let half = [frame.width(), frame.height()].map(|side| units.length(side as f32 / 2.0));
    Basin {
        corner: half.map(|half| -half - BEYOND_FRAME),
        cell,
        // Два узла в запас: крупинке у самого края нужны соседние.
        size: half.map(|half| ((half + BEYOND_FRAME) * 2.0 / cell).ceil() as u32 + 2),
        shares,
        grains: grains.max(1).next_multiple_of(GRAINS_TOGETHER),
        clips: pours.iter().map(|pour| pour.group).collect(),
    }
}
