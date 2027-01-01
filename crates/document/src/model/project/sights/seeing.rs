//! Что клип видит вокруг, чтобы встать на место: чужие клипы, по ветке на каждую связь.
//!
//! О чужом клипе спрашивают не всё подряд: предмет на съёмке ведёт своим местом, и какого она размера, неважно. Поэтому круг — это не второй раз
//! тот же клип, а второй раз тот же вопрос. Титр едет на плашке, а плашка растёт по титру: ждут они друг друга только с виду.
//!
//! Клип, который нужен нескольким, во взгляде один: ветки сходятся, и длинная цепочка растёт ровно. Собирают его списком, от тех, кто ни от кого не
//! зависит: цепочка бывает длиннее, чем хватило бы стека.
use super::{
    ClipSights, ObjectView, PiecesView, Stage, answers::Recent, circles::Questions, likeness::Twin,
};
use crate::model::{
    creative::EffectStack,
    ids::{ClipId, ObjectId},
    knowledge::Knowledge,
    mask::MaskStack,
    media::MediaKind,
    project::{Clip, Project, Track, leaning::Aspect},
    settings::FrameSize,
    shape::LineEnd,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

/// Клип с предметом, до которого дальше этого, на привязанное не влияет.
const NEARBY: Time = Time::from_ticks(TICKS_PER_SECOND);

/// Клип и номер его дорожки.
type Seat<'a> = (usize, &'a Clip);

/// Среди чего ищут соседей клипа и что об этом посчитано.
pub(super) struct Around<'a> {
    document: &'a Project,
    tracks: &'a [Track],
    knowledge: &'a Knowledge,
    /// Клип, который поставили вместо того, что лежит на дорожке под тем же номером.
    instead: Option<&'a Clip>,
    seats: RefCell<Seats<'a>>,
}

/// Кто на какой дорожке: список собирают, только когда ищут многих.
#[derive(Default)]
struct Seats<'a> {
    /// Сколько раз уже искали перебором.
    searches: usize,
    all: Option<HashMap<ClipId, Seat<'a>>>,
}

/// Столько раз дешевле перебрать дорожки, чем составить по ним список. На ответ не влияет, поэтому не настройка.
const SEARCHES_WITHOUT_LIST: usize = 16;

impl<'a> Around<'a> {
    fn new(document: &'a Project, tracks: &'a [Track], knowledge: &'a Knowledge) -> Self {
        Self {
            document,
            tracks,
            knowledge,
            instead: None,
            seats: RefCell::default(),
        }
    }

    fn clips(&self) -> impl Iterator<Item = &'a Clip> + use<'a> {
        self.tracks.iter().flat_map(|track| track.clips())
    }

