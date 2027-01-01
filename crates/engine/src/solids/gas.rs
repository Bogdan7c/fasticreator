//! Дым и огонь: из клипов газа получаются сетка воздуха и запись каждого шага.
//!
//! Процессор знает, откуда дым идёт, а где он сейчас — нет: картинка лежит на ленте в видеопамяти.
use super::{
    Units,
    actor::{moment_of, step_at},
    cast::Cast,
    limp::{Link, Owner},
    matter::{Pour, is_draft, stand_of_source},
    waves::Water,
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
use physics::{Air, Gas, GasSource};

/// Насколько сетка воздуха шире кадра: за краем дым ещё немного живёт, иначе у самого края он бы ломался.
const WIDER: f32 = 1.2;
/// Ускорение, с которым тёплый воздух поднимает обычный дым и обычное пламя, единиц в секунду за секунду.
const SMOKE_RISES: f32 = 7.0;
const FIRE_RISES: f32 = 26.0;
/// Сколько жара уходит за секунду: дым остывает не спеша, пламя — за доли секунды.
const SMOKE_COOLS: f32 = 0.6;
const FIRE_COOLS: f32 = 5.0;
/// Сколько копоти даёт обычное пламя и насколько оно раздвигает воздух.
const FUMES: f32 = 0.85;
const SWELLS: f32 = 1.5;

/// Дым одного клипа вместе с кусками, на которые его разрезали.
pub(super) struct Puff {
    link: Link,
    kind: MatterKind,
    /// Группа, по которой решают, сквозь что он проходит.
    pub(super) group: usize,
    /// Тело предмета, от которого дым идёт.
    object: Option<usize>,
}

essence::essence! {
    struct Puff { object, kind }
    apart {
        link: "как он идёт, записано в шагах",
        group: "следует из места среди остальных",
    }
}

/// Дым клипа глазами рисования.
pub(super) struct PuffView {
    /// Который это слой ленты.
    pub(super) layer: usize,
    pub(super) burns: bool,
    /// Шаг, на котором дым уже стоит весь. `None` — он идёт понемногу.
    pub(super) stands_from: Option<i64>,
}

/// С какого шага дым начинают считать: раньше клипа, чтобы первый его кадр не был пустым.
pub(super) fn warms_from(link: &Link) -> i64 {
    let start = link.steps().start;
    let physics = link.physics();
    let gas = physics.filter(|own| own.matter().is_some_and(MatterKind::is_gas));
    gas.filter(|own| !own.gives_once()).map_or(start, |own| {
        let seconds = own.number_at(Knob::WarmUp, Time::ZERO).max(0.0);
        start - (seconds * physics::STEPS_PER_SECOND as f32).round() as i64
    })
}

impl Puff {
    pub(super) fn ids(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.link.ids()
    }

    pub(super) fn physics(&self) -> Option<&Physics> {
        self.link.physics()
    }

    pub(super) fn view(&self, layer: usize) -> PuffView {
        let is_whole = self.physics().is_some_and(Physics::gives_once);
        PuffView {
            layer,
            burns: self.kind == MatterKind::Fire,
            stands_from: is_whole.then(|| self.link.steps().start),
        }
    }

    fn gas(&self, cast: &Cast, number: i64) -> Gas {
        let steps = self.link.steps();
        // Пока клип ещё не начался, источник стоит там, где начнёт.
        let shown = number.max(steps.start);
        let at = moment_of(shown);
        let clip = self.link.shown_at(at).unwrap_or(self.link.first());
        let physics = clip.physics().cloned().unwrap_or_default();
        let local = clip.local_time(at);
        let share = |knob| physics.number_at(knob, local) / 100.0;
        let is_open = if physics.gives_once() {
            number == steps.start
        } else {
            number < steps.end && self.has_source(&physics)
        };
        let flow = if is_open {
            share(Knob::GasFlow).max(0.0)
        } else {
            0.0
        };
        let stands = [number, number + 1].map(|step| self.stand(clip, cast, step.max(steps.start)));
        let common = Gas {
            edges: match physics.edges() {
                HoldingEdges::Bottom => [true, false, false, false],
                HoldingEdges::All => [true; 4],
                HoldingEdges::None => [false; 4],
            },
            source: self.source(clip, &physics, (cast, shown)),
            stands: stands.map(|(hold, _)| hold),
            sizes: stands.map(|(_, size)| size),
            carrier: self.object,
            soot: flow,
            heat: flow.min(1.0),
            rise: 0.0,
            sink: 0.0,
            swirl: share(Knob::Swirls),
            lasts: physics.number_at(Knob::Lasts, local),
            cools: SMOKE_COOLS,
            fumes: 0.0,
            swells: 0.0,
            windage: share(Knob::Air),
            burns: false,
            relights: None,
            seed: physics.number_at(Knob::Pattern, Time::ZERO).max(0.0) as u32,
            is_gone: number >= steps.end,
        };
        if self.kind == MatterKind::Fire {
            let height = share(Knob::FlameHeight).max(0.01);
            return Gas {
                soot: 0.0,
                // Больше горит — жарче и выше. Корень держит пламя в разумных пределах: ручка идёт до тысячи процентов.
                heat: if flow > 1.0 { flow.sqrt() } else { flow },
                // Выше — значит и горит дольше, и летит быстрее.
                rise: FIRE_RISES * height.sqrt(),
                cools: FIRE_COOLS / height,
                fumes: FUMES * share(Knob::Fumes),
                swells: SWELLS,
                burns: true,
                relights: physics
                    .flag(Knob::Quenched)
                    .then(|| physics.number_at(Knob::Relights, local)),
                ..common
            };
        }
        let rise = share(Knob::Rise);
        Gas {
            rise: SMOKE_RISES * rise.max(0.0),
            // Тяжёлый дым тянет вниз сам, а не жаром: он не остывает и стелется, пока не рассеется.
            sink: SMOKE_RISES * (-rise).max(0.0),
            ..common
        }
    }

    /// Предмет ещё не выбрали — и дыма нет.
    fn has_source(&self, physics: &Physics) -> bool {
        !physics.comes_from().needs_object() || self.object.is_some()
    }

    fn source(
        &self,
        clip: &PlaybackClip,
        physics: &Physics,
        (cast, step): (&Cast, i64),
    ) -> GasSource {
        let length = |knob| {
            let local = clip.local_time(moment_of(step));
            cast.units.length(physics.number_at(knob, local))
        };
        if let Some(body) = self.object.and_then(|body| cast.bodies.get(body)) {
            // У вырезанного человека форма на каждом кадре своя.
            let living = body.living.as_ref().and_then(|own| own.at(step));
            return GasSource::Form {
                form: living.map_or(body.form, |own| own.between[0]),
            };
        }
        if physics.comes_from() == ComesFrom::Box {
            let sides = physics.vector_at(Knob::BoxSides, Time::ZERO);
            return GasSource::Box {
                sides: cast.units.point(sides),
            };
        }
        GasSource::Spout {
            width: length(Knob::JetWidth),
            speed: length(Knob::JetSpeed),
        }
    }

    fn stand(&self, clip: &PlaybackClip, cast: &Cast, step: i64) -> (physics::Hold, f32) {
        let is_stream = clip
            .physics()
            .is_some_and(|own| own.comes_from() == ComesFrom::Stream);
        stand_of_source((clip, self.object, is_stream), cast, step)
    }
}

impl Cast {
    /// Добавляет дым и огонь, когда все тела уже на местах.
    pub(super) fn add_gas(&mut self, links: Vec<Link>, (frame, purpose): (FrameSize, Purpose)) {
        let mut detail: Option<f32> = None;
        for link in links {
            let Some((physics, kind)) = link.physics().and_then(|own| Some((own, own.matter()?)))
            else {
                continue;
            };
            let share = if is_draft(physics, purpose) {
                super::matter::DRAFT
            } else {
                1.0
            };
            let own = physics.number_at(Knob::Detail, Time::ZERO) * share;
            detail = Some(detail.map_or(own, |known| known.max(own)));
            let object = self.body_for(&link);
            let group = self.new_group(Owner::Gas(self.puffs.len()));
            self.puffs.push(Puff {
                link,
                kind,
                group,
                object,
            });
        }
        let clips = self.puffs.iter().map(|puff| puff.group).collect();
        self.air = detail.map(|detail| air_of(frame, self.units, detail, clips));
    }

    /// Записи всего дыма на шаге.
    pub(super) fn gases(&self, number: i64) -> Vec<Gas> {
        self.puffs
            .iter()
            .map(|puff| puff.gas(self, number))
            .collect()
    }

    /// Шаг, на котором мир откроется, если пока в нём одни дым и рябь, да и те ещё только разгоняются.
    pub(super) fn opens_after(&self, number: i64) -> Option<i64> {
        let puffs = self.puffs.iter().map(|puff| &puff.link);
        let warming = puffs
            .clone()
            .map(|link| warms_from(link)..link.steps().start);
        let mut warming = warming.chain(self.waters.iter().map(Water::warming));
        if !warming.any(|warming| warming.contains(&number)) {
            return None;
        }
        let bodies = self.actors.iter();
        let bodies = bodies.filter_map(|actor| Some(actor.released()?..step_at(actor.end()?).0));
        let ropes = self.links.iter().filter(|link| link.is_rope());
        let others = ropes
            .map(Link::steps)
            .chain(self.pours.iter().map(Pour::steps));
        let flows = puffs
            .map(Link::steps)
            .chain(self.waters.iter().map(Water::lives));
        let mut opens = i64::MAX;
        for lives in bodies.chain(others).chain(flows) {
            if lives.contains(&number) {
                return None;
            }
            if lives.start > number {
                opens = opens.min(lives.start);
            }
        }
        Some(opens)
    }

    pub(super) fn note_gas(&self, mark: &mut Mark) {
        mark.tell(&self.air);
        mark.tell(&self.puffs);
    }
}

fn air_of(frame: FrameSize, units: Units, detail: f32, clips: Vec<usize>) -> Air {
    let grid = FrameGrid::around(frame, units, (detail, Air::TOGETHER));
    Air {
        corner: grid.corner,
        cell: grid.cell,
        size: grid.size,
        shown: grid.shown.map(|side| side.map(|side| side * Air::FINER)),
        clips,
    }
}

/// Сетка, посреди которой стоит кадр.
pub(super) struct FrameGrid {
    pub(super) corner: [f32; 2],
    pub(super) cell: f32,
    pub(super) size: [u32; 2],
    /// Первая клетка в кадре и сколько их там.
    pub(super) shown: [[u32; 2]; 2],
}

impl FrameGrid {
    /// `detail` — клеток в высоте кадра, а стороны сетки кратны `together`, чётному числу.
    pub(super) fn around(frame: FrameSize, units: Units, (detail, together): (f32, u32)) -> Self {
        let cell = Units::FRAME_HEIGHT / detail.max(1.0);
        // Чётное число клеток в кадре: тогда и поля с обеих сторон одинаковые.
        let seen = [frame.width(), frame.height()].map(|side| {
            let cells = (units.length(side as f32) / cell).ceil().max(1.0) as u32;
            cells.next_multiple_of(2)
        });
        let size = seen.map(|side| ((side as f32 * WIDER) as u32 + 2).next_multiple_of(together));
        let margin = [0, 1].map(|axis| (size[axis] - seen[axis]) / 2);
        Self {
            corner: size.map(|side| -(side as f32) * cell / 2.0),
            cell,
            size,
            shown: [margin, seen],
        }
    }
}
