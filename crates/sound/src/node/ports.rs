//! Входы узла: звук, удары и ноты.
use super::{Extent, Length};
use property::{Id, Knob, KnobKind, Unit};

/// Звуковой вход. Вход в `node.toml` называют именем, под которым он виден шейдеру.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputPort {
    pub id: Id,
    /// Без соединения узел не имеет смысла. Необязательный вход без соединения молчит.
    pub is_required: bool,
    /// На сколько отсчётов назад узел читает этот вход.
    pub history: u32,
}

/// Вход ударов.
#[derive(Clone, Debug, PartialEq)]
pub struct HitPort {
    /// Сколько удар слышен: столько узел о нём помнит.
    pub reach: Extent,
    /// Сколько ударов звучит одновременно. Из лишних пропадают самые старые.
    pub most: u32,
    /// За сколько стихает лишний.
    pub fade: Length,
    /// Ручки, значение которых удар запоминает на первом своём отсчёте.
    pub keeps: Vec<Id>,
    /// Числа, которые удар несёт с собой, по порядку слов в таблице.
    pub(crate) carried: Vec<Carried>,
}

/// Вход нот.
#[derive(Clone, Debug, PartialEq)]
pub struct NotePort {
    /// Сколько нота слышна после `reach_from`.
    pub reach: Extent,
    pub reach_from: ReachFrom,
    /// В какой октаве на нём обычно играют, считая от средней: бас — на две ниже. На звук не влияет, это подсказка тому, кто
    /// ставит первую ноту.
    pub octave: i8,
    /// Сколько нот звучит одновременно. Лишняя вытесняет самую старую из звучащих.
    pub most: u32,
    /// За сколько стихает вытесненная нота.
    pub fade: Length,
    /// Ручки, значение которых нота запоминает на первом своём отсчёте.
    pub keeps: Vec<Id>,
    /// Свойства отдельной ноты, которые узел понимает. Описаны как ручки: у них есть имя, пределы и умолчание.
    pub expression: Vec<Knob>,
    /// Числа, которые нота несёт с собой, по порядку слов в таблице.
    pub(crate) carried: Vec<Carried>,
}

/// Откуда отмеряют, сколько ещё слышна нота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReachFrom {
    /// С мига, когда ноту отпустили: так живут инструменты, которые тянут звук.
    Release,
    /// С начала ноты: колокольчик и барабан звенят, сколько умеют, сколько бы их ни держали.
    Start,
}

/// Свойство ноты, которое исполняет сама программа: какую долю длины, считая от конца, высота едет к следующей ноте.
/// Узлу достаточно назвать его среди своих и спрашивать фазу у `note_phase`.
pub(crate) const SLIDE: &str = "slide";

/// Число, которое удар или нота несёт с собой.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Carried {
    pub(crate) id: Id,
    /// Свойство ноты; `None` — ручка узла.
    pub(crate) expression: Option<Knob>,
    /// Место среди слов голоса.
    pub(crate) place: u32,
    /// За самим числом идёт шаг фазы: ручка в герцах, а частоту, умноженную на время, `f32` на минуте звука уже не
    /// удержит.
    pub(crate) has_phase: bool,
}

impl Carried {
    pub(crate) fn list(keeps: &[&Knob], expression: &[Knob]) -> Vec<Self> {
        let mut place = 0;
        let kept = keeps
            .iter()
            .map(|knob| (knob.id(), None, is_in_hertz(knob)));
        let own = expression
            .iter()
            .map(|knob| (knob.id(), Some(knob.clone()), false));
        let carried = kept.chain(own).map(|(id, expression, has_phase)| {
            let number = Self {
                id,
                expression,
                place,
                has_phase,
            };
            place += number.words();
            number
        });
        carried.collect()
    }

    const fn words(&self) -> u32 {
        1 + self.has_phase as u32
    }

    /// Сколько слов несёт один голос.
    pub(crate) fn total(list: &[Self]) -> u32 {
        list.last().map_or(0, |last| last.place + last.words())
    }
}

fn is_in_hertz(knob: &Knob) -> bool {
    matches!(knob.kind(), KnobKind::Number(number) if number.unit() == Unit::Hertz)
}
