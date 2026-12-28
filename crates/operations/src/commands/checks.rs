//! То, чего окно прислать не может, а клиент со стороны — может: чужая ручка, ячейка за краем таблицы, отрезки вперемешку.
//!
//! Документ на такое либо молчит, либо отвечает не о том: для окна разницы нет. Правил самих правок здесь нет.
mod music;

use crate::{
    fault::Fault,
    reasons,
    refusals::{before_start, empty_range},
    wire::knobs::check_values,
};
use document::{
    editor::{
        CompoundEdit, CopiesEdit, EditorCommand as Command, ParticlesEdit, PhysicsEdit, PinEdit,
    },
    model::{
        clip_style::StyleEdit,
        drawing::Drawing,
        ids::ClipId,
        keyframe::{ClipKeyframes, KeyframeParameter, StyleParameter},
        mask::MaskVector,
        outside::{FaceKnob, OutsideValue},
        physics::{PhysicsKnob, PhysicsRole},
        project::{
            CaptionEdit, CellEdit, Clip, OutsideEdit, PathEdit, PerformanceEdit, Project, TableEdit,
        },
        repaint::Repaint,
        shape::ShapeEdit,
        time::{Time, TimeRange},
    },
};
use effect_catalog::KnobValues;
use property::{Id, KnobKind, KnobValue};
use protocol::RefusalCode;
use sheets::Sheet;

pub(super) fn check(command: &Command, project: &Project) -> Result<(), Fault> {
    match command {
        Command::RemoveRanges { ranges, .. } => check_order(ranges),
        Command::FreezeFrame { duration, .. } => check_length(*duration, "duration"),
        Command::Compound(CompoundEdit::AddChart { length, .. }) => check_length(*length, "length"),
        Command::Compound(CompoundEdit::AddDrawing { length, drawing }) => {
            check_length(*length, "length")?;
            check_parts(drawing)
        }
        Command::Compound(CompoundEdit::UpdateDrawing { drawing, .. }) => check_parts(drawing),
        Command::EditOutside { clip, edit } => {
            let put = match edit {
                OutsideEdit::Put(values) => values.as_slice(),
                OutsideEdit::Reset(_) | OutsideEdit::ResetAll => &[],
            };
            let checked = check_outside(project.clip(*clip), put);
            checked.map_err(|fault| fault.inside("values"))
        }
        Command::PlaceRows { clip, rows, .. } => {
            let clip = project.clip(*clip);
            let mut rows = rows.iter().enumerate();
            rows.try_for_each(|(index, row)| {
                let checked = check_outside(clip, row);
                checked.map_err(|fault| fault.at_item(index).inside("rows"))
            })
        }
        Command::EditClipStyle { clip, edits } => {
            let mut edits = edits.iter().rev();
            let is_apart = edits.find_map(|edit| match edit {
                StyleEdit::SeparateAxes(is_apart) => Some(*is_apart),
                _ => None,
            });
            is_apart.map_or(Ok(()), |is_apart| check_axes(project.clip(*clip), is_apart))
        }
        Command::SetClipStyle { clip, style } => {
            check_axes(project.clip(*clip), style.separate_axes)
        }
        Command::EditPhysics {
            edit: PhysicsEdit::TurnIntoKeys { from, .. },
            ..
        } if *from < Time::ZERO => Err(before_start().inside("from")),
        Command::EditCaptions { edits } => check_samples(edits, project),
        Command::EditClipPath {
            clip,
            edit: PathEdit::Shift { by },
        } => check_shift(project.clip(*clip), *by),
        Command::EditTable(TableEdit::Cells { table, edit }) => {
            let table = project.tables().get(*table);
            table.map_or(Ok(()), |table| check_cell(table.sheet(), edit))
        }
        Command::PlaceInstrument(new) => music::check_new(new),
        Command::EditInstrument { instrument, edit } => {
            let known = project.instruments().get(*instrument);
            music::check_instrument(known.map(|own| &**own), edit)
        }
        Command::EditPattern { pattern, edit } => {
            let known = project.patterns().get(*pattern);
            music::check_pattern(known.map(|own| &**own), edit)
        }
        Command::EditPerformance {
            edit: PerformanceEdit::PlayHits(hits),
            ..
        } => music::check_answer(hits),
        _ => check_knobs(command, project),
    }
}

fn check_order(ranges: &[TimeRange]) -> Result<(), Fault> {
    let mut pairs = ranges.windows(2);
    match pairs.position(|pair| pair[0].end() > pair[1].start()) {
        Some(index) => {
            let fault = Fault::new(reasons::RANGES_OUT_OF_ORDER);
            Err(fault.at_item(index + 1).inside("ranges"))
        }
        None => Ok(()),
    }
}

