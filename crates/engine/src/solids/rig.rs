//! Скелеты клипов: из каких тел и точек сложена картинка каждого. Собираются один раз на мир и уходят в видеопамять,
//! дальше их читает рисование.
use super::{
    Units,
    basis::silhouettes,
    cast::{Cast, Strip},
    fasten::{Ending, turned},
    gas::PuffView,
    likeness::Shapes,
    limp::{Asides, Link, Owner as Holder},
    matter::PourView,
    track::REEL_STEPS,
};
use crate::model::{
    ids::{ClipId, EffectId},
    mask::MaskVector,
    physics::PhysicsRole,
    time::Time,
};
use media_engine::{
    Gpu,
    error::EngineError,
    timeline::{Bearer, Breakable, Mesh, MeshPlace, SHARD_RECORDS, Skeleton, SkeletonPlan, Tear},
};
use physics::{Air, Basin, Pond, ReelShape};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Arc,
};

/// Чьи тела под какими номерами.
pub(super) struct Layout {
    pub(super) units: Units,
    /// Отпечаток тел: по нему узнают, годится ли прежний расчёт.
    pub(super) print: u64,
    /// Облик тел: по нему узнают то же падение, собранное на другом компьютере.
    pub(super) shapes: Shapes,
    /// Силуэты клипов: по ним видно, чей изменился.
    pub(super) silhouettes: BTreeMap<ClipId, u64>,
    /// Вид полного куска ленты.
    pub(super) shape: ReelShape,
    pub(super) first: i64,
    pub(super) last: i64,
    pub(super) owners: HashMap<ClipId, Arc<Owner>>,
    pub(super) links: Arc<[Link]>,
    /// Вещество клипов и сетка, в долях которой лежат его крупинки.
    pub(super) pours: HashMap<ClipId, Arc<PourView>>,
    pub(super) basin: Option<Basin>,
    /// Дым клипов и сетка, в которой он лежит.
    pub(super) puffs: HashMap<ClipId, Arc<PuffView>>,
    pub(super) air: Option<Air>,
    /// Которым слоем ленты лежит рябь каждого эффекта и сетка, на которой она живёт.
    pub(super) waters: HashMap<(ClipId, EffectId), usize>,
    pub(super) pond: Option<Pond>,
}

/// Клип глазами расчёта.
pub(super) struct Owner {
    pub(super) skeleton: Arc<Skeleton>,
    /// Тело каждой твёрдой части или средний узелок гибкой.
    pub(super) parts: Vec<Option<Bearer>>,
    /// Тела, удар которых — удар клипа. Узелки одного куска бьются почти разом: это один удар.
    pub(super) struck: Vec<Struck>,
    /// Линия и сдвиг каждой её пряди: по ним находят концы, которые ведёт анимация.
    pub(super) line: Option<(usize, Vec<Asides>)>,
    /// Концы средней пряди: за какое тело и в какой его точке держатся.
    pub(super) ends: [Option<(Bearer, [f32; 2])>; 2],
}

/// Тела, удар которых считают одним, и какая это доля предмета.
#[derive(Clone)]
pub(super) struct Struck {
    pub(super) bodies: Range<usize>,
    pub(super) share: f32,
}

impl Layout {
    /// Сколько шагов во всём мире.
    pub(super) const fn steps(&self) -> usize {
        (self.last - self.first) as usize
    }

