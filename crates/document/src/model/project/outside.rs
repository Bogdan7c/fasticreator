//! Ручки графики снаружи: проект держит их список в порядке и ставит значения, которые выбрала копия.
//!
//! Список лежит у графики, значения — у клипа, который её показывает. Проект после каждой правки
//! выносит новые тексты, забывает исчезнувшее и рассказывает каждой копии, какие ручки у неё есть.
use super::{
    Clip, ClipContent, ClipOpError, EditOutcome, Look, Project, SequenceId, compound::look_knob_id,
};
use crate::model::{
    ids::{ClipId, CompoundId},
    keyframe::{KeyframeError, KeyframeParameter, StyleParameter, TrackEdit},
    mask::MaskParameter,
    media::MediaKind,
    outside::{
        Face, FaceKnob, OutsideChoices, OutsideKnob, OutsideValue, OutsideWhat, Socket, fresh_id,
        own_words_id,
    },
    text::{TextEdit, TextKind},
    time::Time,
};
use property::Id;
use std::{collections::HashSet, sync::Arc};

/// Правка списка ручек самой графики.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutsideListEdit {
    Show(Socket),
    /// Ручка пропадает из списка. Значения копий ждут, пока её не вынесут снова.
    Hide(Id),
    /// Пустое имя возвращает то, что подобрал редактор.
    Rename {
        id: Id,
        name: String,
    },
    /// Ставит ручку перед той видимой, которая сейчас стоит на месте `before`. Дальше последней — в конец.
    Move {
        id: Id,
        before: usize,
    },
}

/// Правка одной копии.
#[derive(Debug, Clone, PartialEq)]
pub enum OutsideEdit {
    Put(Vec<(Id, OutsideValue)>),
    Reset(Id),
    ResetAll,
}

/// Ручка в списке графики вместе с именем, под которым её видят.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedKnob {
    pub id: Id,
    pub name: String,
    /// Имя, которое подобрал редактор.
    pub usual_name: String,
    /// Первое из мест, которыми ручка управляет.
    pub socket: Socket,
    pub is_shown: bool,
}

/// Имя, которое подобрал редактор.
struct UsualName {
    label: String,
    /// Клип, чья это ручка. У текста имя и есть сам клип.
    owner: Option<String>,
    /// Такая же ручка есть и у самой графики: без хозяина не понять, чья она.
    is_common: bool,
}

impl UsualName {
    const fn alone(label: String) -> Self {
        Self {
            label,
            owner: None,
            is_common: false,
        }
    }
}

impl OutsideEdit {
    /// Набор текста: буквы складываются в одну отмену.
    pub fn changes_letters(&self) -> bool {
        match self {
            Self::Put(values) => {
                let mut values = values.iter();
                values.all(|(_, value)| matches!(value, OutsideValue::Words(_)))
            }
            Self::Reset(_) | Self::ResetAll => false,
        }
    }
}

impl Clip {
    /// Что копия графики поменяла у себя. `None` — это не графика, или у неё только звук.
    pub fn outside(&self) -> Option<&OutsideChoices> {
        self.shows_montage().then_some(&self.outside)
    }

    pub(super) fn outside_mut(&mut self) -> Option<&mut OutsideChoices> {
        self.shows_montage().then_some(&mut self.outside)
    }

