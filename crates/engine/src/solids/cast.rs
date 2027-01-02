//! Все тела мира: чья это часть, какой формы и где у неё центр тяжести.
use super::{
    Units,
    actor::{Actor, step_at},
    fasten::{AnchorSource, Ending},
    films::{Film, Rings, STEPS_PER_FRAME, Shooting},
    gas::{Puff, warms_from},
    limp::{
        Asides, BondSource, Bonds, Bundle, BundleKind, Laid, Link, Owner, limbs_of, strands_of,
    },
    matter::Pour,
    waves::{Water, waves_span},
};
use crate::{
    model::{
        ids::ClipId,
        mask::MaskVector,
        physics::{LooksLike, MatterKind, MeetingRule, Physics, PhysicsKnob, PhysicsRole},
        settings::FrameSize,
        time::Time,
    },
    plan::{Company, Purpose, World, track::PlaybackClip},
};
use essence::Mark;
use physics::{
    Air, Basin, Body, Brittle, End, Form, Grain, Knot, Living, MOST_SHARDS, Outline, Piece,
    PieceKind, Pond, ReelShape, Tie,
};
use std::{collections::HashMap, ops::Range, sync::Arc};

pub(super) struct Cast {
    pub(super) units: Units,
    /// Препятствия — первыми: сосед у тела бывает не один десяток, и пол среди них важнее прочих.
    pub(super) actors: Vec<Actor>,
    pub(super) forms: Vec<Form>,
    /// Величина точки силуэта, по которому обвели форму, в единицах расчёта. Нет в списке — край известен точно: у букв и фигур он посчитан, а не снят.
    pub(super) dots: HashMap<usize, f32>,
    /// Твёрдые тела. Они в мире первые, за ними — узелки.
    pub(super) bodies: Vec<CastBody>,
    pub(super) strips: Vec<Strip>,
    pub(super) ties: Vec<Tie>,
    /// Сколько связей у каждого тела своих.
    own_ties: HashMap<usize, usize>,
    pub(super) anchors: Vec<AnchorSource>,
    pub(super) bonds: Bonds,
    pub(super) links: Arc<[Link]>,
    pub(super) joints: Vec<Link>,
    /// Концы пружин по номерам связей: узелков у пружины нет.
    pub(super) spring_ends: Vec<(usize, [Ending; 2])>,
    /// Во сколько раз вырастает надутый до конца мягкий клип и какой он величины.
    pub(super) growths: HashMap<usize, (f32, f32)>,
    /// Кто скреплён и поэтому друг с другом не сталкивается.
    pub(super) apart: Vec<(usize, usize)>,
    /// Кто бьётся. Его осколки стоят в конце всех тел.
    pub(super) brittle: Vec<Brittle>,
    pub(super) pours: Vec<Pour>,
    /// Сетка вещества. `None` — его в мире нет.
    pub(super) basin: Option<Basin>,
    /// Дым и огонь и воздух, в котором они живут.
    pub(super) puffs: Vec<Puff>,
    pub(super) air: Option<Air>,
    /// Рябь, сетка, на которой она живёт, и стороны кадра в единицах расчёта.
    pub(super) waters: Vec<Water>,
    pub(super) pond: Option<Pond>,
    pub(super) pond_frame: [f32; 2],
    /// Группы, которые проходят друг сквозь друга целиком. Первые — по одной на участника, дальше — куски из узелков.
    groups: Vec<Owner>,
    /// Графики, детали которых вошли в этот мир.
    companies: Vec<Company>,
}

/// Кусок из узелков среди тел мира.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Strip {
    pub(super) owner: Owner,
    pub(super) part: usize,
    pub(super) group: usize,
    /// Номер первого узелка среди всех тел.
    pub(super) first: usize,
    pub(super) kind: BundleKind,
    /// Соседи у этих узелков — уже среди всех тел.
    pub(super) knots: Vec<Knot>,
    /// Номер формы каждого.
    forms: Vec<usize>,
    /// Связи самой верёвки, подряд.
    pub(super) chain: Range<usize>,
    pub(super) columns: usize,
    pub(super) window: [MaskVector; 2],
    pub(super) cover: Option<Arc<Laid>>,
    pub(super) tears: Vec<Tear>,
    pub(super) ends: [Ending; 2],
    pub(super) asides: Asides,
}

