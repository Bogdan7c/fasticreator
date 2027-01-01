//! Что клип видит вокруг, чтобы встать на место: дерево чужих клипов, по ветке на каждую связь.
//!
//! О чужом клипе спрашивают не всё подряд: предмет на съёмке ведёт своим местом, и какого она размера, неважно. Поэтому круг — это не второй раз
//! тот же клип, а второй раз тот же вопрос. Титр едет на плашке, а плашка растёт по титру: ждут они друг друга только с виду.
use super::{ClipSights, ObjectView, PiecesView, Stage};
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
    tracking::Follow,
};
use std::sync::Arc;

/// Клип с предметом, до которого дальше этого, на привязанное не влияет.
const NEARBY: Time = Time::from_ticks(TICKS_PER_SECOND);

/// Среди чего ищут соседей клипа и что об этом посчитано.
#[derive(Clone, Copy)]
pub(super) struct Around<'a> {
    tracks: &'a [Track],
    knowledge: &'a Knowledge,
}

impl<'a> Around<'a> {
    #[cfg(test)]
    pub(super) const fn new(tracks: &'a [Track], knowledge: &'a Knowledge) -> Self {
        Self { tracks, knowledge }
    }

    fn clips(self) -> impl Iterator<Item = &'a Clip> {
        self.tracks.iter().flat_map(|track| track.clips())
    }

    fn find(self, clip: ClipId) -> Option<&'a Clip> {
        self.clips().find(|known| known.id() == clip)
    }

    /// Едет ли клип вместе со всем, за чем стоит в ряду. Если нет, место в ряду зависит ещё и от того, куда его несут.
    fn rides_with_neighbours(self, clip: &Clip) -> bool {
        let pieces = clip.beside().into_iter().flat_map(|own| &own.pieces);
        let mut neighbours = pieces.filter_map(|piece| self.find(*piece));
        neighbours.all(|neighbour| clip.rides_with(neighbour))
    }

    /// Стоит ли титр на плашке так, что его место на ней от места самой плашки не зависит. Иначе его ловят по кадру.
    fn sits_on(self, title: &Clip, plate: ClipId) -> bool {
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

    fn hugs_strangers(self, plate: &Clip) -> bool {
        let titles = plate.shape().into_iter().flat_map(|shape| shape.wraps());
        let mut titles = titles.flatten().filter_map(|title| self.find(*title));
        titles.any(|title| !self.sits_on(title, plate.id()))
    }
}

/// Что спрашивают у чужого клипа.
#[derive(Clone, Copy)]
struct Asked {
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