    pub(super) fn of(
        gpu: &Gpu,
        cast: &Cast,
        (first, last): (i64, i64),
    ) -> Result<Self, EngineError> {
        let mut owners = HashMap::new();
        for (number, actor) in cast.actors.iter().enumerate() {
            // Препятствие ведёт анимация: расчёту о нём сказать нечего.
            if actor.released().is_none() {
                continue;
            }
            let strips: Vec<&Strip> = strips_of(cast, Holder::Actor(number)).collect();
            let (plan, parts) = if actor.role.is_limp() {
                let meshes = laid_by_parts(strips.iter().map(|strip| {
                    let mesh = mesh_of(strip, cast, first, 0);
                    (strip.part, mesh)
                }));
                (SkeletonPlan::Bent(meshes), middles_of(&strips, cast, first))
            } else {
                let bearers = bearers_of(number, cast, first);
                let plan = match actor.role {
                    PhysicsRole::Brittle => {
                        SkeletonPlan::Breakable(breakables_of(number, &bearers, cast))
                    }
                    _ => SkeletonPlan::Rigid(bearers.clone()),
                };
                (plan, bearers)
            };
            let solids = parts.iter().flatten().filter(|_| strips.is_empty());
            let whole = |bodies| Struck { bodies, share: 1.0 };
            let solids = solids.map(|part| part.body..part.body + 1);
            // Осколки звенят и искрят сами, каждый по себе.
            let shards = cast.brittle.iter();
            let shards = shards.filter(|own| cast.bodies[own.whole].actor == number);
            let shards = shards.flat_map(|own| {
                let share = 1.0 / own.shards.len() as f32;
                let shards = own.shards.clone();
                shards.map(move |body| Struck {
                    bodies: body..body + 1,
                    share,
                })
            });
            let struck = solids.chain(knots_of(&strips)).map(whole).chain(shards);
            let owner = Arc::new(Owner {
                skeleton: Arc::new(Skeleton::new(gpu, &plan)?),
                struck: struck.collect(),
                parts,
                line: None,
                ends: [None; 2],
            });
            owners.extend(actor.ids().map(|id| (id, owner.clone())));
        }
        for (number, link) in cast.links.iter().enumerate() {
            let strips: Vec<&Strip> = strips_of(cast, Holder::Rope(number)).collect();
            let of_spring = cast.spring_ends.iter();
            let of_spring = of_spring.filter(|(spring, _)| *spring == number);
            let of_spring = of_spring.map(|(_, ends)| spring_mesh(*ends, cast, first));
            let strands = strips.iter().enumerate();
            let strands = strands.map(|(strand, strip)| mesh_of(strip, cast, first, strand));
            let meshes: Vec<Option<Mesh>> = strands.chain(of_spring).map(Some).collect();
            // У пучка прядей концы самой линии — посередине.
            let middle = strips.get(strips.len() / 2).map(|strip| strip.ends);
            let of_spring = cast.spring_ends.iter();
            let mut of_spring = of_spring.filter(|(spring, _)| *spring == number);
            let ends = middle.or_else(|| of_spring.next().map(|(_, ends)| *ends));
            let ends = ends.unwrap_or([Ending::Loose; 2]);
            let owner = Arc::new(Owner {
                skeleton: Arc::new(Skeleton::new(gpu, &SkeletonPlan::Bent(meshes))?),
                parts: middles_of(&strips, cast, first),
                struck: knots_of(&strips)
                    .map(|bodies| Struck { bodies, share: 1.0 })
                    .collect(),
                line: Some((number, asides_of(&strips))),
                ends: ends.map(|ending| held(ending, cast, first)),
            });
            owners.extend(link.ids().map(|id| (id, owner.clone())));
        }
        let pours = cast.pours.iter().flat_map(|pour| {
            let view = Arc::new(pour.view());
            pour.ids().map(move |id| (id, view.clone()))
        });
        let pours = pours.collect();
        let puffs = cast.puffs.iter().enumerate().flat_map(|(layer, puff)| {
            let view = Arc::new(puff.view(layer));
            puff.ids().map(move |id| (id, view.clone()))
        });
        let puffs = puffs.collect();
        let waters = cast.waters.iter().enumerate();
        let waters = waters
            .map(|(layer, water)| (water.owner(), layer))
            .collect();
        Ok(Self {
            units: cast.units,
            print: cast.print(),
            shapes: Shapes::of(cast, &gpu.card()),
            silhouettes: silhouettes(cast),
            shape: cast.shape(REEL_STEPS),
            first,
            last,
            owners,
            links: cast.links.clone(),
            pours,
            basin: cast.basin.clone(),
            puffs,
            air: cast.air.clone(),
            waters,
            pond: cast.pond.clone(),
        })
    }

    /// Точки кадра, которые ведёт анимация: по две на каждую прядь линии.
    pub(super) fn leads_of(&self, owner: &Owner, at: Time) -> Vec<[f32; 2]> {
        let Some((number, asides)) = &owner.line else {
            return Vec::new();
        };
        let Some(link) = self.links.get(*number) else {
            return Vec::new();
        };
        let ends = asides
            .iter()
            .flat_map(|asides| [0, 1].map(|end| link.end_at(end, at, asides[end])));
        ends.map(|place| [place.x, place.y]).collect()
    }
}