    pub(super) fn keyed_outside(&mut self) -> Result<&mut OutsideChoices, KeyframeError> {
        self.outside_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    fn shows_montage(&self) -> bool {
        matches!(self.content, ClipContent::Compound(_)) && self.stream == MediaKind::Video
    }

    /// Что стоит у клипа на месте `what`. `None` — такого места у него нет.
    fn worn(&self, what: OutsideWhat) -> Option<OutsideValue> {
        match what {
            OutsideWhat::Words => self
                .title_words()
                .map(str::to_owned)
                .map(OutsideValue::Words),
            OutsideWhat::Picture => match self.content {
                ClipContent::Media(media) if self.stream == MediaKind::Video => {
                    Some(OutsideValue::Picture(media))
                }
                _ => None,
            },
            // У вложенной графики значения бывают любые, а не только числа.
            OutsideWhat::Knob(KeyframeParameter::Outside(id)) => {
                let outside = self.outside()?;
                Some(match outside.find(id)?.home {
                    OutsideValue::Words(_) => OutsideValue::Words(outside.words_of(id)?.to_owned()),
                    OutsideValue::Picture(_) => OutsideValue::Picture(outside.picture_of(id)?),
                    OutsideValue::Knob(_) => OutsideValue::Knob(outside.value_at(id, Time::ZERO)?),
                })
            }
            OutsideWhat::Knob(parameter) => {
                let shown = self.parameter_at(parameter, self.start())?;
                Some(OutsideValue::Knob(shown))
            }
        }
    }

    /// Текст титра. Субтитры не в счёт: их пишут с речи, а не заполняют.
    fn title_words(&self) -> Option<&str> {
        let ClipContent::Text { text } = &self.content else {
            return None;
        };
        let is_title = self.text_presentation()?.kind() == TextKind::Title;
        is_title.then_some(text.as_str())
    }

    /// Можно ли вынести это место наружу. Громкость правят линией, а контур — руками на картинке.
    pub fn can_be_outside(&self, what: OutsideWhat) -> bool {
        let is_drawn_by_hand = matches!(
            what,
            OutsideWhat::Knob(
                KeyframeParameter::Style(StyleParameter::Volume)
                    | KeyframeParameter::Mask {
                        parameter: MaskParameter::Path,
                        ..
                    }
            )
        );
        let is_shown = match what {
            OutsideWhat::Knob(parameter) => self.has_knob(parameter) || self.is_nested(what),
            OutsideWhat::Words | OutsideWhat::Picture => true,
        };
        !is_drawn_by_hand && is_shown && self.worn(what).is_some()
    }

    /// Это ручка графики внутри графики.
    fn is_nested(&self, what: OutsideWhat) -> bool {
        match what {
            OutsideWhat::Knob(KeyframeParameter::Outside(id)) => self
                .outside()
                .is_some_and(|outside| outside.find(id).is_some()),
            _ => false,
        }
    }

    /// Места, которые выносятся сами: свой текст и тексты вложенной графики.
    fn own_words(&self) -> Vec<Socket> {
        let clip = self.id();
        let own = self.title_words().map(|_| OutsideWhat::Words);
        let nested = self.outside().into_iter().flat_map(|outside| {
            let words = outside
                .face()
                .iter()
                .filter(|known| matches!(known.home, OutsideValue::Words(_)));
            words.map(|known| OutsideWhat::Knob(KeyframeParameter::Outside(known.id)))
        });
        own.into_iter()
            .chain(nested)
            .map(|what| Socket { clip, what })
            .collect()
    }

    /// Как назвать ручку, если человек её не назвал, и чья она: это говорят, когда одинаковых несколько.
    fn name_outside(&self, what: OutsideWhat) -> UsualName {
        let first_line = |words: &str| {
            let mut lines = words.lines().map(str::trim);
            lines.find(|line| !line.is_empty()).map(str::to_owned)
        };
        let own = self.title_words().and_then(first_line);
        let owner = own.unwrap_or_else(|| self.title().to_owned());
        let label = match what {
            OutsideWhat::Words => None,
            OutsideWhat::Picture => Some("Picture".to_owned()),
            OutsideWhat::Knob(parameter) => self.parameter_label(parameter),
        };
        match label {
            Some(label) => UsualName {
                label,
                owner: Some(owner),
                is_common: matches!(
                    what,
                    OutsideWhat::Knob(KeyframeParameter::Position | KeyframeParameter::Style(_))
                ),
            },
            None => UsualName::alone(owner),
        }
    }

    /// Ставит на место `what` значение снаружи. Своё движение ручки уступает ему целиком. Картинку ставит
    /// проект: ему известны файлы.
    pub(super) fn wear(&mut self, what: OutsideWhat, value: &OutsideValue) {
        match (what, value) {
            (OutsideWhat::Words, OutsideValue::Words(words)) => {
                // Отказать может только клип без титра, а у него этого места нет.
                let _ = self.edit_text(TextEdit::Write(words.clone()));
            }
            (OutsideWhat::Knob(KeyframeParameter::Outside(id)), value) => {
                if let Some(outside) = self.outside_mut() {
                    // Чистить у нетронутой ручки нечего.
                    let _ = outside.reset(id);
                    outside.put(id, value.clone());
                }
            }
            (OutsideWhat::Knob(parameter), OutsideValue::Knob(value)) => {
                let _ = self.set_lead(parameter, None);
                if self.keyframe_track(parameter).is_some() {
                    let _ = self.change_track(parameter, TrackEdit::Clear);
                }
                self.set_constant(parameter, value);
            }
            _ => {}
        }
    }
}

impl Project {
    /// Ручки графики, как их видно снаружи. Сам редактор берёт их у копии.
    #[cfg(any(test, feature = "test-support"))]
    pub fn face_of(&self, compound: CompoundId) -> &[FaceKnob] {
        self.compounds.face(compound)
    }

