//! Кто кому принадлежит: привязка клипа к родителю, группы и то, что с ними делают правки.
//!
//! Группа — обычный клип, у которого нет своей картинки: ключи, движения и слежение у неё те же, что
//! у всех. Поэтому «двигать группу» и «двигать родителя» — одно и то же.
use super::{
    Clip, ClipContent, ClipEdge, ClipOpError, ClipSights, ClipSpec, EditOutcome, NewTrackPlace,
    Project, Speed, Track, TrackKind,
    leaning::{Adoption, Aspect},
};
use crate::model::{
    belonging::{Belonging, Hitch, Stance},
    clip_style::ClipStyle,
    copies::Copies,
    ids::ClipId,
    keyframe::StyleParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    media::MediaKind,
    shape::Shape,
    simulation::Simulation,
    time::{Time, TimeRange},
};
use std::collections::{HashMap, HashSet};

const GROUP_NAME: &str = "Group";

impl Clip {
    /// Кому клип принадлежит. `None` — сам по себе.
    pub fn belonging(&self) -> Option<&Belonging> {
        self.belonging.as_ref()
    }

    pub fn is_group(&self) -> bool {
        matches!(self.content, ClipContent::Group { .. })
    }

    /// Свёрнута ли группа на таймлайне.
    pub fn is_folded(&self) -> bool {
        matches!(self.content, ClipContent::Group { is_folded: true })
    }

    /// Зависит ли клип от других клипов своего монтажа.
    pub(super) fn leans_on_others(&self) -> bool {
        self.belonging.is_some()
            || self.matte.is_some()
            || self.beside.is_some()
            || self.shape().is_some_and(|shape| !shape.wraps().is_empty())
            || self
                .copies()
                .is_some_and(|copies| !copies.guide().is_empty())
            || self.simulation().is_some_and(Simulation::leans_on_others)
            || self
                .physics()
                .is_some_and(crate::model::physics::Physics::leans_on_others)
            || !self.struck().is_empty()
    }

    /// Держится ли клип за тех же и так же, как `was`.
    pub(super) fn is_tied_like(&self, was: &Self) -> bool {
        let shapes = [self, was].map(Self::shape);
        let wraps = shapes.map(|shape| shape.map(Shape::wraps));
        let ends = shapes.map(|shape| shape.map(Shape::ties));
        let guides = [self, was].map(|clip| clip.copies().map(Copies::guide));
        let followed = [self, was].map(|clip| -> Vec<_> {
            let masks = clip.all_masks();
            masks.map(|(_, mask)| mask.follow()).collect()
        });
        self.belonging == was.belonging
            && self.beside == was.beside
            && self.matte == was.matte
            && self.follow == was.follow
            && self.steadiness == was.steadiness
            && self.physics == was.physics
            && self.simulation() == was.simulation()
            && self.struck() == was.struck()
            && wraps[0] == wraps[1]
            && ends[0] == ends[1]
            && guides[0] == guides[1]
            && followed[0] == followed[1]
    }

    /// Есть ли у клипа место в кадре. Слой эффектов накрывает кадр целиком, а звук не виден.
    pub fn has_place(&self) -> bool {
        self.is_group()
            || self.accepts_effects_on(crate::model::effects::EffectTarget::Picture)
                && !self.is_adjustment()
    }

    fn belongs_to(&self, parent: ClipId) -> bool {
        let belonging = self.belonging.as_ref();
        belonging.is_some_and(|belonging| belonging.pieces.contains(&parent))
    }

    /// Ставит клип туда, где его видят в момент `seen_at`, и отпускает родителя. Ключи размера и
    /// поворота одним кадром не пересчитать: они остаются как есть.
    fn leave_parent(&mut self, seen_at: Time, sights: &ClipSights) {
        let own = self.evaluated_style_at(seen_at);
        let hitch = self.hitch_at(seen_at, sights);
        self.belonging = None;
        let Some(hitch) = hitch else {
            return;
        };
        let shown = hitch.show_style(&own);
        for parameter in [
            StyleParameter::Scale,
            StyleParameter::ScaleY,
            StyleParameter::Rotation,
        ] {
            if !self.keyframes.drives(parameter) {
                parameter.write(&mut self.style, parameter.read(&shown));
            }
        }
        let now = self.evaluated_style_at(seen_at);
        self.shift_place(shown.pivot_place().minus(now.pivot_place()));
    }
}

