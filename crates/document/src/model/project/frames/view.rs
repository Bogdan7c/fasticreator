//! Документ, показанный в другом формате, и правка в нём.
//!
//! Показанный документ — обычный проект с другим размером кадра: плеер, инструменты и экспорт о форматах
//! не знают. После правки отличия места ложатся в формат, а всё остальное — в общий монтаж.
use super::{
    super::{Clip, ClipContent, Project, SequenceId, Track},
    FrameFormat, SafeZone,
    fit::{Care, Target, bundles, free_line_end, refit, touched, whole},
    laid::{Grounds, Laid, LaidClips},
};
use crate::model::{
    belonging::Belonging,
    beside::Beside,
    frame_place::{Fitted, PlacePart, Placement, Refit},
    ids::ClipId,
    knowledge::Knowledge,
    project::{LaidArea, place::Standing, writing::Earlier},
    ruler,
    settings::FrameSize,
    shape::{LineEnd, Shape},
    text::{Overflow, TextRoom},
    tracking::Follow,
};
use property::Id;
use std::collections::{HashMap, HashSet};

/// С такой точностью место нового клипа считается тем же, что посчитал редактор: в пикселях, процентах и
/// градусах.
const SAME_PLACE: f32 = 0.5;

impl Clip {
    pub(in crate::model::project) fn placement(&self) -> Placement {
        Placement {
            style: self.style.clone(),
            keyframes: self.keyframes.clone(),
            is_shown: self.enabled,
            room: self
                .text_presentation
                .as_ref()
                .map(|text| text.style().room),
        }
    }

    /// Место для строк, при котором самое длинное слово остаётся целым: в узком кадре титр ужимается, а не
    /// рвётся посреди слова. `None` — всё и так помещается.
    fn whole_words(&self, old: FrameSize, new: FrameSize) -> Option<TextRoom> {
        let room = self.text_presentation.as_ref()?.style().room;
        if room.overflow != Overflow::Wrap {
            return None;
        }
        let word = ruler::widest_word(self, self.start(), new)?;
        let width = |frame: FrameSize| frame.width() as f32 * room.longest / 100.0;
        // Слово, которое рвалось и в основном кадре, рвётся и здесь: так захотели.
        (word > width(new) && word <= width(old)).then(|| TextRoom {
            overflow: Overflow::Shrink,
            smallest: (width(new) / word * 100.0).floor(),
            ..room
        })
    }

    /// Ставит клип на место `place`. Прозрачность, громкость и остальное не меняются.
    pub(in crate::model::project) fn stand(&mut self, place: &Placement) {
        let mut now = self.placement();
        for part in PlacePart::ALL {
            now.take(part, place);
        }
        self.style = now.style;
        self.keyframes = now.keyframes;
        self.enabled = now.is_shown;
        if let (Some(text), Some(room)) = (&mut self.text_presentation, now.room) {
            text.set_room(room);
        }
    }

    /// Возвращает клипу место в основном кадре. Что на экране изменили, становится своим у формата.
    fn settle_place(&mut self) {
        let Some(fitted) = self.frames.fitted.take() else {
            return;
        };
        let now = self.placement();
        for part in PlacePart::ALL {
            if now.has_same(part, &fitted.shown) {
                continue;
            }
            self.frames.change(fitted.format, |own| {
                if now.has_same(part, &fitted.auto) {
                    own.forget(part);
                } else {
                    own.keep(part, &now);
                }
            });
        }
        self.stand(&fitted.base);
    }