    /// Вынесена ли ручка наружу.
    pub fn outside_knob_at(&self, compound: CompoundId, socket: Socket) -> Option<&OutsideKnob> {
        let mut list = self.compound(compound)?.outside().iter();
        list.find(|knob| knob.is_shown && knob.sockets.contains(&socket))
    }

    /// Приводит списки в порядок и рассказывает копиям, какие ручки у них есть. Вызывается после любой
    /// правки.
    pub(super) fn tie_outside(&mut self) {
        for compound in self.innermost_first() {
            // Вложенные графики уже отдали сюда свои ручки: по тому, что от них осталось, судят и виды, и список.
            self.settle_looks(compound);
            self.keep_outside_list(compound);
            let looks = self.compound(compound).into_iter();
            let looks = looks.flat_map(|entry| entry.looks()).skip(1).map(Look::id);
            let looks: Vec<Option<Id>> = std::iter::once(None).chain(looks.map(Some)).collect();
            for look in looks {
                let face = self.look_outside(compound, look);
                let face = self.compounds.remember_face((compound, look), face);
                self.show_face(compound, look, &face);
            }
        }
    }

    /// Составные клипы в таком порядке, что вложенный идёт раньше того, в котором лежит.
    pub(super) fn innermost_first(&self) -> Vec<CompoundId> {
        fn visit(
            project: &Project,
            compound: CompoundId,
            seen: &mut HashSet<CompoundId>,
            order: &mut Vec<CompoundId>,
        ) {
            if !seen.insert(compound) {
                return;
            }
            let montage = project.montage(SequenceId::Compound(compound));
            let clips = montage.into_iter().flat_map(|montage| montage.clips());
            for inner in clips.filter_map(Clip::compound) {
                visit(project, inner, seen, order);
            }
            order.push(compound);
        }
        let (mut seen, mut order) = (HashSet::new(), Vec::new());
        for compound in self.compounds() {
            visit(self, compound.id(), &mut seen, &mut order);
        }
        order
    }

    /// Забывает места, которых больше нет, и выносит новые тексты.
    fn keep_outside_list(&mut self, compound: CompoundId) {
        let Some(entry) = self.compound(compound) else {
            return;
        };
        let sequence = SequenceId::Compound(compound);
        let is_alive = |socket: &Socket| {
            // Ручка может быть лишь в одном из видов: у эффекта, которого в остальных нет.
            let looks = entry
                .looks()
                .iter()
                .filter_map(|look| look.clip(socket.clip));
            let mut clips = self.clip_in(sequence, socket.clip).into_iter().chain(looks);
            clips.any(|clip| clip.worn(socket.what).is_some())
        };
        let mut list = entry.outside().to_vec();
        for knob in &mut list {
            knob.sockets.retain(is_alive);
        }
        list.retain(|knob| !knob.sockets.is_empty());
        // Надписи диаграммы пишет таблица: каждую из них снаружи не выносят.
        let words = if entry.chart().is_some() {
            Vec::new()
        } else {
            self.new_words(sequence, &list)
        };
        for socket in words {
            let id = own_words_id(socket.clip, &list);
            list.extend(id.map(|id| OutsideKnob::new(id, socket)));
        }
        if list != entry.outside()
            && let Some(entry) = self.compounds.find_mut(compound)
        {
            entry.set_outside(list);
        }
    }

    /// Тексты, которых в списке ещё нет, в том порядке, в каком их читают: сверху вниз и слева направо.
    fn new_words(&self, sequence: SequenceId, known: &[OutsideKnob]) -> Vec<Socket> {
        let is_known = |socket: &Socket| known.iter().any(|knob| knob.sockets.contains(socket));
        let clips = self.montage(sequence).into_iter();
        let clips = clips.flat_map(|montage| montage.clips());
        let mut new: Vec<_> = clips
            .flat_map(|clip| {
                let style = clip.evaluated_style_at(clip.start());
                let place = (style.pos_y.round() as i64, style.pos_x.round() as i64);
                let sockets = clip.own_words().into_iter();
                sockets.map(move |socket| ((place, clip.start()), socket))
            })
            .filter(|(_, socket)| !is_known(socket))
            .collect();
        new.sort_by_key(|(place, _)| *place);
        new.into_iter().map(|(_, socket)| socket).collect()
    }

