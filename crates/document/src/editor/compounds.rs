//! Команды составных клипов: свернуть, развернуть, отделить копию, назвать, убрать.

use super::{CommandError, DocumentChange, DocumentRevision, EditorController};
use crate::model::chart::ChartSpec;
use crate::model::drawing::Drawing;
use crate::model::ids::{ClipId, CompoundId};
use crate::model::knowledge::Knowledge;
use crate::model::mask::MaskVector;
use crate::model::project::{
    CompoundOpError, Delivery, EditOutcome, EndLengths, LinkPolicy, LookEdit, Project, SequenceId,
    TemplateMark,
};
use crate::model::time::Time;
use property::Id;

#[derive(Debug, Clone, PartialEq)]
pub enum CompoundEdit {
    /// Собрать клипы в новый составной клип на их месте.
    Fold {
        clips: Vec<ClipId>,
        links: LinkPolicy,
        /// Середина того, что видно: вокруг неё вертится и растёт графика. Составной клип с видео
        /// вертится вокруг середины кадра.
        center: Option<MaskVector>,
    },
    /// Вернуть содержимое на дорожки вместо самих составных клипов.
    BreakApart {
        clips: Vec<ClipId>,
        links: LinkPolicy,
    },
    /// Дать клипу собственную копию содержимого.
    MakeIndependent {
        clip: ClipId,
    },
    Rename {
        compound: CompoundId,
        name: String,
    },
    /// Завести в библиотеке графику из файла.
    AddDrawing {
        drawing: Box<Drawing>,
        length: Time,
    },
    /// Завести в библиотеке диаграмму по таблице.
    AddChart {
        name: String,
        spec: Box<ChartSpec>,
        length: Time,
    },
    /// Настроить диаграмму.
    EditChart {
        compound: CompoundId,
        spec: Box<ChartSpec>,
    },
    /// Привести графику к новому содержимому её файла.
    UpdateDrawing {
        compound: CompoundId,
        drawing: Box<Drawing>,
    },
    /// Обновлять ли графику вслед за файлом.
    FollowFile {
        compound: CompoundId,
        is_followed: bool,
    },
    /// Где у графики кончается появление и начинается уход. `None` — пусть подскажет содержимое.
    SetEnds {
        compound: CompoundId,
        ends: Option<EndLengths>,
    },
    /// Список видов графики.
    Look {
        compound: CompoundId,
        edit: LookEdit,
    },
    /// Поставить графику из шаблона или обновить её до нового издания.
    AcceptTemplate {
        /// Шаблон как отдельный проект. Его номера уже не пересекаются с номерами документа.
        parcel: Box<Project>,
        mark: TemplateMark,
        delivery: Delivery,
    },
    /// Запомнить, в какой шаблон графику сохранили.
    MarkTemplate {
        compound: CompoundId,
        mark: TemplateMark,
    },
    /// Убрать из проекта составной клип, который нигде не стоит.
    Remove {
        compound: CompoundId,
    },
}

pub(super) fn run(
    document: &mut Project,
    edit: CompoundEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Все правки многошаговые: отказ на полпути не должен оставить следа.
    let mut attempt = document.clone();
    let change = run_steps(&mut attempt, edit, knowledge)?;
    *document = attempt;
    Ok(change)
}