    /// Переносит в другой кадр то, что клип помнит о соседях.
    fn refit_ties(&mut self, parent: Refit, own: Refit) {
        if let Some(Belonging { home, .. }) = &mut self.belonging {
            home.middle = parent.point(home.middle);
            home.scale = home.scale.map(|scale| scale * parent.growth);
        }
        if let Some(beside) = &mut self.beside {
            beside.gap *= own.growth;
        }
        // Предмет на экране уже стоит в новом кадре, а место, где его видели при привязке, — ещё в прежнем.
        // Отступ от предмета растёт вместе с предметом, поэтому свой рост клипа из него вычитается.
        let refit_home = |follow: &mut Follow| {
            follow.home.place = own.point(follow.home.place);
            follow.home.scale *= own.growth;
        };
        if let Some(follow) = self.follow.as_mut().filter(|follow| !follow.surface) {
            refit_home(follow);
        }
        if let ClipContent::Shape(shape) = &mut self.content {
            for end in LineEnd::BOTH {
                if let Some(tie) = shape.tie_mut(end) {
                    refit_home(tie);
                }
            }
        }
    }

    /// За что клип держится: у родителя, у соседа и у предметов.
    fn ties(&self) -> Ties {
        Ties {
            belonging: self.belonging.clone(),
            beside: self.beside.clone(),
            follow: self.follow,
            ends: self.shape().map(|shape| *shape.ties()),
        }
    }

    /// Держится ли он хоть за кого-нибудь.
    fn is_tied(&self) -> bool {
        let is_line_tied = |shape: &Shape| shape.ties().iter().any(Option::is_some);
        self.belonging.is_some()
            || self.beside.is_some()
            || self.follow.is_some()
            || self.shape().is_some_and(is_line_tied)
    }

    /// Возвращает связи, которых правка не касалась: `shown` — какими они были на экране, `stored` — в
    /// документе. Пересчитанные туда и обратно, они отличались бы в последнем знаке.
    fn restore_ties(&mut self, seen: &Ties, shown: &Ties, stored: &Ties) {
        if seen.belonging == shown.belonging {
            self.belonging.clone_from(&stored.belonging);
        }
        if seen.beside == shown.beside {
            self.beside.clone_from(&stored.beside);
        }
        if seen.follow == shown.follow {
            self.follow = stored.follow;
        }
        if let (ClipContent::Shape(shape), Some(ends)) = (&mut self.content, stored.ends)
            && seen.ends == shown.ends
        {
            for end in LineEnd::BOTH {
                *shape.tie_mut(end) = ends[end as usize];
            }
        }
    }
}

/// Связи клипа с другими клипами и предметами.
#[derive(PartialEq)]
struct Ties {
    belonging: Option<Belonging>,
    beside: Option<Beside>,
    follow: Option<Follow>,
    ends: Option<[Option<Follow>; 2]>,
}

impl FrameFormat {
    fn free_area(&self) -> LaidArea {
        free_area(whole(self.size), self.zone.as_ref())
    }
}

fn free_area(frame: LaidArea, zone: Option<&SafeZone>) -> LaidArea {
    let Some(zone) = zone else {
        return frame;
    };
    let across = (zone.left - zone.right) / 2.0 * frame.size.x;
    let down = (zone.top - zone.bottom) / 2.0 * frame.size.y;
    LaidArea {
        center: crate::model::mask::MaskVector::new(across, down),
        size: crate::model::mask::MaskVector::new(
            frame.size.x * (1.0 - zone.left - zone.right),
            frame.size.y * (1.0 - zone.top - zone.bottom),
        ),
    }
}

impl Project {
    fn clips_mut(&mut self) -> impl Iterator<Item = &mut Clip> {
        self.tracks_mut().iter_mut().flat_map(|track| {
            track.invalidate_clip_intervals();
            &mut track.clips
        })
    }

    /// Проект, каким его видно в формате `format`: для показа и экспорта. `None` — такого формата нет.
    #[must_use]
    pub fn in_format(&self, format: Id, knowledge: &Knowledge) -> Option<Self> {
        let format = self.formats.get(format)?.clone();
        let mut root = self.clone();
        // Форматы бывают только у главного монтажа.
        root.enter_sequence(SequenceId::Root).ok()?;
        let mut shown = root.framed(&format, knowledge);
        // Это уже самостоятельный проект: других форматов у него нет.
        shown.formats = super::Formats::default();
        shown.standing = Standing::default();
        for clip in shown.clips_mut() {
            clip.frames = Default::default();
        }
        Some(shown)
    }