fn strips_of(cast: &Cast, owner: Holder) -> impl Iterator<Item = &Strip> {
    cast.strips.iter().filter(move |strip| strip.owner == owner)
}

fn knots_of(strips: &[&Strip]) -> impl Iterator<Item = Range<usize>> {
    strips
        .iter()
        .map(|strip| strip.first..strip.first + strip.knots.len())
}

/// Сдвиги прядей; у пружины прядь одна.
fn asides_of(strips: &[&Strip]) -> Vec<Asides> {
    if strips.is_empty() {
        return vec![[MaskVector::ZERO; 2]];
    }
    strips.iter().map(|strip| strip.asides).collect()
}

/// Раскладывает сетки по номерам частей: у пробела сетки нет.
fn laid_by_parts(meshes: impl Iterator<Item = (usize, Mesh)>) -> Vec<Option<Mesh>> {
    let mut laid = Vec::new();
    for (part, mesh) in meshes {
        if laid.len() <= part {
            laid.resize_with(part + 1, || None);
        }
        laid[part] = Some(mesh);
    }
    laid
}

/// Шаг от начала мира.
fn since(first: i64, step: i64) -> i32 {
    i32::try_from(step - first).unwrap_or(i32::MAX)
}

/// Тела твёрдого клипа по частям.
fn bearers_of(number: usize, cast: &Cast, first: i64) -> Vec<Option<Bearer>> {
    let actor = &cast.actors[number];
    let released = actor.released().unwrap_or(first);
    let own = cast.bodies.iter().enumerate();
    let own: Vec<_> = own.filter(|(_, body)| body.actor == number).collect();
    let count = own.iter().map(|(_, body)| body.part + 1).max().unwrap_or(0);
    let mut parts = vec![None; count];
    let stands = actor.stands_before(released);
    for (body, own) in own {
        let stand = stands.get(own.part);
        let (hold, _) = stand
            .map(|stand| stand.hold(own.middle, cast.units))
            .unwrap_or_default();
        parts[own.part] = Some(Bearer {
            body,
            rest: [hold.place[0], hold.place[1], hold.turn],
            released: since(first, released),
        });
    }
    parts
}

/// Бьющиеся части клипа: из чего видеокарта сложит его картинку до удара и после.
fn breakables_of(number: usize, bearers: &[Option<Bearer>], cast: &Cast) -> Vec<Option<Breakable>> {
    let actor = &cast.actors[number];
    let released = actor.released().unwrap_or_default();
    let stands = actor.stands_before(released);
    let stretch = actor.stretch();
    let pixels = cast.units.pixels;
    let mut passed = 0;
    let mut parts = vec![None; bearers.len()];
    for own in &cast.brittle {
        let cells = passed * SHARD_RECORDS;
        passed += own.shards.len();
        let body = &cast.bodies[own.whole];
        let bearer = bearers.get(body.part).copied().flatten();
        let Some(bearer) = bearer.filter(|_| body.actor == number) else {
            continue;
        };
        let stand = stands.get(body.part);
        parts[body.part] = Some(Breakable {
            whole: bearer,
            shards: own.shards.clone(),
            cells,
            middle: body.middle,
            // Форма растянута вширь вместе с предметом, а картинка под ней — нет.
            pixels: [pixels / stretch, pixels],
            size: stand.map_or(1.0, |stand| stand.hold([0.0; 2], cast.units).1),
            bounds: cast.forms[body.form].bounds(),
        });
    }
    parts
}

/// Где стоял каждый узелок, когда его отпустили.
fn knots_at_rest(strip: &Strip, cast: &Cast, first: i64) -> Vec<Bearer> {
    let (hold, size, released) = match strip.owner {
        Holder::Actor(actor) => {
            let actor = &cast.actors[actor];
            let released = actor.released().unwrap_or(first);
            let (hold, size) = actor.limp_hold(released, cast.units);
            (hold, size, released)
        }
        Holder::Rope(rope) => (Default::default(), 1.0, cast.links[rope].steps().start),
        // Узелков у вещества не бывает.
        Holder::Matter(_) | Holder::Gas(_) | Holder::Waves => (Default::default(), 1.0, first),
    };
    let knots = strip.knots.iter().enumerate();
    let knots = knots.map(|(number, knot)| {
        let [x, y] = turned(knot.spot.map(|side| side * size), hold.turn);
        Bearer {
            body: strip.first + number,
            rest: [x + hold.place[0], y + hold.place[1], 0.0],
            released: since(first, released),
        }
    });
    knots.collect()
}

