//! Без чего клип не поставить на место: вопросы о чужих клипах.
//!
//! О чужом клипе спрашивают не всё подряд: предмет на съёмке ведёт своим местом, и какого она размера, неважно. Поэтому круг — это не второй раз
//! тот же клип, а второй раз тот же вопрос. Титр едет на плашке, а плашка растёт по титру: ждут они друг друга только с виду.
use crate::model::{
    ids::{ClipId, ObjectId},
    knowledge::Knowledge,
    media::MediaKind,
    project::{Clip, Project, Track, leaning::Aspect, trackable::Showing},
    shape::LineEnd,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use std::{cell::RefCell, collections::HashMap};
/// Клип с предметом, до которого дальше этого, на привязанное не влияет.
const NEARBY: Time = Time::from_ticks(TICKS_PER_SECOND);

/// Клип и номер его дорожки.
type Seat<'a> = (usize, &'a Clip);

/// Среди чего ищут соседей клипа и что об этом посчитано.
pub(super) struct Around<'a> {
    pub(super) document: &'a Project,
    pub(super) tracks: &'a [Track],
    pub(super) knowledge: &'a Knowledge,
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
    pub(super) fn new(
        document: &'a Project,
        tracks: &'a [Track],
        knowledge: &'a Knowledge,
    ) -> Self {
        Self {
            document,
            tracks,
            knowledge,
            instead: None,
            seats: RefCell::default(),
        }
    }

    /// Тот же монтаж, но под номером этого клипа лежит он сам.
    pub(super) fn with(mut self, clip: &'a Clip) -> Self {
        self.instead = Some(clip);
        self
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

    pub(super) fn find(&self, clip: ClipId) -> Option<&'a Clip> {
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
    pub(super) fn needs_of_drawing(&self, clip: &Clip) -> Vec<Need> {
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
        let known = self.document.objects.get(object)?;
        let source = known.source();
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
        let mut clips: Vec<ClipId> = clips.map(Clip::id).collect();
        // Среди равно близких по времени берут первого: им станет тот, на ком предмет показали.
        let showing = Showing::of(self.tracks, known);
        clips.sort_by_cached_key(|clip| showing.rank(*clip));
        let clips = clips.into_iter().map(|clip| (clip, Asked::STANCE));
        Some(Need::Others(tie, clips.collect()))
    }
}

/// Что спрашивают у чужого клипа.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Asked {
    aspects: &'static [Aspect],
    /// До какой плашки считать езду: дальше вопрос задаёт она сама. `None` — до конца.
    pub(super) up_to: Option<ClipId>,
}

impl Asked {
    /// Где он в кадре: этого хватает, чтобы ехать за ним или держаться за него.
    const STANCE: Self = Self::all_of(&[Aspect::Place, Aspect::Ride]);
    /// Где он в ряду, если едут оба одинаково.
    const IN_LINE: Self = Self::all_of(&[Aspect::Place, Aspect::Size]);
    /// Весь его рисунок в кадре.
    pub(super) const PICTURE: Self = Self::all_of(&[Aspect::Place, Aspect::Ride, Aspect::Size]);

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
    pub(super) up_to: Option<ClipId>,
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
    pub(super) const fn is_object(self) -> bool {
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
pub(super) type Wanted = (ClipId, Asked);

fn nearby(range: TimeRange) -> (Time, Time) {
    let near = NEARBY.ticks();
    (
        Time::from_ticks(range.start().ticks().saturating_sub(near)),
        Time::from_ticks(range.end().ticks().saturating_add(near)),
    )
}