    fn questions(self, clip: ClipId) -> impl Iterator<Item = Question> {
        let aspects = self.aspects.iter();
        aspects.map(move |aspect| Question {
            aspect: *aspect,
            clip,
            // Ни ряд, ни размер такого титра от плашки не зависят: вопрос о них тот же самый.
            up_to: self.up_to.filter(|_| *aspect == Aspect::Ride),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Question {
    aspect: Aspect,
    clip: ClipId,
    up_to: Option<ClipId>,
}

/// Вопросы, которые ждут ответа, от первого к последнему, и круги, которые на них нашлись.
#[derive(Default)]
struct Waiting {
    questions: Vec<Question>,
    /// Клипы каждого круга по порядку вопросов.
    circles: Vec<Vec<ClipId>>,
}

impl Waiting {
    /// Ждёт ли этот вопрос сам себя.
    fn is_waited(&self, asked: Question) -> bool {
        self.questions.contains(&asked)
    }

    fn note_circle(&mut self, closing: Question) {
        let waited = self.questions.iter().skip_while(|known| **known != closing);
        let mut circle: Vec<ClipId> = Vec::new();
        for question in waited {
            if !circle.contains(&question.clip) {
                circle.push(question.clip);
            }
        }
        self.circles.push(circle);
    }
}

/// Взгляд одного клипа, пока его собирают.
struct Look<'a> {
    document: &'a Project,
    around: Around<'a>,
    clip: &'a Clip,
    up_to: Option<ClipId>,
    sights: ClipSights,
    answered: Vec<Aspect>,
}

impl<'a> Look<'a> {
    fn new(
        document: &'a Project,
        around: Around<'a>,
        clip: &'a Clip,
        up_to: Option<ClipId>,
    ) -> Self {
        let sights = ClipSights {
            steady: document.steady_picture(around.tracks, clip, around.knowledge),
            frame: document.frame_of(around.tracks),
            bodies: clip
                .asks_physics()
                .then(|| around.knowledge.seen_bodies(document)),
            carried_up_to: up_to,
            ..ClipSights::default()
        };
        Self {
            document,
            around,
            clip,
            up_to,
            sights,
            answered: Vec::new(),
        }
    }

    /// Собирает всё, без чего на вопрос не ответить. Вопрос, который ждёт сам себя, остаётся без ответа: клип стоит, как его нарисовали.
    fn answer(&mut self, aspect: Aspect, waiting: &mut Waiting) {
        if self.answered.contains(&aspect) {
            return;
        }
        let question = Question {
            aspect,
            clip: self.clip.id(),
            up_to: self.up_to.filter(|_| aspect == Aspect::Ride),
        };
        if waiting.is_waited(question) {
            waiting.note_circle(question);
            return;
        }
        waiting.questions.push(question);
        match aspect {
            Aspect::Place => self.see_neighbour(waiting),
            Aspect::Ride => self.see_carriers(waiting),
            Aspect::Size => self.see_measures(waiting),
        }
        waiting.questions.pop();
        self.answered.push(aspect);
    }

    /// За кем клип стоит в ряду.
    fn see_neighbour(&mut self, waiting: &mut Waiting) {
        let Some(beside) = self.clip.beside() else {
            return;
        };
        // Линия, чьи концы кто-то держит, равняется такой, какой её нарисовали.
        if !self.clip.has_led_ends() {
            self.answer(Aspect::Size, waiting);
        }
        let rides_along = self.around.rides_with_neighbours(self.clip);
        if !rides_along {
            self.answer(Aspect::Ride, waiting);
        }
        let asked = if rides_along {
            Asked::IN_LINE
        } else {
            Asked::PICTURE
        };
        self.sights.neighbour = self.pieces(&beside.pieces, |_| asked, waiting);
    }

    /// Кто клип несёт.
    fn see_carriers(&mut self, waiting: &mut Waiting) {
        if let Some(follow) = self.clip.follow() {
            self.sights.carrier = self.others_with(follow.object, waiting).map(Arc::new);
        }
        let Some(own) = self.clip.belonging() else {
            return;
        };
        if self.up_to.is_some_and(|plate| own.pieces.contains(&plate)) {
            return;
        }
        let asked = Asked {
            up_to: self.up_to,
            ..Asked::STANCE
        };
        self.sights.parent = self.pieces(&own.pieces, |_| asked, waiting);
    }

    /// По чему клип меряет себя: за что держатся концы линии и какие титры облегает плашка.
    fn see_measures(&mut self, waiting: &mut Waiting) {
        let (clip, around) = (self.clip, self.around);
        if clip.has_led_ends() || around.hugs_strangers(clip) {
            // Чужое место известно в кадре, и своё надо вычесть.
            self.answer(Aspect::Place, waiting);
            self.answer(Aspect::Ride, waiting);
        }
        for end in LineEnd::BOTH {
            let tie = clip.shape().and_then(|shape| shape.tie(end));
            let view = tie.and_then(|follow: &Follow| self.others_with(follow.object, waiting));
            self.sights.ends[end as usize] = view.map(Arc::new);
        }
        let grips = clip.physics().filter(|_| clip.tether().is_some());
        for (end, grip) in grips.into_iter().flat_map(|own| own.grips()).enumerate() {
            let pieces = grip.as_ref().map(|grip| grip.pieces.as_slice());
            self.sights.grips[end] =
                pieces.and_then(|pieces| self.pieces(pieces, |_| Asked::STANCE, waiting));
        }
        for pieces in clip.shape().into_iter().flat_map(|shape| shape.wraps()) {
            let asked = |title: &Clip| Asked {
                up_to: around.sits_on(title, clip.id()).then(|| clip.id()),
                ..Asked::PICTURE
            };
            let view = self.pieces(pieces, asked, waiting);
            self.sights.wrapped.extend(view);
        }
    }

    /// То, чего никто другой у этого клипа не спрашивает: оно нужно лишь затем, чтобы его нарисовать.
    fn see_drawing(&mut self, waiting: &mut Waiting) {
        if let Some(copies) = self.clip.copies() {
            self.sights.guide = self.pieces(copies.guide(), |_| Asked::PICTURE, waiting);
        }
        if let Some(simulation) = self.clip.simulation() {
            self.sights.source = self.pieces(simulation.source(), |_| Asked::PICTURE, waiting);
        }
        let mut wanted: Vec<ObjectId> = Vec::new();
        for (_, mask) in self.clip.all_masks() {
            if let Some(follow) = mask.follow()
                && !wanted.contains(&follow.object)
            {
                wanted.push(follow.object);
            }
        }
        for object in wanted {
            let view = self.for_masks(object, waiting);
            self.sights.masks.extend(view.map(Arc::new));
        }
    }

    /// Чужой клип вместе со всем, без чего на вопросы о нём не ответить.
    fn stage(&self, clip: &'a Clip, asked: Asked, waiting: &mut Waiting) -> Stage {
        let mut look = Look::new(self.document, self.around, clip, asked.up_to);
        for aspect in asked.aspects {
            look.answer(*aspect, waiting);
        }
        Stage::new(clip, look.sights)
    }

    /// Куски одного клипа. Кусок, который сам ждёт этого ответа, закрывает и остальные: иначе титр мерил бы свою плашку по чужой её половине.
    fn pieces(
        &self,
        pieces: &[ClipId],
        asked_of: impl Fn(&Clip) -> Asked,
        waiting: &mut Waiting,
    ) -> Option<Arc<PiecesView>> {
        let known = self.around.clips();
        let known: Vec<(&Clip, Asked)> = known
            .filter(|clip| pieces.contains(&clip.id()))
            .map(|clip| (clip, asked_of(clip)))
            .collect();
        let mut questions = known
            .iter()
            .flat_map(|(clip, asked)| asked.questions(clip.id()));
        if let Some(circle) = questions.find(|question| waiting.is_waited(*question)) {
            waiting.note_circle(circle);
            return None;
        }
        let stages = known.into_iter();
        let mut stages: Vec<Stage> = stages
            .map(|(clip, asked)| self.stage(clip, asked, waiting))
            .collect();
        stages.sort_by_key(|stage| stage.clip.start().ticks());
        (!stages.is_empty()).then(|| Arc::new(PiecesView { pieces: stages }))
    }

    /// Предмет для маски. На клипе с файлом она знает только предметы этого файла: общая правка
    /// несёт маску и на клипы с другими файлами, а там её предмета нет.
    fn for_masks(&self, object: ObjectId, waiting: &mut Waiting) -> Option<ObjectView> {
        let Some(media) = self.clip.media_source() else {
            return self.others_with(object, waiting);
        };
        let known = self.document.objects.get(object)?;
        (known.source() == media).then_some(())?;
        Some(ObjectView {
            object: known.clone(),
            picture_width: self.document.picture_width(known)?,
            stages: vec![Stage::new(self.clip, self.sights.clone())],
            is_own: true,
        })
    }

    /// Предмет на других клипах: сначала под этим, от ближнего к дальнему, затем над ним.
    fn others_with(&self, object: ObjectId, waiting: &mut Waiting) -> Option<ObjectView> {
        let object = self.document.objects.get(object)?;
        let tracks = self.around.tracks;
        let clip = self.clip;
        let own = tracks
            .iter()
            .position(|track| track.clip(clip.id()).is_some())?;
        // Верхняя дорожка в списке первая.
        let (above, below) = tracks.split_at(own);
        let near = nearby(clip.timeline());
        let shows = |other: &&Clip| {
            other.media_source() == Some(object.source())
                && other.stream() == MediaKind::Video
                && other.enabled()
                && other.id() != clip.id()
                && other.start() < near.1
                && near.0 < other.end()
        };
        let mut stages = Vec::new();
        for track in below.iter().chain(above.iter().rev()) {
            for other in track.clips().iter().filter(shows) {
                let mut questions = Asked::STANCE.questions(other.id());
                match questions.find(|question| waiting.is_waited(*question)) {
                    // Предмет ищут по всему монтажу: этот клип сам ждёт ответа, но за предметом едут и по другим.
                    Some(circle) => waiting.note_circle(circle),
                    None => stages.push(self.stage(other, Asked::STANCE, waiting)),
                }
            }
        }
        // Среди равно близких по времени берут первого: им станет тот, на ком предмет показали.
        stages.sort_by_key(|stage| Project::shows_best(tracks, object, stage.clip.id()));
        (!stages.is_empty()).then_some(ObjectView {
            object: object.clone(),
            picture_width: self.document.picture_width(object)?,
            stages,
            is_own: false,
        })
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

    /// То же для клипа любого монтажа: `tracks` — дорожки, среди которых он стоит.
    pub fn sights_among(&self, tracks: &[Track], clip: &Clip, knowledge: &Knowledge) -> ClipSights {
        let around = Around { tracks, knowledge };
        self.look_of(around, clip, &mut Waiting::default())
    }

    /// Взгляд клипа и все круги, которые на нём нашлись.
    #[cfg(test)]
    pub(super) fn look_with_circles(
        &self,
        around: Around<'_>,
        clip: &Clip,
    ) -> (ClipSights, Vec<Vec<ClipId>>) {
        let mut waiting = Waiting::default();
        let sights = self.look_of(around, clip, &mut waiting);
        (sights, waiting.circles)
    }

    fn look_of(&self, around: Around<'_>, clip: &Clip, waiting: &mut Waiting) -> ClipSights {
        let mut look = Look::new(self, around, clip, None);
        for aspect in Asked::PICTURE.aspects {
            look.answer(*aspect, waiting);
        }
        look.see_drawing(waiting);
        look.sights
    }

    /// Круг, по которому клип `clip` ждёт своего же места, среди дорожек `tracks`: клипы по порядку вопросов. Такие стоят, как их нарисовали. `None` —
    /// круга нет.
    ///
    /// Родителей и соседей по кругу правка не даёт, а файл при открытии теряет. Но предмет на съёмке и верёвка вправе держаться за что угодно, и
    /// круг через них бывает настоящим.
    pub fn circle_around(&self, tracks: &[Track], clip: &Clip) -> Option<Vec<ClipId>> {
        if !clip.asks_for_places() {
            return None;
        }
        // Круг — дело связей: посчитанное о файлах на него не влияет.
        let knowledge = Knowledge::default();
        let around = Around {
            tracks,
            knowledge: &knowledge,
        };
        let mut waiting = Waiting::default();
        self.look_of(around, clip, &mut waiting);
        let mut circles = waiting.circles.into_iter();
        circles.find(|circle| circle.contains(&clip.id()))
    }

    /// Все клипы проекта, которые ждут своего же места, каждый со своим кругом.
    pub fn circles_everywhere(&self) -> Vec<(ClipId, Vec<ClipId>)> {
        let montages = self.sequences().map(|(_, montage)| montage.tracks());
        let waiting = montages.flat_map(|tracks| {
            let clips = tracks.iter().flat_map(|track| track.clips());
            clips.filter_map(move |clip| Some((clip.id(), self.circle_around(tracks, clip)?)))
        });
        waiting.collect()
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