    fn seat_of(&self, clip: ClipId) -> Option<Seat<'a>> {
        let rows = self.tracks.iter().enumerate();
        let mut seats = self.seats.borrow_mut();
        seats.searches += 1;
        if seats.searches <= SEARCHES_WITHOUT_LIST {
            return rows
                .into_iter()
                .find_map(|(row, track)| Some((row, track.clip(clip)?)));
        }
        let all = seats.all.get_or_insert_with(|| {
            let clips =
                rows.flat_map(|(row, track)| track.clips().iter().map(move |own| (row, own)));
            clips.map(|seat| (seat.1.id(), seat)).collect()
        });
        all.get(&clip).copied()
    }

    fn find(&self, clip: ClipId) -> Option<&'a Clip> {
        let instead = self.instead.filter(|own| own.id() == clip);
        instead.or_else(|| self.seat_of(clip).map(|(_, clip)| clip))
    }

    /// Едет ли клип вместе со всем, за чем стоит в ряду. Если нет, место в ряду зависит ещё и от того, куда его несут.
    fn rides_with_neighbours(&self, clip: &Clip) -> bool {
        let pieces = clip.beside().into_iter().flat_map(|own| &own.pieces);
        let mut neighbours = pieces.filter_map(|piece| self.find(*piece));
        neighbours.all(|neighbour| clip.rides_with(neighbour))
    }

    /// Стоит ли титр на плашке так, что его место на ней от места самой плашки не зависит. Иначе его ловят по кадру.
    fn sits_on(&self, title: &Clip, plate: ClipId) -> bool {
        let mut above = Some(title);
        // Кругов среди родителей не бывает, но счёт всё равно ограничен числом клипов.
        for _ in self.clips() {
            let Some(clip) = above.filter(|clip| clip.follow().is_none()) else {
                return false;
            };
            let Some(own) = clip
                .belonging()
                .filter(|_| self.rides_with_neighbours(clip))
            else {
                return false;
            };
            if own.pieces.contains(&plate) {
                return true;
            }
            above = own.pieces.first().and_then(|parent| self.find(*parent));
        }
        false
    }

    fn hugs_strangers(&self, plate: &Clip) -> bool {
        let titles = plate.shape().into_iter().flat_map(|shape| shape.wraps());
        let mut titles = titles.flatten().filter_map(|title| self.find(*title));
        titles.any(|title| !self.sits_on(title, plate.id()))
    }

    /// Взгляд клипа, который ни за кого не держится.
    fn alone(&self, clip: &Clip) -> ClipSights {
        let document = self.document;
        let bodies = clip
            .asks_physics()
            .then(|| self.knowledge.seen_bodies(document));
        ClipSights {
            steady: document.steady_picture(self.tracks, clip, self.knowledge),
            frame: document.frame_of(self.tracks),
            leaning: bodies.clone(),
            bodies,
            ..ClipSights::default()
        }
    }

    fn view_of(&self, object: ObjectId, stages: &[Arc<Stage>]) -> Option<Arc<ObjectView>> {
        let object = self.document.objects.get(object)?;
        Some(Arc::new(ObjectView {
            object: object.clone(),
            picture_width: self.document.picture_width(object)?,
            stages: stages.to_vec(),
            is_own: false,
        }))
    }

    /// Предметы этого самого файла для масок клипа: они едут вместе с его же картинкой.
    fn own_objects(&self, clip: &Clip, sights: &ClipSights) -> Vec<Arc<ObjectView>> {
        let Some(media) = clip.media_source() else {
            return Vec::new();
        };
        let mut wanted: Vec<ObjectId> = Vec::new();
        let follows = clip.all_masks().filter_map(|(_, mask)| mask.follow());
        for object in follows.map(|follow| follow.object) {
            if !wanted.contains(&object) {
                wanted.push(object);
            }
        }
        // Общая правка несёт маску и на клипы с другими файлами, а там её предмета нет.
        let known = wanted
            .into_iter()
            .filter_map(|object| self.document.objects.get(object));
        let own = known.filter(|object| object.source() == media);
        let stage = Arc::new(Stage::new(clip, sights.clone()));
        let views = own.filter_map(|object| {
            Some(Arc::new(ObjectView {
                object: object.clone(),
                picture_width: self.document.picture_width(object)?,
                stages: vec![Arc::clone(&stage)],
                is_own: true,
            }))
        });
        views.collect()
    }

    /// Без чего не ответить на вопрос.
    pub(super) fn needs_of(&self, question: Question) -> Vec<Need> {
        let Some(clip) = self.find(question.clip) else {
            return Vec::new();
        };
        match question.aspect {
            Aspect::Place => self.needs_of_place(clip),
            Aspect::Ride => self.needs_of_ride(clip, question.up_to),
            Aspect::Size => self.needs_of_size(clip),
        }
    }

    /// За кем клип стоит в ряду.
    fn needs_of_place(&self, clip: &Clip) -> Vec<Need> {
        let Some(beside) = clip.beside() else {
            return Vec::new();
        };
        let rides_along = self.rides_with_neighbours(clip);
        let asked = if rides_along {
            Asked::IN_LINE
        } else {
            Asked::PICTURE
        };
        let mut needs = vec![self.pieces(Tie::Neighbour, &beside.pieces, |_| asked)];
        // Линия, чьи концы кто-то держит, равняется такой, какой её нарисовали.
        if !clip.has_led_ends() {
            needs.push(Need::Own(Aspect::Size));
        }
        if !rides_along {
            needs.push(Need::Own(Aspect::Ride));
        }
        needs
    }

    /// Кто клип несёт.
    fn needs_of_ride(&self, clip: &Clip, up_to: Option<ClipId>) -> Vec<Need> {
        let follow = clip.follow();
        let carrier = follow
            .and_then(|follow| self.others_with(Tie::Carrier(follow.object), clip, follow.object));
        let own = clip.belonging();
        let own = own.filter(|own| up_to.is_none_or(|plate| !own.pieces.contains(&plate)));
        let parent = own.map(|own| {
            let asked = Asked {
                up_to,
                ..Asked::STANCE
            };
            self.pieces(Tie::Parent, &own.pieces, |_| asked)
        });
        carrier.into_iter().chain(parent).collect()
    }

    /// По чему клип меряет себя: за что держатся концы линии и какие титры облегает плашка.
    fn needs_of_size(&self, clip: &Clip) -> Vec<Need> {
        let mut needs = Vec::new();
        if clip.has_led_ends() || self.hugs_strangers(clip) {
            // Чужое место известно в кадре, и своё надо вычесть.
            needs.extend([Need::Own(Aspect::Place), Need::Own(Aspect::Ride)]);
        }
        for end in LineEnd::BOTH {
            let tie = clip.shape().and_then(|shape| shape.tie(end));
            let held =
                tie.and_then(|tie| self.others_with(Tie::End(end, tie.object), clip, tie.object));
            needs.extend(held);
        }
        let grips = clip.physics().filter(|_| clip.tether().is_some());
        for (end, grip) in grips.into_iter().flat_map(|own| own.grips()).enumerate() {
            let held = grip.as_ref();
            needs.extend(
                held.map(|grip| self.pieces(Tie::Grip(end), &grip.pieces, |_| Asked::STANCE)),
            );
        }
        for pieces in clip.shape().into_iter().flat_map(|shape| shape.wraps()) {
            let asked = |title: &Clip| Asked {
                up_to: self.sits_on(title, clip.id()).then(|| clip.id()),
                ..Asked::PICTURE
            };
            needs.push(self.pieces(Tie::Wrapped, pieces, asked));
        }
        needs
    }

    /// То, чего никто другой у этого клипа не спрашивает: оно нужно лишь затем, чтобы его нарисовать.
    fn needs_of_drawing(&self, clip: &Clip) -> Vec<Need> {
        let guide = clip.copies();
        let guide = guide.map(|copies| self.pieces(Tie::Guide, copies.guide(), |_| Asked::PICTURE));
        let source = clip.simulation();
        let source = source
            .map(|simulation| self.pieces(Tie::Source, simulation.source(), |_| Asked::PICTURE));
        let mut wanted: Vec<ObjectId> = Vec::new();
        for (_, mask) in clip.all_masks() {
            if let Some(follow) = mask.follow()
                && !wanted.contains(&follow.object)
            {
                wanted.push(follow.object);
            }
        }
        // На клипе с файлом маска знает только предметы этого файла, и ответ о них у клипа свой.
        let wanted = wanted.into_iter().filter(|_| clip.media_source().is_none());
        let masks = wanted.filter_map(|object| self.others_with(Tie::Mask(object), clip, object));
        guide.into_iter().chain(source).chain(masks).collect()
    }

    /// Куски одного клипа по порядку времени.
    fn pieces(&self, tie: Tie, pieces: &[ClipId], asked_of: impl Fn(&Clip) -> Asked) -> Need {
        let known = pieces.iter().filter_map(|piece| self.seat_of(*piece));
        let mut known: Vec<Seat<'a>> = known.collect();
        known.sort_by_key(|(row, clip)| (clip.start().ticks(), *row));
        known.dedup_by_key(|(_, clip)| clip.id());
        let known = known
            .into_iter()
            .map(|(_, clip)| (clip.id(), asked_of(clip)));
        Need::Others(tie, known.collect())
    }

    /// Предмет на других клипах: сначала под этим, от ближнего к дальнему, затем над ним.
    fn others_with(&self, tie: Tie, clip: &Clip, object: ObjectId) -> Option<Need> {
        let source = self.document.objects.get(object)?.source();
        let (own, _) = self.seat_of(clip.id())?;
        // Верхняя дорожка в списке первая.
        let (above, below) = self.tracks.split_at(own);
        let near = nearby(clip.timeline());
        let shows = |other: &&Clip| {
            other.media_source() == Some(source)
                && other.stream() == MediaKind::Video
                && other.enabled()
                && other.id() != clip.id()
                && other.start() < near.1
                && near.0 < other.end()
        };
        let tracks = below.iter().chain(above.iter().rev());
        let clips = tracks.flat_map(|track| track.clips()).filter(shows);
        Some(Need::Others(
            tie,
            clips.map(|clip| (clip.id(), Asked::STANCE)).collect(),
        ))
    }
}