essence::essence! {
    struct Strip { owner, first, forms, chain, knots }
    apart {
        part: "номер буквы: расчёту он не нужен",
        group: "следует из хозяина",
        kind: "следует из связей",
        columns: "нужно только рисованию",
        window: "нужно только рисованию",
        cover: "нужно только рисованию",
        tears: "нужно только рисованию",
        ends: "где концы, записано в шагах",
        asides: "нужно только рисованию",
    }
}

/// Какая порванная связь какого тела делает разрыв и где он.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tear {
    pub(super) body: usize,
    /// Какая по счёту связь среди своих у этого тела.
    pub(super) place: usize,
    pub(super) gap: usize,
}

impl Strip {
    pub(super) fn of(bundle: &Bundle, group: usize, first: usize) -> Self {
        let knots = bundle.knots.iter().map(|knot| Knot {
            around: knot.around.map(|beside| Some(first + beside?)),
            ..*knot
        });
        Self {
            owner: bundle.owner,
            part: bundle.part,
            group,
            first,
            kind: bundle.kind,
            knots: knots.collect(),
            forms: Vec::new(),
            chain: 0..0,
            columns: bundle.columns,
            window: bundle.window,
            cover: bundle.cover.clone(),
            tears: Vec::new(),
            ends: [Ending::Loose; 2],
            asides: [MaskVector::ZERO; 2],
        }
    }