/// Движения образца получают все субтитры: у клипа другого вида они бывают такие, каких титр не умеет.
fn check_samples(edits: &[CaptionEdit], project: &Project) -> Result<(), Fault> {
    let is_wrong = |edit: &CaptionEdit| match edit {
        CaptionEdit::Motion { sample, .. } => {
            let sample = project.clip(*sample);
            sample.is_some_and(|sample| !sample.is_caption())
        }
        CaptionEdit::Text(_) | CaptionEdit::Style(_) => false,
    };
    match edits.iter().position(is_wrong) {
        Some(index) => {
            let wrong = Fault::with_code(RefusalCode::NotAllowedHere, reasons::CLIP_NOT_CAPTION);
            let wrong = wrong.inside("sample").inside("motion");
            Err(wrong.at_item(index).inside("edits"))
        }
        None => Ok(()),
    }
}

/// Ключи места уже решают, живут ли его оси порознь. Наоборот файл не запомнит: разводит и сводит их вместе с ключами
/// `clip.set_place_axes`.
fn check_axes(clip: Option<&Clip>, is_apart: bool) -> Result<(), Fault> {
    let is_decided = clip.map(Clip::keyframes).is_some_and(|keys| {
        if is_apart {
            keys.path().is_animated()
        } else {
            has_axis_keys(keys)
        }
    });
    if is_decided {
        let elsewhere = Fault::new(reasons::FIELD_NOT_HERE);
        return Err(elsewhere.inside("separate_axes").inside("look"));
    }
    Ok(())
}

pub(super) fn has_axis_keys(keys: &ClipKeyframes) -> bool {
    let mut axes = StyleParameter::PLACE.iter();
    axes.any(|axis| keys.track(*axis).is_some())
}

/// Документ ответил бы, что нет графики или что момент вне таймлайна.
fn check_length(length: Time, field: &str) -> Result<(), Fault> {
    if length > Time::ZERO {
        Ok(())
    } else {
        Err(empty_range().inside(field))
    }
}

/// Рисунок без единой детали документ назвал бы пропавшим клипом.
fn check_parts(drawing: &Drawing) -> Result<(), Fault> {
    if drawing.parts.is_empty() {
        let empty = Fault::new(reasons::VALUE_WRONG_LENGTH).with("least", 1);
        return Err(empty.inside("parts").inside("drawing"));
    }
    Ok(())
}

/// Документ сказал бы, что ручки снаружи нет, но не сказал бы какой, а чужое ручке значение молча пропустил бы.
fn check_outside(clip: Option<&Clip>, values: &[(Id, OutsideValue)]) -> Result<(), Fault> {
    let Some(outside) = clip.and_then(Clip::outside) else {
        return Ok(());
    };
    for (id, value) in values {
        let known = outside.face().iter().find(|knob| knob.id == *id);
        let fault = match known {
            None => Fault::with_code(RefusalCode::NotFound, reasons::OUTSIDE_KNOB_NOT_FOUND),
            Some(known) if !suits(known, value) => Fault::new(reasons::KNOB_VALUE_WRONG),
            Some(_) => continue,
        };
        return Err(fault.inside(id.as_str()));
    }
    Ok(())
}

fn suits(knob: &FaceKnob, value: &OutsideValue) -> bool {
    match (&knob.home, value) {
        (OutsideValue::Words(_), OutsideValue::Words(_))
        | (OutsideValue::Picture(_), OutsideValue::Picture(_)) => true,
        (OutsideValue::Knob(_), OutsideValue::Knob(value)) => {
            let known = knob.knob.as_ref();
            known.is_some_and(|knob| knob.accepted(value).is_some())
        }
        _ => false,
    }
}

/// Дальше предела места путь не увести: файл прижал бы его точки к краю, и форма стала бы другой.
fn check_shift(clip: Option<&Clip>, by: MaskVector) -> Result<(), Fault> {
    let Some((clip, knob)) = clip.zip(KeyframeParameter::Position.knob()) else {
        return Ok(());
    };
    let mut keys = clip.keyframes().path().track().keys().iter();
    let is_kept = keys.all(|key| {
        let moved = KnobValue::from(key.value.place().plus(by));
        knob.accepted(&moved).as_ref() == Some(&moved)
    });
    if is_kept {
        return Ok(());
    }
    let far = Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
    let limits = match knob.kind() {
        KnobKind::Vector(vector) => Some(vector.limits()),
        _ => None,
    };
    let far = match limits {
        Some(limits) => far.with("least", limits.least).with("most", limits.most),
        None => far,
    };
    Err(far.inside("by"))
}

