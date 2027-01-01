//! Гибкие предметы: из мягких клипов, ткани и верёвок получаются узелки и связи между ними.
use super::{
    Units,
    actor::{Actor, moment_of, step_at},
    films::Film,
    lattice::{Cover, Lattice, Node},
};
use crate::{
    model::{
        ids::ClipId,
        mask::MaskVector,
        physics::{HeldBy, JointKind, LinkKind, Physics, PhysicsKnob as Knob, PhysicsRole},
        shape::LineEnd,
        time::Time,
    },
    plan::track::PlaybackClip,
};
use media_engine::timeline::Beyond;
use physics::{Depth, End, Form, Knot, Pinned, Tie, TieKind};
use std::{collections::HashMap, ops::Range, sync::Arc};

/// Мягкое весит, сколько твёрдое той же площади, а ткань тонкая.
const CLOTH_WEIGHT: f32 = 0.3;
/// Звено верёвки в единицах расчёта: короче — точнее гнётся, но дольше считать.
const LINK: [f32; 2] = [0.1, 0.3];
const MOST_LINKS: usize = 60;
/// Прядей бывает сотня, и каждой хватит звеньев поменьше.
const MOST_STRAND_LINKS: usize = 16;
/// Волосок всё равно что-то весит: совсем лёгкую верёвку не остановил бы воздух.
const LEAST_ROPE_THICKNESS: f32 = 0.05;
/// Тоньше этого узелок уже проскакивал бы между телами.
const THINNEST: f32 = 0.02;

/// Кому принадлежит кусок.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Owner {
    Actor(usize),
    Rope(usize),
    /// Вещество: узелков у него нет, а проходить сквозь других оно умеет.
    Matter(usize),
    /// Дым или огонь.
    Gas(usize),
    /// Рябь: выбирать, с кем встречаться, ей не дают.
    Waves,
}

essence::essence! {
    enum Owner { Actor(number), Rope(number), Matter(number), Gas(number), Waves }
}

/// Узелки одного куска. Номера — среди них самих: место среди тел мира они получают в [`super::cast`].
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bundle {
    pub(super) owner: Owner,
    /// Какая это часть своего хозяина по порядку.
    pub(super) part: usize,
    pub(super) kind: BundleKind,
    pub(super) forms: Vec<Form>,
    pub(super) knots: Vec<Knot>,
    pub(super) ties: Vec<Thread>,
    /// Узелков в ряду сетки и прямоугольник картинки, на который она легла.
    pub(super) columns: usize,
    pub(super) window: [MaskVector; 2],
    /// Как узнать места всей сетки, если узелки стоят не везде.
    pub(super) cover: Option<Arc<Laid>>,
}

/// Сетка мягкого куска: где стоят её места в самом куске и на чём держатся пустые.
#[derive(Debug, PartialEq)]
pub(super) struct Laid {
    cover: Cover,
    spots: Vec<[f32; 2]>,
}

impl Laid {
    /// Все места сетки: номер узелка, если он там есть, и где место в нетронутом предмете.
    pub(super) fn places(&self) -> impl Iterator<Item = (Option<usize>, [f32; 2])> {
        self.cover.knots().zip(self.spots.iter().copied())
    }

    /// Места без узелков и те, кого они продолжают.
    pub(super) fn beyond(&self) -> impl Iterator<Item = Beyond> {
        self.cover.beyond()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum BundleKind {
    /// Первые `links` связей — сама верёвка, звенья в ней длиной `length`.
    Rope {
        links: usize,
        length: f32,
    },
    Cloth,
    /// Номер записи, которая возвращает мягкому его форму.
    Jelly {
        bond: usize,
    },
}

/// Связь внутри куска.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Thread {
    pub(super) tie: Tie,
    /// Где откроется разрыв, если она порвётся: место в [`crate::model::physics::LimpPiece::torn`].
    pub(super) gap: Option<usize>,
}

/// Кто отвечает за связь на каждом шаге.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum BondSource {
    Rope(usize),
    /// Не даёт верёвке ломаться.
    RopeBend(usize),
    Spring(usize),
    Joint(usize),
    Cloth(usize),
    ClothBend(usize),
    Jelly(usize),
    /// Соседние узелки мягкого держатся и друг за друга.
    JellySkin(usize),
}