/// Что спрашивают у чужого клипа.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Asked {
    aspects: &'static [Aspect],
    /// До какой плашки считать езду: дальше вопрос задаёт она сама. `None` — до конца.
    up_to: Option<ClipId>,
}

impl Asked {
    /// Где он в кадре: этого хватает, чтобы ехать за ним или держаться за него.
    const STANCE: Self = Self::all_of(&[Aspect::Place, Aspect::Ride]);
    /// Где он в ряду, если едут оба одинаково.
    const IN_LINE: Self = Self::all_of(&[Aspect::Place, Aspect::Size]);
    /// Весь его рисунок в кадре.
    const PICTURE: Self = Self::all_of(&[Aspect::Place, Aspect::Ride, Aspect::Size]);

    const fn all_of(aspects: &'static [Aspect]) -> Self {
        Self {
            aspects,
            up_to: None,
        }
    }

    pub(super) fn questions(self, clip: ClipId) -> impl Iterator<Item = Question> {
        let aspects = self.aspects.iter();
        aspects.map(move |aspect| Question {
            aspect: *aspect,
            clip,
            // Ни ряд, ни размер такого титра от плашки не зависят: вопрос о них тот же самый.
            up_to: self.up_to.filter(|_| *aspect == Aspect::Ride),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Question {
    pub(super) clip: ClipId,
    pub(super) aspect: Aspect,
    up_to: Option<ClipId>,
}

/// Чем клип держится за другие: в каком месте взгляда лежит ответ.
#[derive(Clone, Copy)]
pub(super) enum Tie {
    Neighbour,
    Carrier(ObjectId),
    Parent,
    End(LineEnd, ObjectId),
    Grip(usize),
    Wrapped,
    Guide,
    Source,
    Mask(ObjectId),
}

impl Tie {
    /// Ищут ли предмет по всему монтажу: тогда клип, от которого ответа не дождаться, остальным не помеха. Куски одного клипа — одно целое: иначе титр мерил
    /// бы свою плашку по чужой её половине.
    const fn is_object(self) -> bool {
        matches!(self, Self::Carrier(_) | Self::End(..) | Self::Mask(_))
    }
}

/// Без чего на вопрос не ответить.
pub(super) enum Need {
    /// Другой вопрос о том же клипе.
    Own(Aspect),
    Others(Tie, Vec<Wanted>),
}

impl Need {
    pub(super) fn questions(&self, by: Question) -> impl Iterator<Item = Question> + '_ {
        let (own, others) = match self {
            Self::Own(aspect) => {
                let question = Question {
                    clip: by.clip,
                    aspect: *aspect,
                    up_to: None,
                };
                (Some(question), &[][..])
            }
            Self::Others(_, clips) => (None, clips.as_slice()),
        };
        let others = others
            .iter()
            .flat_map(|(clip, asked)| asked.questions(*clip));
        own.into_iter().chain(others)
    }
}

/// Чужой клип с тем, что у него спросили: во взгляде он один, сколько бы ветвей к нему ни вело.
type Wanted = (ClipId, Asked);

/// Взгляды открытого монтажа, собранные для показа. Пока документ не поменяли, каждый клип собирают один раз, сколько бы панелей о нём ни спросили.
///
/// Копия начинает с чистого листа: её заводят ради других ответов служб, а взгляд от них зависит.
#[derive(Default)]
pub(in crate::model) struct Sighted(Mutex<Option<SightedProject>>);

struct SightedProject {
    /// Тот самый документ: пока он здесь, место его клипов в памяти никто другой не займёт.
    document: Project,
    gathered: Gathered,
    sights: HashMap<ClipId, ClipSights>,
}

impl Clone for Sighted {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Sighted {
    /// Взгляд клипа, который лежит в открытом монтаже `document`. `None` — здесь ответить нельзя, и его собирают отдельно.
    fn sights_of(
        &self,
        document: &Project,
        clip: &Clip,
        knowledge: &Knowledge,
    ) -> Option<ClipSights> {
        let is_own = |track: &Track| {
            track
                .clips()
                .as_ptr_range()
                .contains(&std::ptr::from_ref(clip))
        };
        if !document.tracks().iter().any(is_own) {
            return None;
        }
        // Соседний поток уже собирает: ждать его незачем, свой ответ будет тем же.
        let mut kept = self.0.try_lock().ok()?;
        if kept
            .as_ref()
            .is_some_and(|kept| !kept.document.is_same(document))
        {
            *kept = None;
        }
        let kept = kept.get_or_insert_with(|| SightedProject {
            document: document.clone(),
            gathered: Gathered::default(),
            sights: HashMap::new(),
        });
        if let Some(known) = kept.sights.get(&clip.id()) {
            return Some(known.clone());
        }
        let around = Around::new(document, document.tracks(), knowledge);
        let sights = kept.gathered.sights_of(&around, clip);
        kept.sights.insert(clip.id(), sights.clone());
        Some(sights)
    }
}

/// Взгляды клипов одного монтажа. Клип, за который держатся многие, у всех один и тот же: собирают его один раз.
pub struct Lookout<'a> {
    around: Around<'a>,
    gathered: RefCell<Gathered>,
}

#[derive(Default)]
struct Gathered {
    questions: Questions,
    ready: HashMap<Wanted, Arc<Stage>>,
}

impl<'a> Lookout<'a> {
    fn new(around: Around<'a>) -> Self {
        Self {
            around,
            gathered: RefCell::default(),
        }
    }

    pub const fn document(&self) -> &'a Project {
        self.around.document
    }

    /// Дорожки, среди которых ищут соседей.
    pub const fn tracks(&self) -> &'a [Track] {
        self.around.tracks
    }

    pub const fn knowledge(&self) -> &'a Knowledge {
        self.around.knowledge
    }