impl ClipSpec {
    fn group(timeline: TimeRange, middle: MaskVector) -> Self {
        let mut style = ClipStyle::default();
        style.put_middle(middle);
        Self {
            name: GROUP_NAME.to_owned(),
            content: ClipContent::Group { is_folded: false },
            text_presentation: None,
            stream: MediaKind::Video,
            timeline,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: Some(Box::new(style)),
            physics: None,
        }
    }
}

impl Project {
    /// Клипы, которые принадлежат этому прямо или через других.
    pub fn members_of(&self, parent: ClipId) -> Vec<ClipId> {
        members_among(self.tracks(), parent)
    }

    /// Группы, внутри которых лежит клип, от ближней к дальней. Плашка группой не считается.
    pub fn groups_above(&self, clip: &Clip) -> impl Iterator<Item = &Clip> {
        let above = |clip: &Clip| {
            let pieces = clip.belonging()?.pieces.first()?;
            self.clip(*pieces)
        };
        std::iter::successors(above(clip), move |parent| above(parent))
            .filter(|parent| parent.is_group())
    }

    /// Названные клипы, а у групп — и всё, что внутри: группу переносят, копируют и удаляют целиком.
    pub fn with_members(&self, clips: &[ClipId]) -> Vec<ClipId> {
        let every = self.tracks().iter().flat_map(|track| track.clips());
        let groups: HashSet<_> = every.filter(|clip| clip.is_group()).map(Clip::id).collect();
        let mut known = HashSet::with_capacity(clips.len());
        let mut all = Vec::with_capacity(clips.len());
        for id in clips {
            let members = if groups.contains(id) {
                self.members_of(*id)
            } else {
                Vec::new()
            };
            let named = std::iter::once(*id).chain(members);
            all.extend(named.filter(|id| known.insert(*id)));
        }
        all
    }

    /// Можно ли отдать клип этому родителю.
    pub fn can_belong(&self, child: ClipId, parent: ClipId) -> bool {
        self.can_adopt(&[child], parent)
    }

    /// То же для нескольких клипов сразу: ряд, который переезжает целиком, круга не даёт, а по одному дал бы.
    pub(super) fn can_adopt(&self, children: &[ClipId], parent: ClipId) -> bool {
        let has_place = |id| self.clip(id).is_some_and(Clip::has_place);
        let adoption = Some(Adoption { children, parent });
        let asked = [(Aspect::Place, parent), (Aspect::Ride, parent)];
        let needed = self.needed_for(&asked, adoption);
        has_place(parent)
            && children.iter().all(|child| {
                *child != parent
                    && has_place(*child)
                    && !self.members_of(*child).contains(&parent)
                    && !needed.contains(&(Aspect::Ride, *child))
            })
    }

    /// Клипы, которым этот может принадлежать: они видны с ним в одно время. Снятому видео предлагают
    /// одни группы: титр ему не хозяин.
    pub fn parents_for(&self, child: ClipId) -> Vec<&Clip> {
        let Some((range, is_filmed)) = self
            .clip(child)
            .map(|clip| (clip.timeline(), clip.has_own_footage()))
        else {
            return Vec::new();
        };
        if !self.clip(child).is_some_and(Clip::has_place) {
            return Vec::new();
        }
        let cannot_carry = self.cannot_carry(child);
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let mut parents: Vec<&Clip> = clips
            .filter(|clip| clip.start() < range.end() && range.start() < clip.end())
            .filter(|clip| clip.is_group() || !is_filmed && !clip.has_own_footage())
            .filter(|clip| clip.has_place() && clip.id() != child && !cannot_carry(clip.id()))
            .collect();
        // Группы заводят ради этого, поэтому в списке они первые.
        parents.sort_by_key(|clip| !clip.is_group());
        parents
    }

    /// Отдаёт клип родителю или, без него, отпускает. На экране в момент `seen_at` ничего не сдвинется.
    pub(crate) fn set_clip_parent(
        &mut self,
        child: ClipId,
        parent: Option<ClipId>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(child).ok_or(ClipOpError::ClipNotFound)?;
        if known.belonging().map(|own| own.pieces.as_slice())
            == parent.as_ref().map(std::slice::from_ref)
        {
            return Ok(EditOutcome::Unchanged);
        }
        if parent.is_some_and(|parent| !self.can_belong(child, parent)) {
            return Err(ClipOpError::ParentRejected);
        }
        self.give_parent(child, parent, seen_at, knowledge)
    }