fn middles_of(strips: &[&Strip], cast: &Cast, first: i64) -> Vec<Option<Bearer>> {
    let strips = strips.iter();
    let middles = strips.map(|strip| {
        let knots = knots_at_rest(strip, cast, first);
        let row = strip.columns.max(1);
        // Середина сетки, а не списка: у чётного числа рядов они расходятся на полряда.
        knots
            .get(knots.len() / row / 2 * row + row / 2)
            .or(knots.get(knots.len() / 2))
            .copied()
    });
    middles.collect()
}

/// Сетка куска. `strand` — какая это прядь: по ней находят её концы среди точек анимации.
fn mesh_of(strip: &Strip, cast: &Cast, first: i64, strand: usize) -> Mesh {
    let rest = knots_at_rest(strip, cast, first);
    let knot = |number: usize, spot: [f32; 2]| {
        let bearer = rest.get(number).copied();
        bearer.map_or(MeshPlace::Empty { spot }, |bearer| MeshPlace::Knot {
            bearer,
            spot,
        })
    };
    let mut beyond = Vec::new();
    let mut places: Vec<MeshPlace> = match &strip.cover {
        Some(laid) => {
            beyond = laid.beyond().collect();
            let places = laid.places();
            places
                .map(|(own, spot)| match own {
                    Some(number) => knot(number, spot),
                    None => MeshPlace::Empty { spot },
                })
                .collect()
        }
        None => (0..rest.len())
            .map(|number| knot(number, [0.0; 2]))
            .collect(),
    };
    // Там, где верёвка держится, узелка нет: её кончает само место.
    let [start, finish] = [0, 1].map(|end| ending(strip.ends[end], cast, first, strand * 2 + end));
    if let Some(start) = start {
        places.insert(0, start);
    }
    places.extend(finish);
    let is_line = matches!(strip.owner, Holder::Rope(_));
    let tears = strip.tears.iter().map(|tear| Tear {
        body: tear.body,
        tie: tear.place,
        gap: tear.gap,
    });
    Mesh {
        columns: if is_line { places.len() } else { strip.columns },
        window: strip.window.map(|corner| [corner.x, corner.y]),
        tears: tears.collect(),
        places,
        beyond,
    }
}

/// У пружины узелков нет: витки между её концами рисует видеокарта.
fn spring_mesh(ends: [Ending; 2], cast: &Cast, first: i64) -> Mesh {
    let places = [0, 1]
        .map(|end| ending(ends[end], cast, first, end).unwrap_or(MeshPlace::Led { lead: end }));
    Mesh {
        columns: places.len(),
        window: [[0.0; 2]; 2],
        places: places.to_vec(),
        beyond: Vec::new(),
        tears: Vec::new(),
    }
}

fn ending(ending: Ending, cast: &Cast, first: i64, lead: usize) -> Option<MeshPlace> {
    match ending {
        Ending::Loose => None,
        Ending::Picture => Some(MeshPlace::Led { lead }),
        Ending::Body(_) => Some(match held(ending, cast, first) {
            Some((bearer, arm)) => MeshPlace::Held { bearer, arm, lead },
            // Предмет, который никогда не отпустят, всё время ведёт анимация.
            None => MeshPlace::Led { lead },
        }),
    }
}

/// За какое отпущенное тело держится конец и какой его точкой.
fn held(ending: Ending, cast: &Cast, first: i64) -> Option<(Bearer, [f32; 2])> {
    let Ending::Body(grasp) = ending else {
        return None;
    };
    let actor = &cast.actors[grasp.actor()];
    let released = actor.released()?;
    // После отпускания размер у тела один и тот же: точку считают сразу с ним.
    let stands = actor.stands_before(released);
    let body = cast.bodies.get(grasp.body);
    let stand = body.and_then(|body| stands.get(body.part));
    let size = stand.map_or(1.0, |stand| stand.hold([0.0; 2], cast.units).1);
    let bearer = Bearer {
        body: grasp.body,
        rest: [0.0; 3],
        released: since(first, released),
    };
    Some((bearer, grasp.arm.map(|side| side * size)))
}