    /// Всё, от чего зависит место клипа `clip` и его картинка.
    pub fn sights_of(&self, clip: &Clip) -> ClipSights {
        let around = &self.around;
        if !clip.asks_for_places() {
            return around.alone(clip);
        }
        let own = around.find(clip.id());
        if own.is_some_and(|own| std::ptr::eq(own, clip) || own == clip) {
            return self.gathered.borrow_mut().sights_of(around, clip);
        }
        // Спрашивают о клипе, которого на дорожке нет: остальным о нём знать не надо.
        let instead = Around {
            instead: Some(clip),
            ..Around::new(around.document, around.tracks, around.knowledge)
        };
        Gathered::default().sights_of(&instead, clip)
    }

    /// Круг, по которому клип ждёт своего же места: клипы по порядку вопросов. Такие стоят, как их поставили. `None` — круга нет.
    ///
    /// Родителей и соседей по кругу правка не даёт, а файл при открытии теряет. Но предмет на съёмке и верёвка вправе держаться за что угодно, и
    /// круг через них бывает настоящим.
    pub fn circle_of(&self, clip: &Clip) -> Option<Vec<ClipId>> {
        if !clip.asks_for_places() {
            return None;
        }
        let questions = &mut self.gathered.borrow_mut().questions;
        questions.learn(&self.around, Asked::PICTURE.questions(clip.id()));
        questions.circle_of(clip.id())
    }
}