    /// Весь список графики вместе со спрятанным: по нему список и правят.
    pub fn outside_list(&self, compound: CompoundId) -> Vec<ListedKnob> {
        let sequence = SequenceId::Compound(compound);
        let list = self.compound(compound).into_iter();
        let list = list.flat_map(|entry| entry.outside());
        let listed = list.filter_map(|knob| {
            let socket = *knob.sockets.first()?;
            let clip = self.clip_in(sequence, socket.clip)?;
            Some((knob, socket, clip.name_outside(socket.what)))
        });
        let listed: Vec<_> = listed.collect();
        let has_twin = |label: &str| {
            let mut same = listed.iter().filter(|(_, _, usual)| usual.label == label);
            same.nth(1).is_some()
        };
        let named = listed.iter().map(|(knob, socket, usual)| {
            let usual_name = match &usual.owner {
                // Подпись длиннее столбца обрезается справа, поэтому сама ручка названа первой.
                Some(owner) if usual.is_common || has_twin(&usual.label) => {
                    format!("{} ({owner})", usual.label)
                }
                _ => usual.label.clone(),
            };
            ListedKnob {
                id: knob.id,
                name: knob.name.clone().unwrap_or_else(|| usual_name.clone()),
                usual_name,
                socket: *socket,
                is_shown: knob.is_shown,
            }
        });
        named.collect()
    }

    /// Ручки графики, какими их видит копия, показывающая вид `look`.
    fn look_outside(&self, compound: CompoundId, look: Option<Id>) -> Vec<FaceKnob> {
        let sequence = SequenceId::Compound(compound);
        let entry = self.compound(compound);
        let own = look.and_then(|look| entry?.own_look(look));
        let list = self.outside_list(compound).into_iter();
        let shown = list.filter(|knob| knob.is_shown).filter_map(|knob| {
            let ListedKnob {
                id, name, socket, ..
            } = knob;
            let clip = own.and_then(|look| look.clip(socket.clip));
            let clip = clip.or_else(|| self.clip_in(sequence, socket.clip))?;
            let home = clip.worn(socket.what)?;
            let described = match socket.what {
                OutsideWhat::Knob(parameter) => clip.knob_of(parameter),
                OutsideWhat::Words | OutsideWhat::Picture => None,
            };
            let described = described.map(|own| own.clone().called(id, &name).on_its_own());
            Some(FaceKnob {
                id,
                name,
                home,
                knob: described,
            })
        });
        let choice = entry.and_then(|entry| entry.look_knob());
        choice.into_iter().chain(shown).collect()
    }

    /// Отдаёт ручки всем копиям, которые показывают вид `look`, и тем их клипам, что лежат в видах других график.
    /// Значения ручек, которых в списке больше нет, копии забывают.
    fn show_face(&mut self, compound: CompoundId, look: Option<Id>, face: &Face) {
        let Some(entry) = self.compound(compound) else {
            return;
        };
        let own_looks: Vec<Id> = entry.looks().iter().skip(1).map(Look::id).collect();
        let choice = look_knob_id().filter(|_| !own_looks.is_empty());
        let listed = entry.outside().iter().map(|knob| knob.id);
        let known: HashSet<Id> = listed.chain(choice).collect();
        let is_behind = |clip: &Clip| {
            // Вид, которого нет, и первый вид выглядят одинаково.
            let chosen = clip.look().filter(|chosen| own_looks.contains(chosen));
            clip.compound() == Some(compound)
                && chosen == look
                && clip
                    .outside()
                    .is_some_and(|outside| !outside.is_up_to_date(face, &known))
        };
        let show = |clip: &mut Clip| {
            if let Some(outside) = clip.outside_mut() {
                outside.show_face(Arc::clone(face), &known);
            }
        };
        let places: Vec<(SequenceId, ClipId)> = self
            .sequences()
            .flat_map(|(sequence, montage)| {
                let behind = montage.clips().filter(|clip| is_behind(clip));
                behind.map(move |clip| (sequence, clip.id()))
            })
            .collect();
        for (sequence, clip) in places {
            if let Some(clip) = self.clip_in_mut(sequence, clip) {
                show(clip);
            }
        }
        self.look_clips_where(is_behind).for_each(show);
    }