    /// Открытый главный монтаж в другом кадре.
    fn framed(&self, format: &FrameFormat, knowledge: &Knowledge) -> Self {
        // Место в другом кадре вещь получает там, откуда её отпустили: тела считают уже по этой раскладке.
        let knowledge = &knowledge.without_bodies();
        let grounds = Grounds::of(self, format);
        let known = knowledge.layouts().known(&grounds);
        let bundles = bundles(self);
        let settled = self.settled_among(&bundles, &known);
        let is_changed =
            |bundle: &&Vec<ClipId>| !bundle.iter().any(|clip| settled.contains_key(clip));
        let mut changed: Vec<&Vec<ClipId>> = bundles.iter().filter(is_changed).collect();
        let mut raw = self.clone();
        let main = self.settings.frame_size();
        raw.settings = self
            .settings
            .with_frame_size(format.size)
            .with_material_frame(main);
        // Ширина строк меняет размер титра, поэтому стоит уже при замере.
        let mut rooms: HashMap<ClipId, TextRoom> = HashMap::new();
        let is_unsettled_title =
            |clip: &Clip| clip.text_presentation.is_some() && !settled.contains_key(&clip.id);
        for clip in raw.clips_where(is_unsettled_title) {
            let usual = clip.whole_words(main, format.size);
            rooms.extend(usual.map(|room| (clip.id, room)));
            let own = clip.frames.own(format.id);
            let own = own.filter(|own| own.has(PlacePart::Room));
            let room = own.and_then(|own| own.place().room).or(usual);
            if let (Some(room), Some(text)) = (room, &mut clip.text_presentation) {
                text.set_room(room);
            }
        }
        let target = Target {
            project: &raw,
            free: format.free_area(),
        };
        let settled_refits = settled.iter().filter_map(|(clip, laid)| {
            let fitted = laid.shown.frames.fitted.as_ref()?;
            Some((*clip, fitted.refit))
        });
        let mut refits: HashMap<ClipId, Refit> = settled_refits.collect();
        // Место клипа, которому размер поставили руками.
        let mut resized: HashMap<ClipId, Refit> = HashMap::new();
        // Линия со свободным концом едет с тем, чего этот конец касается, поэтому считается последней.
        changed.sort_by_key(|bundle| free_line_end(self, bundle).is_some());
        for bundle in changed.iter().copied() {
            let touched =
                free_line_end(self, bundle).and_then(|end| touched(self, &bundles, end, knowledge));
            if let Some(refit) = touched.and_then(|clip| refits.get(&clip).copied()) {
                refits.extend(bundle.iter().map(|clip| (*clip, refit)));
                continue;
            }
            let usual = refit(self, bundle, &target, Care::Fit(format.id), knowledge);
            if let [single] = bundle.as_slice()
                && raw.has_own_size(*single, format.id)
            {
                let care = Care::FitAndSize(format.id);
                resized.insert(*single, refit(self, bundle, &target, care, knowledge));
            }
            refits.extend(bundle.iter().map(|clip| (*clip, usual)));
        }

        let mut shown = raw;
        // Сначала все клипы встают туда, куда их поставил редактор: с этим сравнивают поправленное.
        for clip in shown.clips_where(|clip| refits.contains_key(&clip.id)) {
            if let Some(laid) = settled.get(&clip.id) {
                *clip = laid.auto.clone();
                continue;
            }
            let Some(refit) = refits.get(&clip.id).copied() else {
                continue;
            };
            let base = self
                .clip(clip.id)
                .map_or_else(|| clip.placement(), Clip::placement);
            let mut auto = refit.place(&base);
            if let Some(room) = rooms.get(&clip.id) {
                auto.room = Some(*room);
            }
            if let Some(resized) = resized.get(&clip.id) {
                auto.take(PlacePart::Position, &resized.place(&base));
            }
            let mut place = auto.clone();
            if let Some(own) = clip.frames.own(format.id) {
                for part in own.parts() {
                    place.take(part, own.place());
                }
            }
            clip.refit_ties(refit, refit);
            clip.stand(&auto);
            clip.frames.fitted = Some(Box::new(Fitted {
                format: format.id,
                base,
                auto,
                shown: place,
                refit,
            }));
        }
        shown.standing.beneath = Some(shown.montage.clone());
        shown.standing.is_laid_out = true;
        for clip in shown.clips_where(|clip| refits.contains_key(&clip.id)) {
            if let Some(laid) = settled.get(&clip.id) {
                *clip = laid.shown.clone();
            } else if let Some(fitted) = clip.frames.fitted.clone() {
                clip.stand(&fitted.shown);
            }
        }
        let alone = changed.into_iter().filter(|bundle| bundle.len() == 1);
        let laid = self.laid_like(&shown, &settled, &alone.flatten().copied().collect());
        knowledge.layouts().keep(grounds, laid);
        shown.tie_together(knowledge);
        shown
    }