essence::essence! {
    enum BondSource {
        Rope(own), RopeBend(own), Spring(own), Joint(own), Cloth(own), ClothBend(own), Jelly(own),
        JellySkin(own),
    }
}

/// Связь между своими узелками куска. Чья запись ею правит, решает `source`.
fn between(knot: usize, other: usize, length: f32, bond: usize) -> Thread {
    let tie = Tie {
        body: knot,
        arm: [0.0; 2],
        other: End::Body {
            body: other,
            arm: [0.0; 2],
        },
        kind: TieKind::Holds,
        length,
        bond,
    };
    Thread { tie, gap: None }
}

/// Записи связей мира: одинаковые источники делят одну.
#[derive(Debug, Default)]
pub(super) struct Bonds(pub(super) Vec<BondSource>);

impl Bonds {
    pub(super) fn of(&mut self, source: BondSource) -> usize {
        let known = self.0.iter().position(|own| *own == source);
        known.unwrap_or_else(|| {
            self.0.push(source);
            self.0.len() - 1
        })
    }
}

/// Мягкий клип или ткань, разобранные на куски.
pub(super) struct Limbs {
    pub(super) bundles: Vec<Bundle>,
    /// Во сколько раз вырастает надутое на сто процентов: связи соседних узелков должны знать, на сколько разойтись.
    pub(super) growth: f32,
    /// Длинная сторона самого большого куска, в единицах расчёта.
    pub(super) size: f32,
}

/// Куски мягкого клипа или ткани. Точки куска — в единицах расчёта и в том размере, с каким клип отпустили.
pub(super) fn limbs_of(
    (number, actor): (usize, &Actor),
    films: &HashMap<ClipId, Arc<Film>>,
    units: Units,
    bonds: &mut Bonds,
) -> Limbs {
    let (size, stretch) = actor.let_go_size();
    let laid = |[x, y]: [f32; 2]| [units.length(x * stretch * size), units.length(y * size)];
    let picture = actor.picture_window();
    if actor.role == PhysicsRole::Cloth {
        let lattice = picture.and_then(Lattice::of_cloth);
        let bundle = lattice.map(|lattice| cloth((number, actor), &lattice, laid, bonds));
        return Limbs {
            bundles: bundle.into_iter().collect(),
            growth: 1.0,
            size: 1.0,
        };
    }
    let shapes = actor.limp_shapes(films);
    let is_whole = shapes.len() == 1;
    let (mut growth, mut long): (f32, f32) = (1.0, 0.0);
    let shapes = shapes.iter().enumerate();
    let shapes = shapes.filter_map(|(part, shape)| Some((part, shape.as_ref()?)));
    let bundles = shapes.filter_map(|(part, shape)| {
        // У целого клипа своя рамка, а картинка одной буквы кончается рядом с ней.
        let lattice = Lattice::of_shape(&shape.rings, picture.filter(|_| is_whole))?;
        growth = growth.max(lattice.growth);
        long = long.max(units.length(lattice.long * size));
        let placed = Placed {
            spot: &|spot| laid(shape.shift.at(spot)),
            length: &|length| units.length(length * size),
        };
        Some(Bundle {
            part,
            ..jelly(number, &lattice, &placed, bonds)
        })
    });
    let bundles = bundles.collect();
    Limbs {
        bundles,
        growth,
        size: long,
    }
}

/// Как точки картинки становятся точками куска.
struct Placed<'a> {
    spot: &'a dyn Fn([f32; 2]) -> [f32; 2],
    length: &'a dyn Fn(f32) -> f32,
}

