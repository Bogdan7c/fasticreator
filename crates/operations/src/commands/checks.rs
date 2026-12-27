//! То, чего окно прислать не может, а клиент со стороны — может: чужая ручка, ячейка за краем таблицы, отрезки вперемешку.
//!
//! Документ на такое либо молчит, либо отвечает не о том: для окна разницы нет. Правил самих правок здесь нет.
use crate::{fault::Fault, reasons, wire::knobs::check_values};
use document::{
    editor::{CopiesEdit, EditorCommand as Command, ParticlesEdit, PhysicsEdit, PinEdit},
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        physics::{PhysicsKnob, PhysicsRole},
        project::{CellEdit, Clip, Project, TableEdit},
        repaint::Repaint,
        shape::ShapeEdit,
        time::TimeRange,
    },
};
use effect_catalog::KnobValues;
use property::KnobValue;
use protocol::RefusalCode;
use sheets::Sheet;

pub(super) fn check(command: &Command, project: &Project) -> Result<(), Fault> {
    match command {
        Command::RemoveRanges { ranges, .. } => check_order(ranges),
        Command::EditTable(TableEdit::Cells { table, edit }) => {
            let table = project.tables().get(*table);
            table.map_or(Ok(()), |table| check_cell(table.sheet(), edit))
        }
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