    /// Клипы, которые с прошлого раза не менялись и в связке ни с кем не едут: место у них прежнее.
    fn settled_among<'a>(
        &self,
        bundles: &[Vec<ClipId>],
        known: &'a LaidClips,
    ) -> HashMap<ClipId, &'a Laid> {
        if known.is_empty() {
            return HashMap::new();
        }
        let clips = self.tracks().iter().flat_map(Track::clips);
        let same = clips.filter_map(|clip| {
            let laid = known.get(&clip.id)?;
            laid.stored.is_same(clip).then_some((clip.id, laid))
        });
        let mut settled: HashMap<ClipId, &Laid> = same.collect();
        // Клип прежний, но за него теперь держится другой, и едут они вместе.
        for bundle in bundles.iter().filter(|bundle| bundle.len() > 1) {
            for clip in bundle {
                settled.remove(clip);
            }
        }
        settled
    }

    /// Что запомнить о раскладке `shown`: места прежних и тех из `alone`, кто стоит сам по себе. Зовут до того, как клипы свяжут друг с другом.
    fn laid_like(
        &self,
        shown: &Self,
        settled: &HashMap<ClipId, &Laid>,
        alone: &HashSet<ClipId>,
    ) -> LaidClips {
        let Some(beneath) = &shown.standing.beneath else {
            return LaidClips::new();
        };
        let rows = self.tracks().iter().zip(&beneath.tracks);
        let rows = rows.zip(shown.tracks());
        // Раскладка ни порядка клипов, ни дорожек не меняет.
        let clips = rows.flat_map(|((stored, auto), shown)| {
            let laid = auto.clips.iter().zip(&shown.clips);
            stored.clips.iter().zip(laid)
        });
        let laid = clips.filter_map(|(stored, (auto, shown))| {
            if let Some(laid) = settled.get(&stored.id) {
                return Some((stored.id, Laid::clone(laid)));
            }
            (alone.contains(&stored.id) && stored.stands_alone()).then(|| {
                let laid = Laid {
                    stored: stored.clone(),
                    auto: auto.clone(),
                    shown: shown.clone(),
                };
                (stored.id, laid)
            })
        });
        laid.collect()
    }

    fn has_own_size(&self, clip: ClipId, format: Id) -> bool {
        let own = self.clip(clip).and_then(|clip| clip.frames.own(format));
        own.is_some_and(|own| own.has(PlacePart::Size))
    }

    /// Документ в показанном сейчас формате. `None` — показан основной кадр.
    pub(in crate::model::project) fn seen_in_format(&self, knowledge: &Knowledge) -> Option<Self> {
        Some(self.framed(self.format_to_lay_out()?, knowledge))
    }

    /// Формат, под который клипы ещё предстоит разложить.
    fn format_to_lay_out(&self) -> Option<&FrameFormat> {
        self.worn_format().filter(|_| !self.standing.is_laid_out)
    }

    /// Правка, которую человек делает, глядя на показанный кадр. `did_change` говорит, было ли что
    /// запоминать. При отказе документ остаётся прежним.
    pub(crate) fn edit_shown<T, E>(
        &mut self,
        run: impl Fn(&mut Self) -> Result<T, E>,
        did_change: impl Fn(&T) -> bool,
        knowledge: &Knowledge,
    ) -> Result<T, E> {
        if self.standing.is_laid_out {
            // Часть правки, которой документ уже разложили: место в основном кадре вернёт она сама.
            return self.edit_seen(run, did_change);
        }
        let Some(format) = self.format_to_lay_out().cloned() else {
            let told = self.edit_seen(run, did_change)?;
            // Скопированное в другом формате вставили в основной.
            for clip in self.clips_where(|clip| clip.frames.fitted.is_some()) {
                clip.settle_place();
            }
            return Ok(told);
        };
        let seen = self.framed(&format, knowledge);
        let mut shown = seen.clone();
        let told = shown.edit_seen(run, &did_change)?;
        if did_change(&told) {
            *self = shown.unframed((self, &seen), &format, knowledge);
        }
        Ok(told)
    }

    /// Возвращает поправленный документ в основной кадр. `before` — каким он хранился до правки, `seen` — каким его при этом показывали: чего правка не коснулась,
    /// то и возвращать не надо, оно лежит в `before`.
    fn unframed(
        mut self,
        (before, seen): (&Self, &Self),
        format: &FrameFormat,
        knowledge: &Knowledge,
    ) -> Self {
        let knowledge = &knowledge.without_bodies();
        let size = self.settings.frame_size();
        self.settings = self
            .settings
            .with_frame_size(before.settings.frame_size())
            .with_material_frame(before.settings.frame_size());
        self.standing.beneath = None;
        self.standing.is_laid_out = false;
        // Размер кадра поменяли у того формата, который был на экране.
        if let Ok(known) = self.formats.get_mut(format.id) {
            known.size = size;
        }
        let touched = self.edited_since(seen);
        let fresh = self.take_fresh((before, seen), &touched, knowledge);
        self.settle_places(before, &touched);
        self.keep_fresh_places(&fresh, format, knowledge);
        self
    }

    /// Клипы, которых правка коснулась: в показанном до неё документе `seen` они были другими или их не было вовсе.
    fn edited_since(&self, seen: &Self) -> HashSet<ClipId> {
        let earlier = Earlier::new(seen.tracks());
        let rows = self.tracks().iter().enumerate();
        let clips = rows.flat_map(|(row, track)| {
            let places = track.clips.iter().enumerate();
            places.map(move |(place, clip)| (row, place, clip))
        });
        let touched = clips.filter(|(row, place, clip)| {
            let was = earlier.clip(*row, *place, clip);
            !was.is_some_and(|was| was.is_same(clip))
        });
        touched.map(|(.., clip)| clip.id).collect()
    }

    /// Возвращает на место то, чего правка не коснулась, а остальное ставит в основной кадр.
    fn settle_places(&mut self, before: &Self, touched: &HashSet<ClipId>) {
        let stored = Earlier::new(before.tracks());
        for (row, track) in self.tracks_mut().iter_mut().enumerate() {
            for (place, clip) in track.clips.iter_mut().enumerate() {
                match stored.clip(row, place, clip) {
                    Some(stored) if !touched.contains(&clip.id) => *clip = stored.clone(),
                    _ => clip.settle_place(),
                }
            }
        }
    }

    /// Ставит в основной кадр клипы, которых до правки не было, и связи, которых у клипов не было. Отдаёт
    /// места новых клипов на экране.
    fn take_fresh(
        &mut self,
        (before, seen): (&Self, &Self),
        touched: &HashSet<ClipId>,
        knowledge: &Knowledge,
    ) -> Vec<(ClipId, Placement)> {
        let clips = self.tracks().iter().flat_map(Track::clips);
        let mut touched_clips = clips.filter(|clip| touched.contains(&clip.id));
        let has_work = touched_clips.any(|clip| clip.frames.fitted.is_none() || clip.is_tied());
        if !has_work {
            return Vec::new();
        }
        // Тот же монтаж глазами показанного формата: из него новые клипы переезжают в основной кадр.
        let mut edited = self.clone();
        edited.settings = edited
            .settings
            .with_frame_size(seen.settings.frame_size())
            .with_material_frame(before.settings.frame_size());
        let target = Target {
            project: self,
            free: whole(before.settings.frame_size()),
        };
        let refit_of = |clip: &ClipId| Some(self.clip(*clip)?.frames.fitted.as_ref()?.refit);
        let mut backs: HashMap<ClipId, Refit> = HashMap::new();
        let mut fresh = Vec::new();
        for bundle in bundles(&edited) {
            if !bundle.iter().any(|clip| touched.contains(clip)) {
                continue;
            }
            let known = bundle.iter().find_map(refit_of);
            let news = bundle.iter().copied();
            let news: Vec<ClipId> = news.filter(|clip| refit_of(clip).is_none()).collect();
            let back = match known {
                Some(refit) => refit.back(),
                None if news.iter().all(|id| edited.is_untouched(*id)) => Refit::NONE,
                None => refit(&edited, &bundle, &target, Care::Usual, knowledge),
            };
            backs.extend(bundle.iter().map(|clip| (*clip, back)));
            fresh.extend(news);
        }
        let mut places = Vec::new();
        for clip in self.clips_where(|clip| touched.contains(&clip.id)) {
            let back = backs.get(&clip.id).copied().unwrap_or(Refit::NONE);
            let known = seen.clip(clip.id).zip(before.clip(clip.id));
            // Прежняя связь возвращается точь-в-точь, новая пересчитывается.
            let now = clip.ties();
            clip.refit_ties(back, back);
            if let Some((shown, stored)) = known {
                clip.restore_ties(&now, &shown.ties(), &stored.ties());
            }
            if fresh.contains(&clip.id) {
                let place = clip.placement();
                clip.stand(&back.place(&place));
                places.push((clip.id, place));
            }
        }
        places
    }

    /// Стоит ли клип там, где его ставит обычная вставка.
    fn is_untouched(&self, clip: ClipId) -> bool {
        self.clip(clip).is_some_and(|clip| {
            let style = clip.style();
            let home = clip.home_place();
            (style.pos_x, style.pos_y) == (home.x, home.y)
                && [style.scale_x(), style.scale_y()] == [100.0, 100.0]
                && !clip.keyframes.is_animated()
        })
    }

    /// Новый клип стоит на экране там, куда его положили: если редактор поставил бы его иначе, место
    /// становится своим у формата.
    fn keep_fresh_places(
        &mut self,
        fresh: &[(ClipId, Placement)],
        format: &FrameFormat,
        knowledge: &Knowledge,
    ) {
        if fresh.is_empty() {
            return;
        }
        let shown = self.framed(format, knowledge);
        for (id, wanted) in fresh {
            let Some(auto) = shown.clip(*id).map(Clip::placement) else {
                continue;
            };
            if self.is_untouched(*id) {
                continue;
            }
            for clip in self.clips_where(|clip| clip.id == *id) {
                for part in [PlacePart::Position, PlacePart::Size] {
                    if !is_near(&auto, wanted, part) {
                        clip.frames.change(format.id, |own| own.keep(part, wanted));
                    }
                }
            }
        }
    }
}

fn is_near(one: &Placement, other: &Placement, part: PlacePart) -> bool {
    let numbers = |place: &Placement| match part {
        PlacePart::Position => [place.style.pos_x, place.style.pos_y],
        _ => [place.style.scale_x(), place.style.scale_y()],
    };
    let (own, others) = (numbers(one), numbers(other));
    let is_still = !one.keyframes.is_animated() && !other.keyframes.is_animated();
    is_still && (0..2).all(|axis| (own[axis] - others[axis]).abs() < SAME_PLACE)
        || one.has_same(part, other)
}