impl Gathered {
    /// Взгляд клипа, который стоит среди `around`.
    fn sights_of(&mut self, around: &Around<'_>, clip: &Clip) -> ClipSights {
        let drawing = around.needs_of_drawing(clip);
        let by = Question {
            clip: clip.id(),
            aspect: Aspect::Place,
            up_to: None,
        };
        let own = Asked::PICTURE.questions(clip.id());
        let drawn = drawing.iter().flat_map(|need| need.questions(by));
        self.questions.learn(around, own.chain(drawn));
        let mut needs = self.needs(clip.id(), Asked::PICTURE);
        needs.extend(drawing.into_iter().filter_map(|need| match need {
            Need::Others(tie, clips) => Some((tie, clips)),
            Need::Own(_) => None,
        }));
        self.gather(around, &needs);
        let mut sights = around.alone(clip);
        self.fill(around, &mut sights, needs);
        sights.masks.extend(around.own_objects(clip, &sights));
        sights
    }

    /// Всё, что нужно этому клипу от других, вместе с тем, что нужно ему от самого себя. Вопрос, который ждёт сам себя, сюда не попадает: клип стоит, как его
    /// поставили.
    fn needs(&self, clip: ClipId, asked: Asked) -> Vec<(Tie, Vec<Wanted>)> {
        let mut waiting: Vec<Question> = asked.questions(clip).collect();
        waiting.reverse();
        let mut answered: HashSet<Question> = HashSet::new();
        let mut found = Vec::new();
        while let Some(question) = waiting.pop() {
            if !answered.insert(question) {
                continue;
            }
            for need in self.questions.needs(question) {
                let is_cut = |asked: Question| self.questions.is_cut(question, asked);
                match need {
                    Need::Own(_) => {
                        waiting.extend(need.questions(question).filter(|own| !is_cut(*own)));
                    }
                    Need::Others(tie, clips) => {
                        let waits = |(clip, asked): &Wanted| asked.questions(*clip).any(is_cut);
                        let kept: Vec<_> =
                            clips.iter().filter(|own| !waits(own)).copied().collect();
                        if kept.len() == clips.len() || tie.is_object() {
                            found.push((*tie, kept));
                        }
                    }
                }
            }
        }
        found
    }

