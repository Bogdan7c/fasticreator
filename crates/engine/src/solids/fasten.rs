//! За что держатся верёвки, пружины и шарниры: из точек на клипах получаются связи между телами мира.
use super::{
    actor::{Actor, moment_of},
    cast::{Cast, Strip},
    limp::{Asides, BondSource, Bundle, BundleKind, Link, Owner, Strand},
};
use crate::model::{ids::ClipId, mask::MaskVector, physics::Grip};
use physics::{End, Tie, TieKind};

/// Точка картинки, за которую держится связь. Где она на каждом шаге, знает сам клип связи.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum AnchorSource {
    LinkEnd {
        link: usize,
        end: usize,
        aside: MaskVector,
    },
    Joint(usize),
}

/// Чем кончается прядь или пружина.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Ending {
    /// Висит сама по себе.
    Loose,
    Picture,
    Body(Grasp),
}

/// Точка тела: от его центра тяжести, в точках формы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grasp {
    pub(super) body: usize,
    pub(super) arm: [f32; 2],
    /// Сколько от точки до узелка, который за неё отвечает.
    far: f32,
    actor: usize,
    group: usize,
}

/// Дальше этого от узелка, в единицах расчёта, предмета уже нет.
const KNOT_REACH: f32 = 0.4;

/// Поворот точки на `turn` радиан.
pub(super) fn turned([x, y]: [f32; 2], turn: f32) -> [f32; 2] {
    let (sin, cos) = turn.sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

impl Cast {
    /// Верёвка: пряди ложатся среди тел, а концы их связей — на то, за что они держатся.
    pub(super) fn tie_rope(&mut self, number: usize, rope: &Link, strands: Vec<Strand>) {
        if strands.is_empty() {
            return;
        }
        let group = self.new_group(Owner::Rope(number));
        for Strand { bundle, asides } in strands {
            let ends = [0, 1].map(|end| self.ending(rope, (end, asides[end])));
            for ending in ends {
                self.keep_apart(group, ending);
            }
            self.lay_strand(bundle, group, (ends, asides), number);
        }
    }

    /// Где пройдёт каждая прядь. Пучок шире предмета, на котором висит, сужается к месту крепления: ни одна прядь не
    /// кончается в воздухе.
    pub(super) fn asides_of(&self, rope: &Link) -> Vec<Asides> {
        /// Столько раз делят отрезок пополам, когда ищут край предмета: точнее сотой доли пучка глаз не видит.
        const HALVINGS: usize = 7;
        let asides = rope.strands();
        let touches = |end: usize, share: f32| {
            asides
                .iter()
                .all(|aside| match self.ending(rope, (end, aside.times(share))) {
                    Ending::Body(grasp) => self.is_touching(&grasp),
                    Ending::Loose | Ending::Picture => true,
                })
        };
        let shares = [0, 1].map(|end| {
            if touches(end, 1.0) {
                return 1.0;
            }
            let mut sides = [0.0, 1.0];
            for _ in 0..HALVINGS {
                let middle = (sides[0] + sides[1]) / 2.0;
                sides[usize::from(!touches(end, middle))] = middle;
            }
            sides[0]
        });
        let strands = asides.iter();
        strands
            .map(|aside| shares.map(|share| aside.times(share)))
            .collect()
    }

    /// То же, что [`Self::is_inside`], но самый край тоже считается: верёвку часто крепят прямо за него.
    fn is_touching(&self, grasp: &Grasp) -> bool {
        /// На столько к середине тела сдвигают точку, стоящую на краю.
        const INWARDS: f32 = 0.95;
        self.is_inside(&Grasp {
            arm: grasp.arm.map(|side| side * INWARDS),
            ..*grasp
        })
    }

    fn lay_strand(
        &mut self,
        bundle: Bundle,
        group: usize,
        (ends, asides): ([Ending; 2], Asides),
        link: usize,
    ) {
        let BundleKind::Rope { links, length } = bundle.kind else {
            return;
        };
        let bond = self.bonds.of(BondSource::Rope(link));
        let first = self.next_body();
        let [start, finish] = [0, 1].map(|end| {
            let other = self.end_of(ends[end], (link, end, asides[end]))?;
            let knot = if end == 0 {
                first
            } else {
                first + bundle.knots.len() - 1
            };
            // Крайним звеном владеет узелок, а не предмет: на одном предмете может висеть сотня прядей.
            Some(Tie {
                body: knot,
                arm: [0.0; 2],
                other,
                kind: TieKind::Holds,
                length,
                bond,
            })
        });
        let mut strip = Strip::of(&bundle, group, first);
        (strip.ends, strip.asides) = (ends, asides);
        let chain = self.ties.len();
        // Звенья идут подряд от конца к концу: так верёвка решается вся сразу.
        let is_held = usize::from(start.is_some());
        if let Some(tie) = start {
            self.add_tie(tie, Some(0), &mut strip);
        }
        let (own, others) = bundle.ties.split_at(links);
        for thread in own {
            self.add_tie(strip.moved(thread.tie), thread.gap, &mut strip);
        }
        if let Some(tie) = finish {
            self.add_tie(tie, Some(is_held + links), &mut strip);
        }
        strip.chain = chain..self.ties.len();
        for thread in others {
            self.add_tie(strip.moved(thread.tie), None, &mut strip);
        }
        self.lay(bundle, strip);
    }

    /// Пружина: одна связь между двумя концами.
    pub(super) fn tie_spring(&mut self, number: usize, spring: &Link) {
        let start = moment_of(spring.steps().start);
        let still = MaskVector::ZERO;
        let ends = [0, 1].map(|end| self.ending(spring, (end, still)));
        self.spring_ends.push((number, ends));
        let [from, to] = [0, 1].map(|end| spring.end_at(end, start, still));
        let length = self.units.length(to.minus(from).length());
        let bond = BondSource::Spring(number);
        self.tie_pair(ends, length, bond, |cast, end| {
            cast.end_of(ends[end], (number, end, still))
        });
    }

    /// Шарнир или мотор: две точки в одном месте.
    pub(super) fn tie_joint(&mut self, number: usize, joint: &Link) {
        let grips = joint.physics().map(|own| own.grips().clone());
        let grips = grips.unwrap_or_default();
        let held = if grips.iter().any(Option::is_some) {
            grips.map(|grip| self.named_by_joint(joint, &grip?))
        } else {
            self.under_joint(joint)
        };
        let ends = held.map(|held| held.map_or(Ending::Picture, Ending::Body));
        if let [Ending::Body(one), Ending::Body(other)] = ends
            && one.group != other.group
        {
            // Скреплённые заходят друг на друга: иначе шарнир не поставить.
            self.apart.push((one.group, other.group));
        }
        self.tie_pair(
            ends,
            0.0,
            BondSource::Joint(number),
            |cast, end| match ends[end] {
                Ending::Body(grasp) => Some(grasp.end()),
                _ => Some(cast.anchor(AnchorSource::Joint(number))),
            },
        );
    }

    /// Связь двух концов, хоть один из которых — тело. Мотор её заодно и крутит.
    fn tie_pair(
        &mut self,
        ends: [Ending; 2],
        length: f32,
        bond: BondSource,
        other: impl Fn(&mut Self, usize) -> Option<End>,
    ) {
        let (own, far) = match ends {
            [Ending::Body(own), _] => (own, 1),
            [_, Ending::Body(own)] => (own, 0),
            _ => return,
        };
        let Some(other) = other(self, far) else {
            return;
        };
        let is_motor = matches!(bond, BondSource::Joint(joint) if self.joints[joint].is_motor());
        let bond = self.bonds.of(bond);
        let tie = Tie {
            body: own.body,
            arm: own.arm,
            other,
            kind: TieKind::Holds,
            length,
            bond,
        };
        self.push_tie(tie);
        if is_motor {
            self.push_tie(Tie {
                kind: TieKind::Turns,
                ..tie
            });
        }
    }

    /// За что держится конец линии.
    fn ending(&self, link: &Link, (end, aside): (usize, MaskVector)) -> Ending {
        if !link.is_held(end) {
            return Ending::Loose;
        }
        let grip = link.physics().and_then(|own| own.grips()[end].as_ref());
        let grasp = grip.and_then(|grip| {
            let actor = self.actor_of(&grip.pieces)?;
            let step = self.actors[actor].posing_step();
            let place = self.actors[actor].on_frame(grip.spot, step).plus(aside);
            self.grab(actor, place, step)
        });
        grasp.map_or(Ending::Picture, Ending::Body)
    }

    fn named_by_joint(&self, joint: &Link, grip: &Grip) -> Option<Grasp> {
        let actor = self.actor_of(&grip.pieces)?;
        let body = &self.actors[actor];
        let start = joint.steps().start;
        if body.released().is_some_and(|released| released < start) {
            // Предмет к этому времени уже упал неизвестно куда: известно только, за какое его место взялись.
            let step = body.posing_step();
            return self.grab(actor, body.on_frame(grip.spot, step), step);
        }
        self.at_joint(joint, actor)
    }

    /// Часть предмета в том месте, где стоит шарнир, когда предмет отпускают.
    fn at_joint(&self, joint: &Link, actor: usize) -> Option<Grasp> {
        let step = joint.steps().start;
        let step = self.actors[actor].released().unwrap_or(step).max(step);
        self.grab(actor, joint.middle_at(moment_of(step)), step)
    }

    /// Верхний из падающих под шарниром и ещё один предмет под ним же. Второго нет — шарнир держит за картинку.
    fn under_joint(&self, joint: &Link) -> [Option<Grasp>; 2] {
        let mut under: Vec<(usize, Grasp)> = (0..self.actors.len())
            .filter_map(|actor| {
                let grasp = self.at_joint(joint, actor)?;
                self.is_inside(&grasp).then_some((actor, grasp))
            })
            .collect();
        under.sort_by_key(|(actor, _)| self.actors[*actor].layer);
        let falling = under
            .iter()
            .position(|(actor, _)| self.actors[*actor].released().is_some());
        let Some(falling) = falling else {
            return [None, None];
        };
        let (_, own) = under.remove(falling);
        [Some(own), under.first().map(|(_, other)| *other)]
    }

    /// Попала ли точка в сам предмет, а не рядом.
    fn is_inside(&self, grasp: &Grasp) -> bool {
        match self.bodies.get(grasp.body) {
            Some(body) => self.forms[body.form].holds(grasp.arm),
            // Узелки стоят часто: мимо предмета — это дальше соседнего узелка.
            None => grasp.far < KNOT_REACH,
        }
    }

    fn actor_of(&self, pieces: &[ClipId]) -> Option<usize> {
        let holds = |actor: &Actor| actor.ids().any(|id| pieces.contains(&id));
        self.actors.iter().position(holds)
    }

    /// Ближайшая к точке кадра часть предмета на этом шаге: у рассыпавшегося титра — буква, у мягкого — узелок.
    fn grab(&self, number: usize, place: MaskVector, step: i64) -> Option<Grasp> {
        let actor = &self.actors[number];
        let place = self.units.point(place);
        let away = |from: [f32; 2]| [place[0] - from[0], place[1] - from[1]];
        let stands = actor.stands_before(step);
        let solids = self.bodies.iter().enumerate();
        let solids = solids.filter(|(_, body)| body.actor == number);
        let solids = solids.filter_map(|(body, own)| {
            let (hold, size) = stands.get(own.part)?.hold(own.middle, self.units);
            let arm = turned(away(hold.place), -hold.turn).map(|side| side / size);
            let grasp = Grasp {
                body,
                arm,
                far: 0.0,
                actor: number,
                group: number,
            };
            let far = arm[0].hypot(arm[1]) / self.forms[own.form].radius();
            far.is_finite().then_some((grasp, far))
        });
        let (hold, size) = actor.limp_hold(step, self.units);
        let strips = self.strips.iter();
        let strips = strips.filter(|strip| strip.owner == Owner::Actor(number));
        let knots = strips.flat_map(|strip| {
            let knots = strip.knots.iter().enumerate();
            knots.map(|(place, knot)| {
                let [x, y] = turned(knot.spot.map(|side| side * size), hold.turn);
                let [across, down] = away([x + hold.place[0], y + hold.place[1]]);
                let grasp = Grasp {
                    body: strip.first + place,
                    arm: [0.0; 2],
                    far: across.hypot(down),
                    actor: number,
                    group: strip.group,
                };
                (grasp, across.hypot(down))
            })
        });
        let all = solids.chain(knots);
        let nearest = all.min_by(|(_, one), (_, other)| one.total_cmp(other));
        nearest.map(|(grasp, _)| grasp)
    }

    fn end_of(
        &mut self,
        ending: Ending,
        (link, end, aside): (usize, usize, MaskVector),
    ) -> Option<End> {
        match ending {
            Ending::Loose => None,
            Ending::Picture => Some(self.anchor(AnchorSource::LinkEnd { link, end, aside })),
            Ending::Body(grasp) => Some(grasp.end()),
        }
    }

    fn anchor(&mut self, source: AnchorSource) -> End {
        self.anchors.push(source);
        End::Anchor(self.anchors.len() - 1)
    }

    /// Верёвка сквозь то, за что держится, проходит: крепится она и посередине предмета.
    fn keep_apart(&mut self, group: usize, ending: Ending) {
        if let Ending::Body(grasp) = ending
            && !self.apart.contains(&(group, grasp.group))
        {
            self.apart.push((group, grasp.group));
        }
    }
}

impl Grasp {
    const fn end(&self) -> End {
        End::Body {
            body: self.body,
            arm: self.arm,
        }
    }

    pub(super) const fn actor(&self) -> usize {
        self.actor
    }
}
