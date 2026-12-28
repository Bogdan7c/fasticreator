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
mod changes;
mod leads;
mod montage;
mod numbers;
#[cfg(test)]
pub(crate) mod tests;
mod ties;

use super::{Project, SequenceId, place::Place};
use crate::model::{difference::DocumentObject, ids::ClipId, labour};
use changes::Changes;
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
    /// Место клипа ведут сразу путь и отдельные оси, или оси с ключами названы одним целым: файл вернул бы что-то одно.
    PathAndAxes,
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
    /// Клипы держатся друг за друга по кругу: родители, соседи, маски или ведущие ручки.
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
    pub const ALL: [Self; 24] = [
        Self::SpotTaken,
        Self::WrongTrack,
        Self::LayerOnMainTrack,
        Self::ClipsOutOfOrder,
        Self::MaterialMissing,
        Self::MaterialEnded,
        Self::KeyOutsideClip,
        Self::NotANumber,
        Self::PathAndAxes,
        Self::MotionUnsuited,
        Self::FolderTorn,
        Self::TooManyMarks,
        Self::LinkOnOneTrack,
        Self::TieLost,
        Self::TieCircle,
        Self::ObjectLost,
        Self::TransitionMisplaced,
        Self::MarkersTogether,
        Self::MarkerBeforeStart,
        Self::CompoundInItself,
        Self::CompoundEmpty,
        Self::LookAstray,
        Self::NumberTwice,
        Self::NumberNotIssued,
    ];

    /// Постоянное имя причины для клиентов. Где то же самое умеет сказать отдельная команда, имя у них одно.
    pub const fn code(self) -> &'static str {
        match self {
            Self::SpotTaken => "spot.taken",
            Self::WrongTrack => "track.wrong_kind",
            Self::LayerOnMainTrack => "layer.on_main_track",
            Self::ClipsOutOfOrder => "track.clips_out_of_order",
            Self::MaterialMissing => "clip.material_missing",
            Self::MaterialEnded => "media.too_short",
            Self::KeyOutsideClip => "key.outside_clip",
            Self::NotANumber => "value.not_finite",
            Self::PathAndAxes => "clip.path_and_axes",
            Self::MotionUnsuited => "motion.rejected",
            Self::FolderTorn => "effects.folder_torn",
            Self::TooManyMarks => "clip.too_many_marks",
            Self::LinkOnOneTrack => "link.same_track",
            Self::TieLost => "clip.tie_lost",
            Self::TieCircle => "clip.tie_circle",
            Self::ObjectLost => "clip.object_lost",
            Self::TransitionMisplaced => "transition.misplaced",
            Self::MarkersTogether => "marker.same_moment",
            Self::MarkerBeforeStart => "time.negative",
            Self::CompoundInItself => "compound.into_itself",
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
        labour::note();
        let found = self.find_breaches(before);
        if found.is_empty() {
            return found;
        }
        // Обычно сюда не доходят, поэтому прежний документ обходят целиком и только теперь.
        let known = before.breaches();
        found
            .into_iter()
            .filter(|breach| !known.contains(breach))
            .collect()
    }

    /// Все нарушенные правила документа: так проверяют тот, о прошлом которого ничего не известно.
    pub fn breaches(&self) -> Vec<Breach> {
        // У пустого проекта общего с этим нет ничего, поэтому обойдут всё.
        self.find_breaches(&Self::new(self.settings))
    }

    fn find_breaches(&self, before: &Self) -> Vec<Breach> {
        let changes = Changes::between(before, self);
        let mut found = Breaches::default();
        self.check_nesting(&changes, &mut found);
        // Всё остальное спускается по вложенным монтажам и в круге не остановилось бы.
        if !found.0.is_empty() {
            return found.0;
        }
        numbers::check_numbers(&changes, &mut found);
        self.check_compounds(before, &mut found);
        self.check_montages(&changes, &mut found);
        self.check_ties(&changes, &mut found);
        found.0
    }

    /// Составные клипы не входят сами в себя. Замкнуть круг может только клип, который пришёл внутрь одного из них.
    fn check_nesting(&self, changes: &Changes<'_>, found: &mut Breaches) {
        for apart in &changes.montages {
            let SequenceId::Compound(outer) = apart.sequence else {
                continue;
            };
            let mut shown = apart.clips().filter_map(|one| one.clip.compound());
            if shown.any(|inner| self.compound_contains(inner, outer)) {
                let object = DocumentObject::Compound(outer);
                found.note(Rule::CompoundInItself, Place::MAIN, [object]);
            }
        }
    }

    /// У составного клипа есть длина и содержимое, а каждый его вид говорит о клипах, которые в нём есть.
    fn check_compounds(&self, before: &Self, found: &mut Breaches) {
        if self.compounds.is_same(&before.compounds) {
            return;
        }
        for compound in self.compounds() {
            let sequence = SequenceId::Compound(compound.id());
            let montage = self.montage(sequence);
            let montages = montage.zip(before.montage(sequence));
            let is_same_montage = montages.is_some_and(|(now, was)| now.is_same(&was));
            if is_same_montage && before.compound(compound.id()) == Some(compound) {
                continue;
            }
            let object = DocumentObject::Compound(compound.id());
            let is_whole = compound.length().ticks() > 0 && montage.is_some();
            found.note_if(!is_whole, Rule::CompoundEmpty, Place::MAIN, object);
            self.check_looks(Place::of(sequence), compound, found);
        }
    }

    /// Пары клипов одной дорожки, которые теперь стоят друг на друге, а в `before` не стояли. На слоях это законно: там
    /// наложение — смысл. Но рукой в окне так не получится, и если пару сложили двое, каждый видел место свободным.
    pub fn crowded_since(&self, before: &Self) -> Vec<Crowded> {
        let changes = Changes::between(before, self);
        let mut crowded = Vec::new();
        for apart in &changes.montages {
            let sequence = apart.sequence;
            let pairs = apart.tracks.iter();
            let pairs = pairs.flat_map(|track| montage::new_overlaps(apart, track));
            crowded.extend(pairs.map(|clips| Crowded { sequence, clips }));
        }
        crowded.sort_unstable();
        crowded.dedup();
        crowded
    }
}