    /// Собирает чужие клипы, от которых зависит `needs`: сперва тех, кто сам ни от кого не зависит.
    fn gather(&mut self, around: &Around<'_>, needs: &[(Tie, Vec<Wanted>)]) {
        let wanted = needs.iter().flat_map(|(_, clips)| clips);
        let mut waiting: Vec<Wanted> = wanted.copied().collect();
        while let Some(name) = waiting.last().copied() {
            let (id, asked) = name;
            let clip = around.find(id).filter(|_| !self.ready.contains_key(&name));
            let Some(clip) = clip else {
                waiting.pop();
                continue;
            };
            let own = self.needs(id, asked);
            let others = own.iter().flat_map(|(_, clips)| clips);
            let before = waiting.len();
            waiting.extend(others.filter(|name| !self.ready.contains_key(name)));
            if waiting.len() > before {
                continue;
            }
            waiting.pop();
            let mut sights = around.alone(clip);
            sights.carried_up_to = asked.up_to;
            self.fill(around, &mut sights, own);
            self.ready.insert(name, Arc::new(Stage::new(clip, sights)));
        }
    }

    /// Раскладывает готовое по местам взгляда.
    fn fill(&self, around: &Around<'_>, sights: &mut ClipSights, needs: Vec<(Tie, Vec<Wanted>)>) {
        for (tie, clips) in needs {
            let ready = clips.iter().filter_map(|name| self.ready.get(name));
            let stages: Vec<Arc<Stage>> = ready.cloned().collect();
            if stages.is_empty() {
                continue;
            }
            // Расчёт физики у клипов одного монтажа один, и которым путём до него дошли, неважно.
            let leaning = stages.iter().find_map(|stage| stage.sights.leaning.clone());
            sights.leaning = sights.leaning.take().or(leaning);
            let object = |object| around.view_of(object, &stages);
            let pieces = || {
                Some(Arc::new(PiecesView {
                    pieces: stages.clone(),
                }))
            };
            match tie {
                Tie::Neighbour => sights.neighbour = pieces(),
                Tie::Parent => sights.parent = pieces(),
                Tie::Grip(end) => sights.grips[end] = pieces(),
                Tie::Wrapped => sights.wrapped.extend(pieces()),
                Tie::Guide => sights.guide = pieces(),
                Tie::Source => sights.source = pieces(),
                Tie::Carrier(own) => sights.carrier = object(own),
                Tie::End(end, own) => sights.ends[end as usize] = object(own),
                Tie::Mask(own) => sights.masks.extend(object(own)),
            }
        }
    }
}