    /// То же без проверки на круги: их вызывающий исключил сам, глядя на все переезжающие клипы сразу.
    pub(super) fn give_parent(
        &mut self,
        child: ClipId,
        parent: Option<ClipId>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let sights = self.sights_of(child, knowledge);
        let home =
            parent.and_then(|parent| Some((parent, self.stance_of(parent, seen_at, knowledge)?)));
        let clip = self.editable_clip_mut(child)?;
        let before = clip.clone();
        clip.leave_parent(seen_at, &sights);
        clip.belonging = home.map(|(parent, home)| Belonging {
            pieces: vec![parent],
            home,
        });
        let outcome = EditOutcome::of(*clip != before);
        if let Some(parent) = parent {
            self.stretch_group_over(parent, child);
        }
        Ok(outcome)
    }

    /// Группа длится столько же, сколько всё, что в неё положили: иначе уход группы кончился бы раньше
    /// самого клипа. Если рядом на её дорожке стоит чужой клип, она дотягивается только до него.
    fn stretch_group_over(&mut self, group: ClipId, child: ClipId) {
        let Some(range) = self.clip(child).map(Clip::timeline) else {
            return;
        };
        let Some(track) = self.track_of_clip(group).filter(|track| !track.locked()) else {
            return;
        };
        let Some(own) = track.clip(group).filter(|clip| clip.is_group()) else {
            return;
        };
        let own = own.timeline();
        let others = || track.clips().iter().filter(|clip| clip.id() != group);
        let before = others().map(Clip::end).filter(|end| *end <= own.start());
        let after = others()
            .map(Clip::start)
            .filter(|start| *start >= own.end());
        let start = own.start().min(range.start());
        let start = before.max().map_or(start, |edge| start.max(edge));
        let end = own.end().max(range.end());
        let end = after.min().map_or(end, |edge| end.min(edge));
        for (edge, at, now) in [
            (ClipEdge::Start, start, own.start()),
            (ClipEdge::End, end, own.end()),
        ] {
            if at != now {
                // Место проверено выше, а материала, который мог бы кончиться, у группы нет.
                let stretched = self.trim_clip(group, edge, at);
                debug_assert!(stretched.is_ok(), "{stretched:?}");
            }
        }
    }

    /// Как клип стоит в кадре без появления и ухода. Привязывают к месту, а не к мигу движения.
    fn stance_of(&self, clip: ClipId, at: Time, knowledge: &Knowledge) -> Option<Stance> {
        let sights = self.sights_of(clip, knowledge);
        let style = self.clip(clip)?.shown_style_at(at, &sights);
        Some(Stance::of_style(&style)).filter(Stance::is_sound)
    }