fn run_steps(
    document: &mut Project,
    edit: CompoundEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let or_unchanged = |outcome, change| match outcome {
        EditOutcome::Changed => change,
        EditOutcome::Unchanged => DocumentChange::Unchanged,
    };
    match edit {
        CompoundEdit::Fold {
            clips,
            links,
            center,
        } => {
            let folded = document
                .fold_into_compound(&clips, links, knowledge)
                .map_err(CommandError::Clip)?;
            if let (Some(pivot), Some(clip)) = (center, folded.clips.first())
                && document.is_graphic(folded.compound)
            {
                document
                    .set_clip_pivot(*clip, pivot, Time::ZERO, knowledge)
                    .map_err(CommandError::Clip)?;
            }
            Ok(DocumentChange::CompoundFolded {
                clips: folded.clips,
                picture: folded.picture,
            })
        }
        CompoundEdit::BreakApart { clips, links } => document
            .unfold_compounds(&clips, links, knowledge)
            .map(|unfolded| DocumentChange::CompoundBrokenApart {
                clips: unfolded.clips,
                lost: unfolded.lost,
            })
            .map_err(CommandError::Clip),
        CompoundEdit::MakeIndependent { clip } => document
            .make_compound_independent(clip)
            .map(|outcome| or_unchanged(outcome, DocumentChange::CompoundDetached))
            .map_err(CommandError::Clip),
        CompoundEdit::Rename { compound, name } => document
            .rename_compound(compound, &name)
            .map(|outcome| or_unchanged(outcome, DocumentChange::CompoundRenamed))
            .map_err(CommandError::Compound),
        CompoundEdit::AddDrawing { drawing, length } => document
            .add_drawing(*drawing, length)
            .map(|compound| DocumentChange::DrawingAdded { compound })
            .map_err(CommandError::Clip),
        CompoundEdit::AddChart { name, spec, length } => document
            .add_chart(&name, *spec, length, knowledge)
            .map(|compound| DocumentChange::ChartAdded { compound })
            .map_err(CommandError::Clip),
        CompoundEdit::AcceptTemplate {
            parcel,
            mark,
            delivery,
        } => document
            .accept_parcel(&parcel, mark, delivery, knowledge)
            .map(|clips| match delivery {
                Delivery::Place { .. } => DocumentChange::TemplatePlaced { clips },
                Delivery::Renew | Delivery::Swap { .. } => DocumentChange::TemplateUpdated,
            })
            .map_err(CommandError::Clip),
        CompoundEdit::MarkTemplate { compound, mark } => {
            if document.mark_template(compound, Some(mark)) {
                Ok(DocumentChange::TemplateMarked)
            } else {
                Ok(DocumentChange::Unchanged)
            }
        }
        CompoundEdit::EditChart { compound, spec } => {
            let known = document.compound(compound).and_then(|entry| entry.chart());
            let is_typing = known.is_some_and(|chart| chart.spec.is_retyped_as(&spec));
            let change = if is_typing {
                DocumentChange::ChartWordsTyped
            } else {
                DocumentChange::ChartChanged
            };
            document
                .edit_chart(compound, *spec, knowledge)
                .map(|outcome| or_unchanged(outcome, change))
                .map_err(CommandError::Clip)
        }
        CompoundEdit::UpdateDrawing { compound, drawing } => document
            .update_drawing(compound, *drawing, knowledge)
            .map(|update| DocumentChange::DrawingUpdated { compound, update })
            .map_err(CommandError::Clip),
        CompoundEdit::FollowFile {
            compound,
            is_followed,
        } => document
            .follow_drawing_file(compound, is_followed)
            .map(|outcome| or_unchanged(outcome, DocumentChange::DrawingFollowed))
            .map_err(CommandError::Clip),
        CompoundEdit::SetEnds { compound, ends } => document
            .set_graphic_ends(compound, ends)
            .map(|outcome| or_unchanged(outcome, DocumentChange::GraphicEndsChanged))
            .map_err(CommandError::Compound),
        CompoundEdit::Look { compound, edit } => {
            let is_new = matches!(edit, LookEdit::Add { .. });
            document
                .edit_looks(compound, edit)
                .map(|outcome| {
                    let entry = document.compound(compound);
                    let last = entry.and_then(|entry| entry.looks().last());
                    let change = match (is_new, last) {
                        (true, Some(look)) => DocumentChange::LookAdded { look: look.id() },
                        _ => DocumentChange::LooksChanged,
                    };
                    or_unchanged(outcome, change)
                })
                .map_err(CommandError::Clip)
        }
        CompoundEdit::Remove { compound } => document
            .remove_compound(compound)
            .map(|()| DocumentChange::CompoundRemoved { compound })
            .map_err(CommandError::Compound),
    }
}

/// Почему монтаж не открылся.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterError {
    /// Сначала надо закончить перетаскивание: его основа относится к открытому монтажу.
    GestureOpen,
    Compound(CompoundOpError),
}

impl EditorController {
    /// Открывает другой монтаж проекта. Это не правка: в историю она не попадает и файл
    /// изменённым не делает, но показ обязан обновиться, поэтому ревизия растёт.
    pub fn enter_sequence(&mut self, sequence: SequenceId) -> Result<DocumentRevision, EnterError> {
        if self.gesture_active() {
            return Err(EnterError::GestureOpen);
        }
        self.finish_typing();
        self.show_sequence(sequence).map_err(EnterError::Compound)?;
        Ok(self.revision())
    }

    /// Показывает монтаж в другом формате кадра: дальше место клипов правят в нём. `None` — основной кадр.
    pub fn wear_format(&mut self, format: Option<Id>) -> Result<DocumentRevision, EnterError> {
        if self.gesture_active() {
            return Err(EnterError::GestureOpen);
        }
        self.finish_typing();
        self.show_format(format);
        Ok(self.revision())
    }

    /// Открывает вид открытой графики: дальше правки ложатся в него. `None` — первый. Как и вход в монтаж,
    /// это не правка.
    pub fn wear_look(&mut self, look: Option<Id>) -> Result<DocumentRevision, EnterError> {
        if self.gesture_active() {
            return Err(EnterError::GestureOpen);
        }
        self.finish_typing();
        self.show_look(look);
        Ok(self.revision())
    }
}