    /// Та же связь, но с номерами узелков среди всех тел.
    pub(super) fn moved(&self, tie: Tie) -> Tie {
        let other = match tie.other {
            End::Body { body, arm } => End::Body {
                body: self.first + body,
                arm,
            },
            anchor @ End::Anchor(_) => anchor,
        };
        Tie {
            body: self.first + tie.body,
            other,
            ..tie
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CastBody {
    pub(super) actor: usize,
    /// Номер буквы или слова.
    pub(super) part: usize,
    pub(super) form: usize,
    /// Центр тяжести в точках самого предмета.
    pub(super) middle: [f32; 2],
    /// Форма у него на каждом кадре своя.
    pub(super) living: Option<LivingForms>,
}

essence::essence! {
    struct CastBody { actor, part, form, middle, living }
}

/// Снятые силуэты по клипам.
pub(super) type Films = HashMap<ClipId, Arc<Film>>;

/// Формы предмета, который меняется на глазах: по одной на кадр силуэта.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LivingForms {
    /// Номер первого кадра.
    pub(super) first: i64,
    /// `None` — на этом кадре предмета не видно.
    pub(super) forms: Vec<Option<usize>>,
}

essence::essence! {
    struct LivingForms { first, forms }
}

impl LivingForms {
    /// Между какими формами силуэт на этом шаге. `None` — его не видно.
    pub(super) fn at(&self, step: i64) -> Option<Living> {
        let frame = step.div_euclid(STEPS_PER_FRAME);
        let form = |frame: i64| {
            let place = usize::try_from(frame - self.first).ok()?;
            *self.forms.get(place)?
        };
        let (now, next) = (form(frame), form(frame + 1));
        // Предмет вошёл в кадр или вышел из него: перетекать форме не во что.
        let one = now.or(next)?;
        let part = |step: i64| (step - frame * STEPS_PER_FRAME) as f32 / STEPS_PER_FRAME as f32;
        Some(Living {
            between: [now.unwrap_or(one), next.unwrap_or(one)],
            parts: [part(step), part(step + 1)],
        })
    }
}

/// Кто участвует в мире и когда он идёт. Форм ещё нет: часть из них надо сначала снять.
pub(super) struct Troupe {
    units: Units,
    actors: Vec<Actor>,
    links: Vec<Link>,
    joints: Vec<Link>,
    matters: Vec<Link>,
    smokes: Vec<Link>,
    rippled: Vec<PlaybackClip>,
    frame: FrameSize,
    purpose: Purpose,
    companies: Vec<Company>,
    /// Первый и последний шаг.
    pub(super) span: (i64, i64),
}

impl Troupe {
    /// `None` — падать некому и лить нечего.
    pub(super) fn of(world: &World) -> Option<Self> {
        let mut actors = Actor::gather(&world.members, world.frame);
        actors.sort_by_key(|actor| actor.role != PhysicsRole::Obstacle);
        let links = Link::gather(&world.links);
        let matters = Link::gather(&world.matters);
        let is_gas = |link: &Link| {
            let kind = link.physics().and_then(Physics::matter);
            kind.is_some_and(MatterKind::is_gas)
        };
        let (smokes, matters): (Vec<_>, Vec<_>) = matters.into_iter().partition(is_gas);
        let falling = || {
            let actors = actors.iter();
            let actors =
                actors.filter_map(|actor| Some((actor.released()?, step_at(actor.end()?).0)));
            let ropes = links.iter().filter(|link| link.is_rope());
            let flows = ropes.chain(&matters);
            let flows = flows.map(|own| (own.steps().start, own.steps().end));
            let smokes = smokes.iter().map(|own| (warms_from(own), own.steps().end));
            let waves = world.rippled.iter().flat_map(waves_span);
            actors.chain(flows).chain(smokes).chain(waves)
        };
        // Лишний шаг перед первым отпусканием: по нему видно, с какой скоростью тело вели.
        let first = falling().map(|(released, _)| released).min()? - 1;
        let last = falling().map(|(_, end)| end).max()? + 1;
        Some(Self {
            units: Units::of(world.frame),
            span: (first, last.max(first + 1)),
            joints: Link::gather(&world.joints),
            matters,
            smokes,
            rippled: world.rippled.clone(),
            frame: world.frame,
            purpose: world.purpose,
            companies: world.companies.clone(),
            links,
            actors,
        })
    }

    pub(super) fn shootings(&self) -> Vec<(ClipId, Shooting)> {
        let actors = self.actors.iter();
        actors
            .flat_map(|actor| actor.shootings(self.span))
            .collect()
    }

    /// Собирает тела, когда все силуэты сняты.
    pub(super) fn into_cast(self, films: &Films) -> Cast {
        let (first, last) = self.span;
        let mut cast = Cast {
            units: self.units,
            actors: self.actors,
            forms: Vec::new(),
            dots: HashMap::new(),
            bodies: Vec::new(),
            strips: Vec::new(),
            ties: Vec::new(),
            own_ties: HashMap::new(),
            anchors: Vec::new(),
            bonds: Bonds::default(),
            links: self.links.into(),
            joints: self.joints,
            spring_ends: Vec::new(),
            growths: HashMap::new(),
            apart: Vec::new(),
            brittle: Vec::new(),
            pours: Vec::new(),
            basin: None,
            puffs: Vec::new(),
            air: None,
            waters: Vec::new(),
            pond: None,
            pond_frame: [0.0; 2],
            groups: Vec::new(),
            companies: self.companies,
        };
        cast.groups = (0..cast.actors.len()).map(Owner::Actor).collect();
        let frames = first.div_euclid(STEPS_PER_FRAME)..last.div_euclid(STEPS_PER_FRAME) + 2;
        let mut forms = Vec::new();
        let solids = cast.actors.iter().enumerate();
        for (number, actor) in solids.filter(|(_, actor)| !actor.role.is_limp()) {
            let stretch = actor.stretch();
            let dot = actor.dot(films).map(|dot| self.units.length(dot));
            if let Some(rings) = actor.living(films, frames.clone()) {
                let living = LivingForms {
                    first: frames.start,
                    forms: living_forms(&mut forms, rings, self.units),
                };
                let Some(form) = living.forms.iter().flatten().next() else {
                    continue;
                };
                let filmed = living.forms.iter().flatten().zip(dot.iter().cycle());
                cast.dots.extend(filmed.map(|(form, dot)| (*form, *dot)));
                cast.bodies.push(CastBody {
                    actor: number,
                    part: 0,
                    form: *form,
                    middle: [0.0; 2],
                    living: Some(living),
                });
                continue;
            }
            for (part, rings) in actor.outlines(films).into_iter().enumerate() {
                let scaled = rings.map(|rings| in_units(&rings, self.units));
                let Some(form) = scaled.and_then(|rings| Form::new(&Outline::Rings(rings))) else {
                    continue;
                };
                let middle = self.units.on_frame(form.middle());
                // Одинаковые буквы делят одну форму: поле расстояний у них общее.
                let known = forms.iter().position(|known: &Form| known.is_like(&form));
                let form = known.unwrap_or_else(|| {
                    forms.push(form);
                    forms.len() - 1
                });
                cast.dots.extend(dot.map(|dot| (form, dot)));
                cast.bodies.push(CastBody {
                    actor: number,
                    part,
                    form,
                    // Форма уже растянута вширь, а место предмета считается по нерастянутым точкам.
                    middle: [middle.x / stretch, middle.y],
                    living: None,
                });
            }
        }
        cast.forms = forms;
        cast.add_limp(films);
        cast.add_shards();
        cast.add_matter(self.matters, (self.frame, self.purpose), (first, last));
        cast.add_gas(self.smokes, (self.frame, self.purpose));
        cast.add_waves(self.rippled, self.frame);
        cast
    }
}

/// Формы силуэта. Предмет, который замер, на всех кадрах делит одну.
fn living_forms(
    forms: &mut Vec<Form>,
    frames: Vec<Option<Rings>>,
    units: Units,
) -> Vec<Option<usize>> {
    let mut last: Option<usize> = None;
    let frames = frames.into_iter().map(|rings| {
        let form = Form::of_silhouette(&in_units(&rings?, units))?;
        if let Some(last) = last.filter(|last| forms[*last].is_like(&form)) {
            return Some(last);
        }
        forms.push(form);
        last = Some(forms.len() - 1);
        last
    });
    frames.collect()
}

impl Cast {
    /// Добавляет всё, что гнётся, и связи. Верёвки — последними: им надо знать, за что цепляться.
    fn add_limp(&mut self, films: &Films) {
        for number in 0..self.actors.len() {
            if !self.actors[number].role.is_limp() {
                continue;
            }
            let mut bonds = std::mem::take(&mut self.bonds);
            let limbs = limbs_of(
                (number, &self.actors[number]),
                films,
                self.units,
                &mut bonds,
            );
            self.bonds = bonds;
            self.growths.insert(number, (limbs.growth, limbs.size));
            for bundle in limbs.bundles {
                // Мягкие буквы стукаются друг о друга, а узелки одной буквы — нет.
                let group = self.new_group(bundle.owner);
                let mut strip = Strip::of(&bundle, group, self.next_body());
                for thread in &bundle.ties {
                    self.add_tie(strip.moved(thread.tie), thread.gap, &mut strip);
                }
                self.lay(bundle, strip);
            }
        }
        for (number, link) in self.links.clone().iter().enumerate() {
            if link.is_rope() {
                let asides = self.asides_of(link);
                let strands = strands_of((number, link), asides, self.units, &mut self.bonds);
                self.tie_rope(number, link, strands);
            } else {
                self.tie_spring(number, link);
            }
        }
        for (number, joint) in self.joints.clone().iter().enumerate() {
            self.tie_joint(number, joint);
        }
        self.part_drawn_across();
    }

    pub(super) fn new_group(&mut self, owner: Owner) -> usize {
        self.groups.push(owner);
        self.groups.len() - 1
    }

    /// Номер, который получит следующий узелок.
    pub(super) fn next_body(&self) -> usize {
        let last = self.strips.last();
        last.map_or(self.bodies.len(), |strip| strip.first + strip.knots.len())
    }

    /// Сколько всего тел: твёрдых, узелков и осколков.
    pub(super) fn count(&self) -> usize {
        self.next_body() + self.shards()
    }

    /// Какая лента нужна этим телам, их веществу, дыму и ряби на `steps` шагов.
    pub(super) fn shape(&self, steps: usize) -> ReelShape {
        ReelShape {
            // В мире из одного вещества место стоит за телом, которого нет.
            bodies: self.count().max(1),
            steps,
            shards: self.shards(),
            grains: self.grains(),
            gas: self.air.as_ref().map_or(0, Air::words),
            waves: self.pond.as_ref().map_or(0, Pond::words),
        }
    }

    /// Сколько из них осколков.
    pub(super) fn shards(&self) -> usize {
        self.brittle.iter().map(|own| own.shards.len()).sum()
    }

    /// Оставляет осколкам место в конце: тогда номера остальных тел не меняются.
    fn add_shards(&mut self) {
        let mut next = self.next_body();
        for (whole, body) in self.bodies.iter().enumerate() {
            let actor = &self.actors[body.actor];
            let physics = actor.physics();
            let physics = physics.filter(|_| actor.role == PhysicsRole::Brittle);
            // Силуэт, который меняется на глазах, на осколки не режут: у него нет одной формы.
            let Some(physics) = physics.filter(|_| body.living.is_none()) else {
                continue;
            };
            let number = |knob| physics.number_at(knob, Time::ZERO).max(0.0);
            let count = (number(PhysicsKnob::Shards) as usize).clamp(1, MOST_SHARDS);
            self.brittle.push(Brittle {
                whole,
                shards: next..next + count,
                grain: match physics.looks_like() {
                    LooksLike::Glass => Grain::Glass,
                    LooksLike::Stone => Grain::Stone,
                    LooksLike::Wood => Grain::Wood,
                },
                seed: number(PhysicsKnob::Variant) as u32,
            });
            next += count;
        }
    }

    /// Записывает связь, а если от её разрыва картинка расходится — и место разрыва.
    pub(super) fn add_tie(&mut self, tie: Tie, gap: Option<usize>, strip: &mut Strip) {
        let body = tie.body;
        // Место связи среди своих у тела: по нему расчёт помнит, что порвано.
        let place = self.push_tie(tie);
        if let Some(gap) = gap {
            strip.tears.push(Tear { body, place, gap });
        }
    }

    /// Отдаёт, какая эта связь по счёту у своего тела.
    pub(super) fn push_tie(&mut self, tie: Tie) -> usize {
        let count = self.own_ties.entry(tie.body).or_default();
        *count += 1;
        self.ties.push(tie);
        *count - 1
    }

    pub(super) fn lay(&mut self, bundle: Bundle, mut strip: Strip) {
        let mut known: HashMap<[u32; 2], usize> = HashMap::new();
        for form in bundle.forms {
            let key = [form.radius(), form.area()].map(f32::to_bits);
            let number = *known.entry(key).or_insert_with(|| {
                self.forms.push(form);
                self.forms.len() - 1
            });
            strip.forms.push(number);
        }
        self.strips.push(strip);
    }

    pub(super) fn for_solver(&self) -> Vec<Body> {
        let solids = self.bodies.iter().enumerate();
        let solids = solids.map(|(number, body)| Body::solid(body.form, body.actor, number));
        let strips = self.strips.iter().enumerate();
        let knots = strips.flat_map(|(number, strip)| {
            let knots = strip.knots.iter().zip(&strip.forms);
            knots.map(move |(knot, form)| Body {
                form: *form,
                clip: strip.group,
                // Запись шага у куска одна на все узелки и стоит после записей твёрдых тел.
                moment: self.bodies.len() + number,
                knot: Some(*knot),
            })
        });
        let mut bodies: Vec<Body> = solids.chain(knots).collect();
        for own in &self.brittle {
            // Запись шага и группа у осколка те же, что у целого.
            let whole = bodies[own.whole];
            bodies.extend(own.shards.clone().map(|_| whole));
        }
        bodies
    }

    pub(super) fn pieces(&self) -> Vec<Piece> {
        let strips = self.strips.iter().map(|strip| Piece {
            knots: strip.first..strip.first + strip.knots.len(),
            kind: match strip.kind {
                BundleKind::Rope { .. } => PieceKind::Cord {
                    ties: strip.chain.clone(),
                },
                BundleKind::Cloth => PieceKind::Cloth,
                BundleKind::Jelly { bond } => PieceKind::Jelly { bond },
            },
        });
        strips.collect()
    }

    /// Кто сквозь кого проходит. Связь обоюдная: хватает слова одного из двоих.
    pub(super) fn strangers(&self) -> Vec<(usize, usize)> {
        let mut pairs = self.apart.clone();
        for (one, own) in self.groups.iter().enumerate() {
            // Узелки одного куска держат связи, а не столкновения.
            if one >= self.actors.len()
                && !matches!(own, Owner::Matter(_) | Owner::Gas(_) | Owner::Waves)
            {
                pairs.push((one, one));
            }
            for (other, met) in self.groups.iter().enumerate().skip(one + 1) {
                let agree = || {
                    self.agrees(*own, *met)
                        && self.agrees(*met, *own)
                        && self.companies_agree(*own, *met)
                };
                if own != met && !agree() {
                    pairs.push((one, other));
                }
            }
        }
        pairs
    }

    fn agrees(&self, own: Owner, other: Owner) -> bool {
        if let Some(is_met) = self.by_form(own, other) {
            return is_met;
        }
        // Круги на воде — след предмета, а не помеха ему: выбирать их в списке столкновений негде.
        if other == Owner::Waves {
            return true;
        }
        let Some(physics) = self.physics_of(own) else {
            return true;
        };
        self.accepts(physics, other)
    }

    /// Пускает ли к себе другого тот, у кого такое правило. Деталь графики зовут и её именем, и именем графики.
    fn accepts(&self, physics: &Physics, other: Owner) -> bool {
        let names = || {
            let mut ids = self.ids_of(other);
            ids.extend(self.company_of(other).map(|company| company.holder));
            physics.named().iter().any(|named| ids.contains(named))
        };
        match physics.meeting_rule() {
            MeetingRule::Everything => true,
            MeetingRule::Only => names(),
            MeetingRule::Except => !names(),
        }
    }

    fn ids_of(&self, owner: Owner) -> Vec<ClipId> {
        match owner {
            Owner::Actor(actor) => self.actors[actor].ids().collect(),
            Owner::Rope(rope) => self.links[rope].ids().collect(),
            Owner::Matter(own) => self.pours[own].ids().collect(),
            Owner::Gas(own) => self.puffs[own].ids().collect(),
            Owner::Waves => Vec::new(),
        }
    }

    /// Графика, вместе с которой участник вошёл в общий мир.
    fn company_of(&self, owner: Owner) -> Option<&Company> {
        let own = self.ids_of(owner).first().copied()?;
        let mut companies = self.companies.iter();
        companies.find(|company| company.clips.contains(&own))
    }

    /// Согласны ли графики двоих: детали одной и той же решают сами, а с чужими — ещё и правило самой графики.
    fn companies_agree(&self, own: Owner, other: Owner) -> bool {
        let (one, two) = (self.company_of(own), self.company_of(other));
        let holder = |company: Option<&Company>| company.map(|own| own.holder);
        if holder(one) == holder(two) {
            return true;
        }
        let lets_in = |company: Option<&Company>, other| {
            other == Owner::Waves || company.is_none_or(|own| self.accepts(&own.rule, other))
        };
        lets_in(one, other) && lets_in(two, own)
    }

    /// Встречается ли предмет, который дал веществу форму, с этим веществом и с остальными. `None` — решает обычное
    /// правило.
    fn by_form(&self, own: Owner, other: Owner) -> Option<bool> {
        let Owner::Actor(actor) = own else {
            return None;
        };
        let is_own = |body: usize| {
            self.bodies
                .get(body)
                .is_some_and(|body| body.actor == actor)
        };
        if let Owner::Matter(matter) = other {
            let pour = &self.pours[matter];
            if let Some(body) = pour.object().filter(|body| is_own(*body)) {
                // Сосуд держит вещество всегда, а то, что рассыпалось, само себе не помеха.
                return Some(pour.is_held_in(body));
            }
        }
        self.actors[actor].is_silent().then_some(false)
    }

    fn physics_of(&self, owner: Owner) -> Option<&Physics> {
        match owner {
            Owner::Actor(actor) => self.actors[actor].physics(),
            Owner::Rope(rope) => self.links[rope].physics(),
            Owner::Matter(own) => self.pours[own].physics(),
            Owner::Gas(own) => self.puffs[own].physics(),
            Owner::Waves => None,
        }
    }

    /// Отпечаток самих тел. Миры с разными отпечатками считают порознь с первого шага, а файл с посчитанным носит его в имени.
    pub(super) fn print(&self) -> u64 {
        // Без `..`: о новом поле надо решить, меняет ли оно падение.
        let Self {
            units: Units { pixels },
            // Кто участвует, назвал документ, а что они делают, записано в шагах.
            actors: _,
            links: _,
            joints: _,
            forms,
            // Следует из картинки, а меняет только то, насколько похожим верят.
            dots: _,
            bodies,
            strips,
            ties,
            // Сосчитаны по самим связям.
            own_ties: _,
            // Где точки опоры стоят, записано в шагах.
            anchors: _,
            bonds: Bonds(bonds),
            spring_ends: _,
            // Нужно только рисованию.
            growths: _,
            // Кто с кем не сталкивается, сведено в `strangers`.
            apart: _,
            groups: _,
            companies: _,
            brittle,
            basin,
            pours,
            air,
            puffs,
            pond,
            // Сами волны записаны в шагах, а сторона кадра названа сеткой.
            waters: _,
            pond_frame: _,
        } = self;
        let forms: Vec<_> = forms.iter().map(Form::print).collect();
        let mut mark = Mark::default();
        mark.tell(bodies);
        mark.tell(&forms);
        mark.tell(strips);
        mark.tell(ties);
        mark.tell(brittle);
        mark.tell(basin);
        mark.tell(pours);
        mark.tell(air);
        mark.tell(puffs);
        mark.tell(pond);
        mark.tell(bonds);
        mark.tell(&self.strangers());
        mark.tell(pixels);
        mark.number()
    }

    /// Центр тяжести в единицах расчёта, растянутый вширь вместе с самой формой.
    pub(super) fn middle_of(&self, body: &CastBody) -> [f32; 2] {
        let [x, y] = body.middle;
        let stretch = self.actors[body.actor].stretch();
        [x * stretch, y].map(|side| self.units.length(side))
    }

    /// Вес одного узелка куска: все они весят поровну.
    pub(super) fn mass_of(&self, strip: &Strip) -> f32 {
        let form = strip.forms.first().and_then(|form| self.forms.get(*form));
        form.map_or(0.0, Form::area)
    }

    /// Чем правит каждая запись связей, по порядку.
    pub(super) fn bond_sources(&self) -> &[BondSource] {
        &self.bonds.0
    }
}

fn in_units(rings: &[Vec<[f32; 2]>], units: Units) -> Vec<Vec<[f32; 2]>> {
    let rings = rings.iter();
    rings
        .map(|ring| {
            let points = ring.iter();
            points
                .map(|point| point.map(|side| units.length(side)))
                .collect()
        })
        .collect()
}