impl Project {
    /// Предметы, за которыми едет клип открытого монтажа.
    pub fn sights_of(&self, clip: ClipId, knowledge: &Knowledge) -> ClipSights {
        self.clip(clip)
            .map(|clip| self.sights_among(self.tracks(), clip, knowledge))
            .unwrap_or_default()
    }

    /// Кадр монтажа с дорожками `tracks`. Открытый монтаж бывает показан в другом формате, а вложенные живут в
    /// кадре материала.
    pub fn frame_of(&self, tracks: &[Track]) -> FrameSize {
        if std::ptr::eq(tracks, self.tracks()) {
            self.settings().frame_size()
        } else {
            self.settings().material_frame()
        }
    }

    /// Взгляды всех клипов монтажа с дорожками `tracks`: берут её, когда клипов много.
    pub fn lookout<'a>(&'a self, tracks: &'a [Track], knowledge: &'a Knowledge) -> Lookout<'a> {
        Lookout::new(Around::new(self, tracks, knowledge))
    }

    /// Взгляд одного клипа любого монтажа: `tracks` — дорожки, среди которых он стоит.
    pub fn sights_among(&self, tracks: &[Track], clip: &Clip, knowledge: &Knowledge) -> ClipSights {
        // Открытый монтаж показывают каждый кадр, и спрашивают о его клипах все панели сразу.
        let is_open = std::ptr::eq(tracks, self.tracks()) && clip.asks_for_places();
        let sighted = knowledge.sighted().filter(|_| is_open);
        let known = sighted.and_then(|sighted| sighted.sights_of(self, clip, knowledge));
        known.unwrap_or_else(|| self.lookout(tracks, knowledge).sights_of(clip))
    }

    /// Круг, по которому клип `clip` открытого монтажа ждёт своего же места ([`Lookout::circle_of`]).
    pub fn circle_around(&self, clip: &Clip) -> Option<Vec<ClipId>> {
        // Круг — дело связей: посчитанное о файлах на него не влияет.
        let knowledge = Knowledge::default();
        self.lookout(self.tracks(), &knowledge).circle_of(clip)
    }

    /// Все клипы проекта, которые ждут своего же места, каждый со своим кругом.
    pub fn circles_everywhere(&self) -> Vec<(ClipId, Vec<ClipId>)> {
        let knowledge = Knowledge::default();
        let mut waiting = Vec::new();
        for (_, montage) in self.sequences() {
            let lookout = self.lookout(montage.tracks(), &knowledge);
            let clips = montage.tracks().iter().flat_map(|track| track.clips());
            waiting.extend(clips.filter_map(|clip| Some((clip.id(), lookout.circle_of(clip)?))));
        }
        waiting
    }
}

impl Clip {
    /// Зависит ли место клипа от других.
    fn asks_for_places(&self) -> bool {
        self.leans_on_others() || self.watches_objects()
    }
}

impl Stage {
    fn new(clip: &Clip, sights: ClipSights) -> Self {
        let mut clip = clip.clone();
        clip.effects = EffectStack::default();
        clip.masks = MaskStack::default();
        clip.silhouette = MaskStack::default();
        Self {
            clip,
            sights: ClipSights {
                masks: Vec::new(),
                ..sights
            },
            recent: Recent::default(),
            twin: Twin::default(),
        }
    }
}

fn nearby(range: TimeRange) -> (Time, Time) {
    let near = NEARBY.ticks();
    (
        Time::from_ticks(range.start().ticks().saturating_sub(near)),
        Time::from_ticks(range.end().ticks().saturating_add(near)),
    )
}