fn window_of(lattice: &Lattice) -> [MaskVector; 2] {
    lattice.window.map(|[x, y]| MaskVector::new(x, y))
}

fn gap([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

/// Соседи по сетке: справа, снизу и по обеим диагоналям.
fn neighbours(columns: usize, rows: usize) -> impl Iterator<Item = (usize, usize)> {
    let at = move |column: usize, row: usize| {
        (column < columns && row < rows).then_some(row * columns + column)
    };
    (0..rows * columns).flat_map(move |own| {
        let (column, row) = (own % columns, own / columns);
        let back = column.checked_sub(1).and_then(|left| at(left, row + 1));
        let near = [
            at(column + 1, row),
            at(column, row + 1),
            at(column + 1, row + 1),
            back,
        ];
        near.into_iter().flatten().map(move |other| (own, other))
    })
}

fn jelly(actor: usize, lattice: &Lattice, placed: &Placed<'_>, bonds: &mut Bonds) -> Bundle {
    let nodes = &lattice.nodes;
    let spots: Vec<[f32; 2]> = nodes.iter().map(|node| (placed.spot)(node.spot)).collect();
    // Масса — площадь самого предмета.
    let mass = gap(spots[0], spots[1]) * gap(spots[0], spots[lattice.columns]);
    let inside = lattice.inside();
    let mut knot_at = vec![None; nodes.len()];
    for (knot, place) in inside.iter().enumerate() {
        knot_at[*place] = Some(knot);
    }
    let forms = inside.iter().map(|place| {
        let radius = nodes[*place].radius.map_or(THINNEST, placed.length);
        Form::knot(radius.max(THINNEST), mass)
    });
    let knots = inside.iter().map(|place| Knot {
        spot: spots[*place],
        puff: puffed(&nodes[*place], spots[*place], placed),
        is_pinned: Pinned::No,
        depth: Depth::Flat,
        around: [None; 4],
    });
    let mut ties = Vec::new();
    for (own, other) in neighbours(lattice.columns, lattice.rows()) {
        if let (Some(knot), Some(beside)) = (knot_at[own], knot_at[other]) {
            let bond = bonds.of(BondSource::JellySkin(actor));
            ties.push(between(knot, beside, gap(spots[own], spots[other]), bond));
        }
    }
    Bundle {
        owner: Owner::Actor(actor),
        part: 0,
        kind: BundleKind::Jelly {
            bond: bonds.of(BondSource::Jelly(actor)),
        },
        forms: forms.collect(),
        knots: knots.collect(),
        ties,
        columns: lattice.columns,
        window: window_of(lattice),
        cover: Some(Arc::new(Laid {
            cover: lattice.cover(),
            spots,
        })),
    }
}

/// Куда уходит узелок надутого: сдвиг в точках куска.
fn puffed(node: &Node, own: [f32; 2], placed: &Placed<'_>) -> [f32; 2] {
    let [x, y] = node.spot;
    let away = (placed.spot)([x + node.puff[0], y + node.puff[1]]);
    [away[0] - own[0], away[1] - own[1]]
}

fn cloth(
    (number, actor): (usize, &Actor),
    lattice: &Lattice,
    spot: impl Fn([f32; 2]) -> [f32; 2],
    bonds: &mut Bonds,
) -> Bundle {
    let (columns, rows) = (lattice.columns, lattice.rows());
    let spots: Vec<[f32; 2]> = lattice.nodes.iter().map(|node| spot(node.spot)).collect();
    let physics = actor.physics();
    let held_by = physics.map_or(HeldBy::Nothing, Physics::held_by);
    let breaks = physics.is_some_and(|own| own.flag(Knob::Breaks));
    let is_pinned = |own: usize| {
        let (column, row) = (own % columns, own / columns);
        let (is_left, is_right) = (column == 0, column + 1 == columns);
        let (is_top, is_bottom) = (row == 0, row + 1 == rows);
        match held_by {
            HeldBy::Left => is_left,
            HeldBy::LeftCorners => is_left && (is_top || is_bottom),
            HeldBy::Top => is_top,
            HeldBy::TopCorners => is_top && (is_left || is_right),
            HeldBy::Right => is_right,
            HeldBy::Nothing => false,
        }
    };
    let cell = gap(spots[0], spots[1]) * gap(spots[0], spots[columns]);
    let forms = lattice.nodes.iter().map(|node| {
        let radius = spot([0.0, node.radius.unwrap_or_default()])[1];
        Form::knot(radius.max(THINNEST), cell * CLOTH_WEIGHT)
    });
    let at = |column: usize, row: usize| {
        (column < columns && row < rows).then_some(row * columns + column)
    };
    let knots = spots.iter().enumerate().map(|(own, place)| {
        let (column, row) = (own % columns, own / columns);
        Knot {
            spot: *place,
            puff: [0.0; 2],
            is_pinned: if is_pinned(own) {
                Pinned::Yes
            } else {
                Pinned::No
            },
            depth: Depth::Deep,
            around: [
                column.checked_sub(1).and_then(|left| at(left, row)),
                at(column + 1, row),
                row.checked_sub(1).and_then(|above| at(column, above)),
                at(column, row + 1),
            ],
        }
    });
    let thread = bonds.of(BondSource::Cloth(number));
    let mut ties = Vec::new();
    for (own, other) in neighbours(columns, rows) {
        let length = gap(spots[own], spots[other]);
        // Порванная нитка открывает клетку справа внизу от узелка, а диагональ влево — соседнюю.
        let cell = if other + 1 == own + columns {
            own - 1
        } else {
            own
        };
        ties.push(Thread {
            gap: Some(cell),
            ..between(own, other, length, thread)
        });
    }
    if !breaks {
        // Через один: так ткань держит складку. Рвущаяся обходится без них, иначе разрыв стягивало бы обратно.
        let bend = bonds.of(BondSource::ClothBend(number));
        for own in 0..spots.len() {
            let (column, row) = (own % columns, own / columns);
            for other in [at(column + 2, row), at(column, row + 2)]
                .into_iter()
                .flatten()
            {
                ties.push(between(own, other, gap(spots[own], spots[other]), bend));
            }
        }
    }
    Bundle {
        owner: Owner::Actor(number),
        part: 0,
        kind: BundleKind::Cloth,
        forms: forms.collect(),
        knots: knots.collect(),
        ties,
        columns,
        window: window_of(lattice),
        cover: None,
    }
}

/// Верёвка, пружина или шарнир вместе с кусками, на которые его разрезали.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Link {
    pub(super) pieces: Vec<PlaybackClip>,
}

impl Link {
    /// Куски одной линии становятся одной верёвкой.
    pub(super) fn gather(links: &[PlaybackClip]) -> Vec<Self> {
        let mut gathered: Vec<Self> = Vec::new();
        for link in links {
            let before = gathered.last_mut().filter(|own| {
                let last = own.pieces.last();
                last.is_some_and(|last| last.goes_on_in(link))
            });
            match before {
                Some(own) => own.pieces.push(link.clone()),
                None => gathered.push(Self {
                    pieces: vec![link.clone()],
                }),
            }
        }
        gathered
    }

    pub(super) fn first(&self) -> &PlaybackClip {
        &self.pieces[0]
    }

    pub(super) fn physics(&self) -> Option<&Physics> {
        self.first().physics()
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.pieces.iter().map(PlaybackClip::id)
    }

    pub(super) fn is_rope(&self) -> bool {
        self.first().tether() == Some(LinkKind::Rope)
    }

    /// Шаги, на которых связь держит.
    pub(super) fn steps(&self) -> Range<i64> {
        let start = self.first().timeline().start();
        let last = &self.pieces[self.pieces.len() - 1];
        let (first, part) = step_at(start);
        first + i64::from(part > 0.0)..step_at(last.timeline().end()).0
    }

    pub(super) fn shown_at(&self, at: Time) -> Option<&PlaybackClip> {
        let mut clips = self.pieces.iter();
        clips.find(|clip| clip.timeline().contains(at))
    }

    pub(super) fn is_motor(&self) -> bool {
        let role = self.physics().map(Physics::role);
        role == Some(PhysicsRole::Joint(JointKind::Motor))
    }

    /// Где стоит шарнир.
    pub(super) fn middle_at(&self, at: Time) -> MaskVector {
        let clip = self.shown_at(at).unwrap_or(self.first());
        clip.posed_look_at(at).middle
    }

    /// Где конец линии на экране, когда физики ещё нет, со сдвигом своей пряди.
    pub(super) fn end_at(&self, end: usize, at: Time, aside: MaskVector) -> MaskVector {
        let clip = self.shown_at(at).unwrap_or(self.first());
        end_of(clip, end, at).plus(aside)
    }

    /// Держат ли этот конец.
    pub(super) fn is_held(&self, end: usize) -> bool {
        let knob = [Knob::StartHeld, Knob::FinishHeld][end];
        !self.is_rope() || self.physics().is_none_or(|own| own.flag(knob))
    }

    /// Сдвиги прядей поперёк линии. Одна верёвка стоит, где нарисована.
    pub(super) fn strands(&self) -> Vec<MaskVector> {
        let count = self
            .physics()
            .filter(|_| self.is_rope())
            .map_or(1.0, |own| own.number_at(Knob::Strands, Time::ZERO).max(1.0))
            as usize;
        if count == 1 {
            return vec![MaskVector::ZERO];
        }
        let start = moment_of(self.steps().start);
        let [from, to] = [0, 1].map(|end| self.end_at(end, start, MaskVector::ZERO));
        let way = to.minus(from);
        let across = way.times(1.0 / way.length().max(1.0)).turned(-90.0);
        let spread = self
            .physics()
            .map_or(0.0, |own| own.number_at(Knob::Spread, Time::ZERO));
        let part = |number: usize| number as f32 / (count - 1) as f32 - 0.5;
        (0..count)
            .map(|number| across.times(part(number) * spread))
            .collect()
    }
}

fn end_of(clip: &PlaybackClip, end: usize, at: Time) -> MaskVector {
    let Some(shape) = clip.shape() else {
        return MaskVector::ZERO;
    };
    let shift = clip.held_ends_at(at).shifts.ends[end];
    let line = shape.course_at(clip.local_time(at), &Default::default());
    // У пути пера концов-ручек нет: концы у него — первая и последняя точки.
    let own = match shape.kind().build() {
        crate::model::shape::ShapeBuild::Line => {
            shape.end_at(LineEnd::BOTH[end], clip.local_time(at))
        }
        _ if end == 0 => line.first().copied().unwrap_or(MaskVector::ZERO),
        _ => line.last().copied().unwrap_or(MaskVector::ZERO),
    };
    clip.posed_look_at(at).on_frame(own.plus(shift))
}

/// Нарисованный ход верёвки в кадре, поделённый поровну на `links` звеньев.
fn course(clip: &PlaybackClip, at: Time, links: impl Fn(f32) -> usize) -> Vec<MaskVector> {
    let Some(shape) = clip.shape() else {
        return Vec::new();
    };
    let shifts = clip.held_ends_at(at).shifts;
    let look = clip.posed_look_at(at);
    let line = shape.course_at(clip.local_time(at), &shifts);
    let line: Vec<MaskVector> = line.into_iter().map(|place| look.on_frame(place)).collect();
    let long = |pair: &[MaskVector]| pair[1].minus(pair[0]).length();
    let whole: f32 = line.windows(2).map(long).sum();
    if !(whole.is_finite() && whole > 0.0) {
        return Vec::new();
    }
    let count = links(whole);
    let step = whole / count as f32;
    let mut places = vec![line[0]];
    let mut passed = 0.0;
    for pair in line.windows(2) {
        let own = long(pair);
        while places.len() < count && passed + own >= step * places.len() as f32 {
            let part = (step * places.len() as f32 - passed) / own;
            places.push(pair[0].plus(pair[1].minus(pair[0]).times(part)));
        }
        passed += own;
    }
    places.push(line[line.len() - 1]);
    places
}

/// Прядь верёвки без концов: за что они держатся, решает [`super::fasten`]. Там, где конец держится, узелка нет.
pub(super) struct Strand {
    pub(super) bundle: Bundle,
    pub(super) asides: Asides,
}

/// Насколько прядь в стороне от нарисованной линии у каждого конца; между ними она переходит от одного к другому.
pub(super) type Asides = [MaskVector; 2];

pub(super) fn strands_of(
    (number, rope): (usize, &Link),
    asides: Vec<Asides>,
    units: Units,
    bonds: &mut Bonds,
) -> Vec<Strand> {
    let clip = rope.first();
    let start = moment_of(rope.steps().start);
    let most = if asides.len() > 1 {
        MOST_STRAND_LINKS
    } else {
        MOST_LINKS
    };
    let thick = clip
        .shape()
        .map_or(1.0, |shape| shape.line_width_at(clip.local_time(start)));
    let thick = units.length(thick * clip.posed_look_at(start).scale[1].abs());
    let links = |pixels: f32| {
        let link = (thick * 1.5).clamp(LINK[0], LINK[1]);
        ((units.length(pixels) / link).ceil() as usize).clamp(4, most)
    };
    let places = course(clip, start, links);
    if places.len() < 3 {
        return Vec::new();
    }
    let skipped = usize::from(rope.is_held(0));
    let last = places.len() - usize::from(rope.is_held(1));
    let bond = bonds.of(BondSource::Rope(number));
    let bend = bonds.of(BondSource::RopeBend(number));
    let radius = (thick / 2.0).max(THINNEST);
    let whole = (places.len() - 1) as f32;
    let strands = asides.into_iter().enumerate().map(|(part, asides)| {
        let own = places.iter().enumerate().map(|(number, place)| {
            let [from, to] = asides;
            let share = number as f32 / whole;
            place.plus(from.plus(to.minus(from).times(share)))
        });
        let own: Vec<MaskVector> = own.collect();
        let length = own.windows(2).map(|pair| pair[1].minus(pair[0]).length());
        let length = units.length(length.sum::<f32>()) / whole;
        let mass = length * (radius * 2.0).max(LEAST_ROPE_THICKNESS);
        let spots = own[skipped..last].iter();
        let spots: Vec<[f32; 2]> = spots.map(|place| units.point(*place)).collect();
        let count = spots.len();
        let mut ties: Vec<Thread> = (1..count)
            .map(|knot| Thread {
                // Место разрыва считают по всей верёвке, а она начинается с того, за что держится.
                gap: Some(knot - 1 + skipped),
                ..between(knot - 1, knot, length, bond)
            })
            .collect();
        ties.extend((2..count).map(|knot| between(knot - 2, knot, length * 2.0, bend)));
        let knots = spots.iter().map(|spot| Knot {
            spot: *spot,
            puff: [0.0; 2],
            is_pinned: Pinned::No,
            depth: Depth::Flat,
            around: [None; 4],
        });
        Strand {
            bundle: Bundle {
                owner: Owner::Rope(number),
                part,
                kind: BundleKind::Rope {
                    links: count - 1,
                    length,
                },
                forms: vec![Form::knot(radius, mass); count],
                knots: knots.collect(),
                ties,
                columns: count,
                window: [MaskVector::ZERO; 2],
                cover: None,
            },
            asides,
        }
    });
    strands.collect()
}