    /// Собирает клипы в группу. `middle` — середина того, что у них видно: вокруг неё группа вертится
    /// и растёт. Клип, чей родитель тоже выбран, остаётся при родителе.
    pub(crate) fn group_clips(
        &mut self,
        clips: &[ClipId],
        middle: MaskVector,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<ClipId, ClipOpError> {
        let chosen: Vec<&Clip> = clips
            .iter()
            .filter_map(|id| self.clip(*id))
            .filter(|clip| clip.has_place())
            .collect();
        let roots: Vec<ClipId> = chosen
            .iter()
            .filter(|clip| !chosen.iter().any(|other| clip.belongs_to(other.id())))
            .map(|clip| clip.id())
            .collect();
        let start = chosen.iter().map(|clip| clip.start()).min();
        let end = chosen.iter().map(|clip| clip.end()).max();
        let range = start
            .zip(end)
            .and_then(|(start, end)| TimeRange::new(start, end).ok())
            .ok_or(ClipOpError::NothingToGroup)?;
        for clip in &roots {
            self.editable_track_of(*clip)?;
        }
        // Группа внутри группы: общий родитель переходит к новой.
        let common = |id: &ClipId| self.clip(*id).and_then(|clip| clip.belonging.clone());
        let parent = roots.first().and_then(common);
        let parent = parent.filter(|own| {
            let mut others = roots.iter().map(common);
            others.all(|other| other.is_some_and(|other| other.pieces == own.pieces))
        });
        // Строка группы стоит над всем, что внутри, вместе с титрами выбранной плашки.
        let mut inside = roots.clone();
        inside.extend(roots.iter().flat_map(|root| self.members_of(*root)));
        let mut tracks = self.tracks().iter();
        let highest = tracks
            .find(|track| inside.iter().any(|clip| track.clip(*clip).is_some()))
            .map(|track| track.id())
            .ok_or(ClipOpError::NothingToGroup)?;
        let track = self.add_track_at(TrackKind::Text, NewTrackPlace::Above(highest))?;
        let group = self.add_clip(track, ClipSpec::group(range, middle))?;
        if let Some(parent) = parent {
            // У разрезанного родителя кусков несколько: берём тот, что виден сейчас.
            let shown = parent.pieces.iter().find(|piece| {
                self.clip(**piece)
                    .is_some_and(|clip| clip.timeline().contains(seen_at))
            });
            let shown = shown.or(parent.pieces.first()).copied();
            self.set_clip_parent(group, shown, seen_at, knowledge)?;
        }
        for clip in roots {
            self.set_clip_parent(clip, Some(group), seen_at, knowledge)?;
        }
        Ok(group)
    }

    /// Распускает группу: её клипы остаются там, где их видят, а сама она исчезает.
    pub(crate) fn ungroup_clip(
        &mut self,
        group: ClipId,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let known = self.clip(group).ok_or(ClipOpError::ClipNotFound)?;
        if !known.is_group() {
            return Err(ClipOpError::GroupExpected);
        }
        let above = known
            .belonging()
            .and_then(|own| own.pieces.first().copied());
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let children: Vec<ClipId> = clips
            .filter(|clip| clip.belongs_to(group))
            .map(Clip::id)
            .collect();
        for child in &children {
            self.set_clip_parent(*child, above, seen_at, knowledge)?;
        }
        self.delete_clip(group, knowledge)?;
        Ok(children)
    }

    pub(crate) fn fold_group(
        &mut self,
        group: ClipId,
        folded: bool,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(group)?;
        let ClipContent::Group { is_folded } = &mut clip.content else {
            return Err(ClipOpError::GroupExpected);
        };
        let before = std::mem::replace(is_folded, folded);
        Ok(EditOutcome::of(before != folded))
    }

    /// Клипы вот-вот уйдут из монтажа: их дети остаются там, где стояли в своём первом кадре.
    pub(super) fn release_children_of(&mut self, leaving: &[ClipId], knowledge: &Knowledge) {
        self.close_lines_without(leaving, knowledge);
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let orphans: Vec<(ClipId, Time)> = clips
            .filter(|clip| !leaving.contains(&clip.id()))
            .filter(|clip| {
                clip.belonging()
                    .is_some_and(|own| own.pieces.iter().all(|piece| leaving.contains(piece)))
            })
            .map(|clip| (clip.id(), clip.start()))
            .collect();
        for (orphan, start) in orphans {
            let sights = self.sights_of(orphan, knowledge);
            if let Some(clip) = self.clip_mut(orphan) {
                clip.leave_parent(start, &sights);
            }
        }
    }

    /// Клип разрезали: у его детей теперь два родителя, по одному на каждую половину времени.
    pub(super) fn share_children(&mut self, left: ClipId, right: ClipId) {
        for clip in self.clips_where(Clip::leans_on_others) {
            if let Some(own) = &mut clip.belonging
                && own.pieces.contains(&left)
            {
                own.pieces.push(right);
            }
            if let Some(shape) = clip.shape_mut() {
                shape.share_wraps(left, right);
            }
            clip.share_guide(left, right);
        }
    }

    /// Правка сдвинула середину клипа, хотя на экране он остался где был: левый край плашки оттянули,
    /// а правый стоит. Дети отсчитаны от середины, и без поправки они поехали бы.
    pub(super) fn hold_children(&mut self, parent: ClipId, before: Stance, after: Stance) {
        if before == after || !before.is_sound() {
            return;
        }
        let belongs = |clip: &Clip| {
            let own = clip.belonging.as_ref();
            own.is_some_and(|own| own.pieces.contains(&parent))
        };
        for clip in self.clips_where(belongs) {
            if let Some(own) = &mut clip.belonging {
                own.home.middle = Hitch::new(own.home, before, 1.0).place_for_shown(after.middle);
            }
        }
    }

    /// То же во всех монтажах проекта.
    pub(crate) fn drop_lost_parents_everywhere(&mut self) {
        let sequences: Vec<_> = self
            .sequences()
            .filter(|(_, montage)| montage.asking_clips().any(Clip::leans_on_others))
            .map(|(sequence, _)| sequence)
            .collect();
        for sequence in sequences {
            // Номера только что взяты у самого документа: такой монтаж есть всегда.
            let _ = self.in_sequence(sequence, Self::drop_lost_parents);
        }
    }

    /// Забывает родителей, которых рядом больше нет, и разрывает круги: в файле бывает что угодно.
    pub(super) fn drop_lost_parents(&mut self) {
        self.drop_lost_mattes();
        self.drop_lost_neighbours();
        let known: HashSet<ClipId> = self
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .filter(|clip| clip.has_place())
            .map(Clip::id)
            .collect();
        // Это идёт после каждой правки, а терять обычно нечего: такие клипы от соседних снимков не отделяются.
        for clip in self.clips_where(|clip| clip.may_have_lost(&known)) {
            if let Some(own) = &mut clip.belonging {
                own.pieces.retain(|piece| known.contains(piece));
            }
            let is_lost = |own: &Belonging| own.pieces.is_empty() || !own.home.is_sound();
            if clip.belonging.as_ref().is_some_and(is_lost) {
                clip.belonging = None;
            }
            if let Some(shape) = clip.shape_mut() {
                shape.drop_lost_wraps(|title| known.contains(title));
            }
            clip.drop_lost_guide(|guide| known.contains(guide));
        }
        self.untie_circles(
            |clip| Some(&clip.belonging.as_ref()?.pieces),
            |clip| clip.belonging = None,
        );
    }
}

/// Клипы с дорожек `tracks`, которые принадлежат `parent` прямо или через других.
pub(in crate::model) fn members_among(tracks: &[Track], parent: ClipId) -> Vec<ClipId> {
    let mut children: HashMap<ClipId, Vec<ClipId>> = HashMap::new();
    for clip in tracks.iter().flat_map(|track| track.clips()) {
        for piece in clip.belonging().into_iter().flat_map(|own| &own.pieces) {
            children.entry(*piece).or_default().push(clip.id());
        }
    }
    let mut found = Vec::new();
    let mut known = HashSet::new();
    let mut waiting = vec![parent];
    while let Some(parent) = waiting.pop() {
        for child in children.get(&parent).into_iter().flatten() {
            if known.insert(*child) {
                found.push(*child);
                waiting.push(*child);
            }
        }
    }
    found
}

/// Пропал ли кто-то из `pieces`: рядом остались только `known`. Пустой список тоже потерян: держаться не за кого.
pub(super) fn has_lost_pieces(pieces: &[ClipId], known: &HashSet<ClipId>) -> bool {
    pieces.is_empty() || !pieces.iter().all(|piece| known.contains(piece))
}

impl Clip {
    /// За кого клип держится: родитель, сосед и маска, все их куски.
    pub(super) fn holds_on_to(&self) -> Vec<ClipId> {
        let parents = self.belonging.iter().flat_map(|own| &own.pieces);
        let neighbours = self.beside.iter().flat_map(|own| &own.pieces);
        let mattes = self.matte.iter().flat_map(|own| &own.pieces);
        parents.chain(neighbours).chain(mattes).copied().collect()
    }

