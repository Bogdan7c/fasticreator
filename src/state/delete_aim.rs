//! Куда целит Delete человека и что с этим делает чужая программа.
//!
//! Программа может попросить окно выбрать другое, но рука важнее: человек нажмёт Delete, думая о том, что выбрал сам. Поэтому на
//! время чужого выбора прежняя цель держится ([`DeleteHold`]), пока человек не щёлкнет или не выберет что-нибудь сам.
use crate::{
    model::{
        ids::{ClipId, MarkerId, MaskId, NoteId, TableId, TransitionId},
        pins::PinNumber,
        project::Material,
        time::TimeRange,
    },
    state::{client_view::Seat, key_desk::KeyframeSelection, speech_selection::WordSpan},
};

/// То, что сотрёт Delete.
#[derive(Debug, Clone, PartialEq)]
pub enum DeleteTarget {
    /// Человек ничего не выбирал.
    Nothing,
    Mask {
        clip: ClipId,
        mask: MaskId,
    },
    Pin {
        clip: ClipId,
        pin: PinNumber,
    },
    /// Ячейки открытой таблицы: их стирает она сама, пока клавиши у неё.
    Cells(TableId),
    Notes(Vec<NoteId>),
    Words(WordSpan),
    /// Таблица, выбранная в библиотеке.
    Table(TableId),
    /// Файл или графика, выбранные в библиотеке.
    Material(Material),
    Keys(Vec<KeyframeSelection>),
    Transition(TransitionId),
    Marker(MarkerId),
    Range(TimeRange),
    Clips(Vec<ClipId>),
}

/// Прежняя цель человека, пока на экране выбор программы.
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteHold {
    pub target: DeleteTarget,
    /// Откуда человек её выбирал. Программа могла открыть другую ветку или другой монтаж: номера там те же, а вещи не те.
    pub seat: Seat,
    /// Чей это выбор на экране.
    pub chosen_by: String,
}