/// Документ отказал бы так, будто таблица полна.
fn check_cell(sheet: &Sheet, edit: &CellEdit) -> Result<(), Fault> {
    let (row, column) = match edit {
        CellEdit::Write { row, column, .. } => (Some(row), Some(column)),
        CellEdit::RemoveRow(row) => (Some(row), None),
        CellEdit::RenameColumn { column, .. } | CellEdit::RemoveColumn(column) => {
            (None, Some(column))
        }
        // Вставка сама добавляет строки и колонки, которых не хватает.
        CellEdit::Replace(_)
        | CellEdit::Paste { .. }
        | CellEdit::InsertRow(_)
        | CellEdit::AddColumn(_) => (None, None),
    };
    let absent = |field: &str, count: usize| {
        let fault = Fault::with_code(RefusalCode::NotFound, reasons::TABLE_CELL_NOT_FOUND);
        Err(fault.with("count", count).inside(field))
    };
    let (rows, columns) = (sheet.rows().len(), sheet.columns().len());
    if row.is_some_and(|row| *row >= rows) {
        return absent("row", rows);
    }
    if column.is_some_and(|column| *column >= columns) {
        return absent("column", columns);
    }
    Ok(())
}

fn check_knobs(command: &Command, project: &Project) -> Result<(), Fault> {
    // Нет самого клипа — об этом скажет документ.
    let known = |clip: &ClipId| project.clip(*clip);
    match command {
        Command::EditPins {
            clip,
            edit: PinEdit::Values(values),
        } => match known(clip).and_then(Clip::pins) {
            Some(pins) => check_values(values, |id| pins.knob(id)),
            None => Ok(()),
        },
        Command::EditCopies {
            clip,
            edit: CopiesEdit::Values(values),
        } => match known(clip).and_then(Clip::copies) {
            Some(copies) => check_values(values, |id| copies.knob(id)),
            None => Ok(()),
        },
        Command::EditParticles {
            clip,
            edit: ParticlesEdit::Values(values),
        } => match known(clip).and_then(Clip::simulation) {
            Some(particles) => check_values(values, |id| particles.knob(id)),
            None => Ok(()),
        },
        Command::EditClipShape {
            clip,
            edit: ShapeEdit::Values(values),
        } => match known(clip).and_then(Clip::shape) {
            Some(shape) => check_values(values, |id| shape.knob(id)),
            None => Ok(()),
        },
        Command::EditPhysics {
            clip,
            edit: PhysicsEdit::Values(values),
        } => {
            check_values(values, PhysicsKnob::described)?;
            check_role(known(clip), values)
        }
        Command::SetClipEffectKnobs {
            clip,
            effect,
            values,
        } => match known(clip).and_then(|clip| clip.effects().instance(*effect)) {
            Some(effect) => check_values(values, |id| effect.knob(id)),
            None => Ok(()),
        },
        Command::RepaintClip { colors, .. } => {
            let checked = check_values(colors, Repaint::knob);
            checked.map_err(|fault| fault.renamed("values", "colors"))
        }
        Command::SetClipKeyframe {
            clip,
            parameter,
            value,
            ..
        }
        | Command::StopClipAnimation {
            clip,
            parameter,
            value,
        } => known(clip).map_or(Ok(()), |clip| check_value(clip, *parameter, value)),
        _ => Ok(()),
    }
}

/// Титр ветром не становится, а фотография — верёвкой. Документ откажет и сам, но так, будто ручки нет.
fn check_role(clip: Option<&Clip>, values: &KnobValues) -> Result<(), Fault> {
    let acts = PhysicsKnob::Acts.id();
    let Some((clip, KnobValue::Choice(role))) = clip.zip(values.get(&acts)) else {
        return Ok(());
    };
    if clip.physics().is_none() || clip.suits(PhysicsRole::named(role.as_str())) {
        return Ok(());
    }
    let unfit = Fault::with_code(RefusalCode::NotAllowedHere, reasons::PHYSICS_REJECTED);
    Err(unfit.inside(acts.as_str()).inside("values"))
}

/// Значение ключа обязано быть того вида, какой у ручки.
fn check_value(clip: &Clip, parameter: KeyframeParameter, value: &KnobValue) -> Result<(), Fault> {
    // Ручки, которой у клипа нет, не найдёт и документ.
    let Some(knob) = clip.knob_of(parameter) else {
        return Ok(());
    };
    match knob.accepted(value) {
        Some(_) => Ok(()),
        None => Err(Fault::new(reasons::KNOB_VALUE_WRONG).inside("value")),
    }
}