    /// Мог ли клип потерять того, за кого держится: рядом остались только `known`. Частицы и физику спрашивают
    /// о каждом клипе отдельно, поэтому для них ответ всегда «мог».
    fn may_have_lost(&self, known: &HashSet<ClipId>) -> bool {
        let lost_parent =
            |own: &Belonging| has_lost_pieces(&own.pieces, known) || !own.home.is_sound();
        self.belonging.as_ref().is_some_and(lost_parent)
            || self.shape().is_some_and(|shape| {
                shape
                    .wraps()
                    .iter()
                    .any(|title| has_lost_pieces(title, known))
            })
            || self
                .copies()
                .map(Copies::guide)
                .is_some_and(|guide| !guide.is_empty() && has_lost_pieces(guide, known))
            || self.simulation().is_some_and(Simulation::leans_on_others)
            || self
                .physics()
                .is_some_and(crate::model::physics::Physics::leans_on_others)
            || (!self.struck().is_empty() && has_lost_pieces(self.struck(), known))
    }

    /// Снято ли это камерой: такому клипу титры не принадлежат, за ним они следят.
    fn has_own_footage(&self) -> bool {
        matches!(self.content, ClipContent::Media(_))
    }

    /// Клип скопировали вместе с родителем: его копия принадлежит копии. `copy_of` отдаёт номер копии.
    pub(super) fn move_parents(&mut self, copy_of: impl Fn(ClipId) -> Option<ClipId>) {
        if let Some(own) = &mut self.belonging {
            let copies: Vec<ClipId> = own.pieces.iter().copied().filter_map(&copy_of).collect();
            if !copies.is_empty() {
                own.pieces = copies;
            }
        }
        if let Some(shape) = self.shape_mut() {
            shape.move_wraps(&copy_of);
        }
        self.move_guide(copy_of);
    }
}

#[cfg(test)]
#[path = "belongs_tests.rs"]
mod tests;
