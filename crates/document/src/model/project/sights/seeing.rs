//! Взгляд: чужие клипы, без которых клип не поставить на место.
//!
//! Клип, который нужен нескольким, во взгляде один: ветки сходятся, и длинная цепочка растёт ровно. Собирают его списком, от тех, кто ни от кого не
//! зависит: цепочка бывает длиннее, чем хватило бы стека.
use super::{
    ClipSights, ObjectView, PiecesView, Stage,
    answers::Recent,
    circles::Questions,
    likeness::Twin,
    needs::{Around, Asked, Need, Question, Tie, Wanted},
};
use crate::model::{
    creative::EffectStack,
    ids::{ClipId, ObjectId},
    knowledge::Knowledge,
    mask::MaskStack,
    project::{Clip, Project, Track, leaning::Aspect},
    settings::FrameSize,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
/// Взгляды открытого монтажа, собранные для показа. Пока документ не поменяли, каждый клип собирают один раз, сколько бы панелей о нём ни спросили.
///
/// Копия начинает с чистого листа: её заводят ради других ответов служб, а взгляд от них зависит.
#[derive(Default)]
pub(in crate::model) struct Sighted(Mutex<Option<Box<SightedProject>>>);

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
        let kept = kept.get_or_insert_with(|| {
            Box::new(SightedProject {
                document: document.clone(),
                gathered: Gathered::default(),
                sights: HashMap::new(),
            })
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
        let instead = Around::new(around.document, around.tracks, around.knowledge).with(clip);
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

/// Собирает взгляд из того, что уже известно.
impl<'a> Around<'a> {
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
