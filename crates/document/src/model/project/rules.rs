//! Правила документа, верные после любой правки, отмены, повтора и слияния, кто бы их ни сделал.
//!
//! Команды проверяют каждая своё и на том документе, который застали. Две правки, верные порознь, вместе могут его
//! сломать: два клипа встали на одно свободное место. Поэтому итог проверяют здесь ещё раз, целиком.
//!
//! Проверка сравнивает документ с прежним и обходит только изменённое и то, что от него зависит. О нарушении, которое было
//! и до правки, она молчит: проект открыли таким, и чинить его эта правка не бралась.
//!
//! Правило — это то, без чего документ неверен: он не откроется из файла или потеряет в нём часть себя. Чего окно лишь
//! избегает, говорит [`Project::crowded_since`]: наложенные слои законны, но нечаянно их не делают.
mod montage;
mod numbers;
#[cfg(test)]
pub(crate) mod tests;

use super::{Project, SequenceId, place::Place};
use crate::model::{difference::DocumentObject, ids::ClipId};
use std::fmt;

/// Правило, которое документ нарушил.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// На главной дорожке в одно время стоят два клипа.
    SpotTaken,
    /// Клип стоит на дорожке другого вида.
    WrongTrack,
    /// Слой эффектов лежит на самой нижней дорожке, и менять ему нечего.
    LayerOnMainTrack,
    /// Клипы дорожки идут не по времени.
    ClipsOutOfOrder,
    /// Файла, потока или составного клипа, который клип показывает, в проекте нет.
    MaterialMissing,
    /// Клип берёт из файла больше, чем в нём есть.
    MaterialEnded,
    /// Ключ стоит за концом клипа.
    KeyOutsideClip,
    /// Место, размер или другая ручка клипа — не число: такой документ не записать.
    NotANumber,
    /// Движение клипу не подходит.
    MotionUnsuited,
    /// Папка эффектов разорвана чужим эффектом или осталась пустой.
    FolderTorn,
    /// Булавок, зон или сил на клипе больше, чем бывает: лишние из файла не вернутся.
    TooManyMarks,
    /// Двое из одной связи лежат на одной дорожке.
    LinkOnOneTrack,
    /// Клип держится за другой, которого рядом нет.
    TieLost,
    /// Клипы держатся друг за друга по кругу: родители, соседи или маски.
    TieCircle,
    /// Клип, маска или линия идут за предметом, которого в проекте нет.
    ObjectLost,
    /// Переход стоит не на склейке, длиннее своих клипов или делит склейку с другим.
    TransitionMisplaced,
    /// Два маркера в одной точке.
    MarkersTogether,
    /// Маркер раньше нуля.
    MarkerBeforeStart,
    /// Составной клип показывает сам себя.
    CompoundInItself,
    /// У составного клипа нет длины или содержимого.
    CompoundEmpty,
    /// Вид графики помнит клип, которого в ней нет или который стоит уже иначе.
    LookAstray,
    /// Одним номером названы двое.
    NumberTwice,
    /// Номер объекта проект ещё не выдавал: следующий новый получил бы его же.
    NumberNotIssued,
}

impl Rule {
    /// Постоянное имя причины для клиентов.
    pub const fn code(self) -> &'static str {
        match self {
            Self::SpotTaken => "clip.spot_taken",
            Self::WrongTrack => "clip.wrong_track",
            Self::LayerOnMainTrack => "clip.layer_on_main_track",
            Self::ClipsOutOfOrder => "track.clips_out_of_order",
            Self::MaterialMissing => "clip.material_missing",
            Self::MaterialEnded => "clip.material_ended",
            Self::KeyOutsideClip => "clip.key_outside",
            Self::NotANumber => "clip.not_a_number",
            Self::MotionUnsuited => "clip.motion_unsuited",
            Self::FolderTorn => "effects.folder_torn",
            Self::TooManyMarks => "clip.too_many_marks",
            Self::LinkOnOneTrack => "link.on_one_track",
            Self::TieLost => "clip.tie_lost",
            Self::TieCircle => "clip.tie_circle",
            Self::ObjectLost => "clip.object_lost",
            Self::TransitionMisplaced => "transition.misplaced",
            Self::MarkersTogether => "marker.same_moment",
            Self::MarkerBeforeStart => "marker.before_start",
            Self::CompoundInItself => "compound.in_itself",
            Self::CompoundEmpty => "compound.empty",
            Self::LookAstray => "look.astray",
            Self::NumberTwice => "object.number_twice",
            Self::NumberNotIssued => "object.number_not_issued",
        }
    }
}

/// Нарушенное правило и те, кто его нарушил.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Breach {
    pub rule: Rule,
    pub place: Place,
    /// Кто не ладит. У пары оба, меньший номер первым.
    pub objects: Vec<DocumentObject>,
}

impl fmt::Display for Breach {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {:?}", self.rule.code(), self.objects)
    }
}

/// Два клипа, которые правка положила друг на друга.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Crowded {
    pub sequence: SequenceId,
    pub clips: [ClipId; 2],
}

/// Найденные нарушения.
#[derive(Default)]
struct Breaches(Vec<Breach>);

impl Breaches {
    fn note(
        &mut self,
        rule: Rule,
        place: Place,
        objects: impl IntoIterator<Item = DocumentObject>,
    ) {
        let mut objects: Vec<DocumentObject> = objects.into_iter().collect();
        objects.sort_unstable();
        let breach = Breach {
            rule,
            place,
            objects,
        };
        if !self.0.contains(&breach) {
            self.0.push(breach);
        }
    }