    /// Правит список ручек, которые графика показывает снаружи.
    pub(crate) fn edit_outside_list(
        &mut self,
        compound: CompoundId,
        edit: OutsideListEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let entry = self.compound(compound);
        let entry = entry.ok_or(ClipOpError::CompoundNotFound)?;
        let mut ids = self.ids.clone();
        let mut list = entry.outside().to_vec();
        let place_of = |list: &[OutsideKnob], id| {
            let place = list.iter().position(|knob| knob.id == id);
            place.ok_or(ClipOpError::OutsideKnobNotFound)
        };
        match edit {
            OutsideListEdit::Show(socket) => {
                let clip = self.clip_in(SequenceId::Compound(compound), socket.clip);
                let clip = clip.ok_or(ClipOpError::ClipNotFound)?;
                let looks = entry
                    .looks()
                    .iter()
                    .filter_map(|look| look.clip(socket.clip));
                let mut known = std::iter::once(clip).chain(looks);
                if !known.any(|clip| clip.can_be_outside(socket.what)) {
                    return Err(ClipOpError::OutsideKnobNotFound);
                }
                let hidden = list.iter().position(|knob| knob.sockets.contains(&socket));
                match hidden {
                    Some(place) if list[place].is_shown => {}
                    // Вернувшаяся ручка встаёт последней, как и новая.
                    Some(place) => {
                        let mut knob = list.remove(place);
                        knob.is_shown = true;
                        list.push(knob);
                    }
                    None => {
                        let id = fresh_id(socket, &mut ids);
                        let id = id.ok_or(ClipOpError::OutsideKnobNotFound)?;
                        list.push(OutsideKnob::new(id, socket));
                    }
                }
            }
            OutsideListEdit::Hide(id) => {
                let place = place_of(&list, id)?;
                list[place].is_shown = false;
            }
            OutsideListEdit::Rename { id, name } => {
                let place = place_of(&list, id)?;
                let name = name.trim();
                list[place].name = (!name.is_empty()).then(|| name.to_owned());
            }
            OutsideListEdit::Move { id, before } => {
                let place = place_of(&list, id)?;
                let shown = list.iter().enumerate().filter(|(_, knob)| knob.is_shown);
                let target = shown.map(|(place, _)| place).nth(before);
                let target = target.unwrap_or(list.len());
                let knob = list.remove(place);
                // Место после вынутой ручки сдвинулось на одно.
                list.insert(target - usize::from(target > place), knob);
            }
        }
        if list == entry.outside() {
            return Ok(EditOutcome::Unchanged);
        }
        self.ids = ids;
        let entry = self.compounds.find_mut(compound);
        entry
            .ok_or(ClipOpError::CompoundNotFound)?
            .set_outside(list);
        Ok(EditOutcome::Changed)
    }

    /// Меняет ручки одной копии графики.
    pub(crate) fn edit_outside(
        &mut self,
        clip: ClipId,
        edit: OutsideEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let known = known.outside().ok_or(ClipOpError::CompoundExpected)?;
        let is_missing = |id: &Id| known.find(*id).is_none();
        let is_refused = match &edit {
            OutsideEdit::Put(values) => values.iter().any(|(id, _)| is_missing(id)),
            OutsideEdit::Reset(id) => is_missing(id),
            OutsideEdit::ResetAll => false,
        };
        if is_refused {
            return Err(ClipOpError::OutsideKnobNotFound);
        }
        self.edit_animation(clip, |clip| {
            let outside = clip.keyed_outside()?;
            match edit {
                OutsideEdit::Put(values) => {
                    for (id, value) in values {
                        outside.put(id, value);
                    }
                    Ok(())
                }
                OutsideEdit::Reset(id) => outside.reset(id),
                OutsideEdit::ResetAll => {
                    outside.reset_all();
                    Ok(())
                }
            }
        })
    }

    /// Клип внутри графики разрезали: вынесенная ручка теперь управляет обеими частями.
    pub(super) fn share_outside(&mut self, left: ClipId, right: ClipId) {
        let SequenceId::Compound(open) = self.open_sequence() else {
            return;
        };
        let halves = self.clip(left).cloned().zip(self.clip(right).cloned());
        let Some(((first, second), entry)) = halves.zip(self.compounds.find_mut(open)) else {
            return;
        };
        let mut list = entry.outside().to_vec();
        for knob in &mut list {
            knob.share_with_copy(&|socket| first.same_place_in(&second, socket));
        }
        entry.set_outside(list);
    }
}

impl Clip {
    /// То же место у копии этого клипа: эффекты и маски там под новыми номерами.
    pub(super) fn same_place_in(&self, copy: &Self, socket: Socket) -> Option<Socket> {
        if socket.clip != self.id() {
            return None;
        }
        let what = match socket.what {
            OutsideWhat::Knob(parameter) => OutsideWhat::Knob(self.same_knob_in(copy, parameter)?),
            same => same,
        };
        let clip = copy.id();
        Some(Socket { clip, what })
    }
}

#[cfg(test)]
#[path = "outside_tests.rs"]
mod tests;