    fn note_if(&mut self, is_broken: bool, rule: Rule, place: Place, object: DocumentObject) {
        if is_broken {
            self.note(rule, place, [object]);
        }
    }
}

impl Project {
    /// Какие правила документ нарушает теперь, а в `before` не нарушал. Пусто — документ верен: он сохраняется и
    /// открывается равным.
    ///
    /// Документ приходит и остаётся в начале: место у нарушений своё.
    pub fn breaches_since(&self, before: &Self) -> Vec<Breach> {
        if self.is_same(before) {
            return Vec::new();
        }
        let found = self.find_breaches(Some(before));
        if found.is_empty() {
            return found;
        }
        // Обычно сюда не доходят, поэтому прежний документ обходят целиком и только теперь.
        let known = before.find_breaches(None);
        found
            .into_iter()
            .filter(|breach| !known.contains(breach))
            .collect()
    }

    /// Все нарушенные правила документа: так проверяют тот, о прошлом которого ничего не известно.
    pub fn breaches(&self) -> Vec<Breach> {
        self.find_breaches(None)
    }

    fn find_breaches(&self, before: Option<&Self>) -> Vec<Breach> {
        let mut found = Breaches::default();
        self.check_nesting(before, &mut found);
        // Всё остальное спускается по вложенным монтажам и в круге не остановилось бы.
        if !found.0.is_empty() {
            return found.0;
        }
        self.check_numbers(before, &mut found);
        self.check_compounds(before, &mut found);
        self.check_montages(before, &mut found);
        self.check_ties(&mut found);
        found.0
    }

    /// Составные клипы не входят сами в себя.
    fn check_nesting(&self, before: Option<&Self>, found: &mut Breaches) {
        if before.is_some_and(|before| self.has_same_nesting(before)) {
            return;
        }
        for compound in self.compounds() {
            let montage = self.montage(SequenceId::Compound(compound.id()));
            let inside = montage.into_iter().flat_map(|montage| montage.clips());
            let mut shown = inside.filter_map(super::Clip::compound);
            if shown.any(|inner| self.compound_contains(inner, compound.id())) {
                let object = DocumentObject::Compound(compound.id());
                found.note(Rule::CompoundInItself, Place::MAIN, [object]);
            }
        }
    }

    /// У составного клипа есть длина и содержимое, а каждый его вид говорит о клипах, которые в нём есть.
    fn check_compounds(&self, before: Option<&Self>, found: &mut Breaches) {
        if before.is_some_and(|before| self.has_same_nesting(before)) {
            return;
        }
        for compound in self.compounds() {
            let sequence = SequenceId::Compound(compound.id());
            let object = DocumentObject::Compound(compound.id());
            let is_whole = compound.length().ticks() > 0 && self.montage(sequence).is_some();
            found.note_if(!is_whole, Rule::CompoundEmpty, Place::MAIN, object);
            self.check_looks(Place::of(sequence), compound, found);
        }
    }

    /// Те же ли это составные клипы вместе с содержимым: главный монтаж сюда не входит.
    fn has_same_nesting(&self, before: &Self) -> bool {
        self.compounds.is_same(&before.compounds)
    }

    /// Чего открытие файла не досчиталось бы: связей с пропавшими клипами и предметами и связей по кругу.
    fn check_ties(&self, found: &mut Breaches) {
        let mut repaired = self.clone();
        repaired.drop_lost_parents_everywhere();
        repaired.drop_lost_follows();
        // Чинить нечего почти всегда, и тогда документ остался той же памятью.
        if repaired.is_same(self) {
            return;
        }
        for (sequence, montage) in self.sequences() {
            let place = Place::of(sequence);
            for clip in montage.clips() {
                let Some(kept) = repaired.clip_in(sequence, clip.id()) else {
                    continue;
                };
                if kept == clip {
                    continue;
                }
                let held = clip.holds_on_to();
                let is_untied = kept.leans_on_others() != clip.leans_on_others()
                    || kept.belonging != clip.belonging
                    || kept.beside != clip.beside
                    || kept.matte != clip.matte;
                let rule = match is_untied {
                    // Все на месте, а связь всё равно пришлось бы снять: она идёт по кругу.
                    true if held.iter().all(|clip| self.has_clip_in(sequence, *clip)) => {
                        Rule::TieCircle
                    }
                    true => Rule::TieLost,
                    false => Rule::ObjectLost,
                };
                let clips = std::iter::once(clip.id()).chain(held);
                found.note(rule, place, clips.map(DocumentObject::Clip));
            }
        }
    }

    fn has_clip_in(&self, sequence: SequenceId, clip: ClipId) -> bool {
        self.clip_in(sequence, clip).is_some()
    }

    /// Пары клипов одной дорожки, которые теперь стоят друг на друге, а в `before` не стояли. На слоях это законно: там
    /// наложение — смысл. Но рукой в окне так не получится, и если пару сложили двое, каждый видел место свободным.
    pub fn crowded_since(&self, before: &Self) -> Vec<Crowded> {
        let mut crowded = Vec::new();
        self.each_new_overlap(Some(before), |sequence, _, clips| {
            crowded.push(Crowded { sequence, clips });
        });
        crowded.sort_unstable();
        crowded.dedup();
        crowded
    }
}
