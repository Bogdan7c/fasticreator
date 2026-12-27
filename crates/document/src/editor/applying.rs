//! Исполнение одной команды над документом в названном месте. Ревизии, истории и жестов здесь нет: их ведёт владелец документа.
use super::{command::EditorCommand, error::CommandError, outcome::DocumentChange};
use crate::model::{
    ids::ClipId,
    knowledge::Knowledge,
    project::{
        ClipOpError, ClipPace, Delivery, EditOutcome, FrameEdit, FrameFormat, InsertedClip,
        InsertedMedia, MaskEdit, Material, Place, Project, TableOutcome, TitleBehind,
        TrackingOutcome,
    },
};

/// Описание клипа, вставшего на свою или на новую дорожку.
fn placement_changes(placed: InsertedClip) -> impl Iterator<Item = DocumentChange> {
    let InsertedClip {
        clip,
        track,
        track_is_new,
    } = placed;
    track_is_new
        .then_some(DocumentChange::TrackInserted { track })
        .into_iter()
        .chain([DocumentChange::ClipInserted { track, clip }])
}

/// Перечисляет всё появившееся по порядку; основной клип последним — на нём останется
/// выделение.
fn media_placed(inserted: InsertedMedia) -> DocumentChange {
    let placed = inserted.sound.into_iter().chain([inserted.main]);
    DocumentChange::Group(placed.flat_map(placement_changes).collect())
}

/// То же и подстройка проекта под клип, если она была: отменяются они вместе.
fn first_media_placed(inserted: InsertedMedia, project_matched: bool) -> DocumentChange {
    let placed = media_placed(inserted);
    if project_matched {
        DocumentChange::Group(vec![placed, DocumentChange::ProjectMatchedToClip])
    } else {
        placed
    }
}

/// Выполняет многошаговую операцию над копией: отказ на полпути не трогает документ.
fn staged(
    document: &mut Project,
    operation: impl FnOnce(&mut Project) -> Result<DocumentChange, ClipOpError>,
) -> Result<DocumentChange, CommandError> {
    let mut attempt = document.clone();
    let change = operation(&mut attempt).map_err(CommandError::Clip)?;
    *document = attempt;
    Ok(change)
}

/// Выполняет команду в месте `place`. Номера новых объектов остаются в черновике документа, пока правку не подтвердят, а
/// отказ и пустая правка документ не трогают: иначе следующий кадр той же пробы назвал бы новый клип иначе.
///
/// Документ приходит и остаётся в начале: на место встаёт только сама правка.
pub(super) fn apply_one(
    document: &mut Project,
    place: Place,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let mut attempt = document.clone();
    attempt.stand_at(place).map_err(CommandError::PlaceGone)?;
    let change = apply_here(&mut attempt, command, knowledge)?;
    if !change.is_unchanged() {
        attempt.stand_back();
        attempt.rejoin(document);
        *document = attempt;
    }
    Ok(change)
}

/// Команда над документом, который уже стоит на своём месте.
fn apply_here(
    document: &mut Project,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let before = document.clone();
    let numbers = document.begin_numbering();
    // Списки видов и форматов правят в самом документе, а остальное — так, как это видит человек.
    let result = match command {
        // Новое издание шаблона приносит свои виды сразу все.
        EditorCommand::Compound(
            super::CompoundEdit::Look { .. }
            | super::CompoundEdit::MarkTemplate { .. }
            | super::CompoundEdit::AcceptTemplate {
                delivery: Delivery::Renew | Delivery::Swap { .. },
                ..
            },
        )
        | EditorCommand::Frames(_) => run_command(document, command, knowledge),
        // Таблица одна на все виды и форматы, поэтому диаграммы обновляются в основе.
        EditorCommand::EditTable(_)
        | EditorCommand::Compound(
            super::CompoundEdit::AddChart { .. } | super::CompoundEdit::EditChart { .. },
        ) => document.edit_base(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
        ),
        // Содержимое составных клипов живёт в основном кадре: собирают и разбирают их тоже в нём.
        EditorCommand::Compound(
            super::CompoundEdit::Fold { .. } | super::CompoundEdit::BreakApart { .. },
        ) => document.edit_seen(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
        ),
        command => document.edit_shown(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
            knowledge,
        ),
    };
    if matches!(&result, Ok(change) if !change.is_unchanged()) {
        // Правка внутри составного клипа могла изменить его длину: клипы, которые показывают его
        // в других монтажах, следуют за ним той же правкой.
        document.follow_compounds();
        document.rejoin(&before);
    } else {
        document.return_numbers(numbers);
    }
    result
}

fn edit_formats(document: &mut Project, edit: FrameEdit) -> Result<DocumentChange, CommandError> {
    let is_new = matches!(edit, FrameEdit::Add { .. });
    let outcome = document.edit_formats(edit).map_err(CommandError::Clip)?;
    let added = document.formats().iter().last().map(FrameFormat::id);
    Ok(match (outcome, added.filter(|_| is_new)) {
        (EditOutcome::Unchanged, _) => DocumentChange::Unchanged,
        (EditOutcome::Changed, Some(format)) => DocumentChange::FormatAdded { format },
        (EditOutcome::Changed, None) => DocumentChange::FormatsChanged,
    })
}

fn run_command(
    // Документ, к которому применяется команда: живой или временная копия группы.
    document: &mut Project,
    // Команда монтажа.
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Разбираем команду по видам: каждая описывает одно намерение.
    match command {
        // Группу применяем на копии документа: части не должны расходиться.
        EditorCommand::Group(parts) => apply_parts(document, parts, knowledge),
        EditorCommand::Frames(edit) => edit_formats(document, edit),
        EditorCommand::ConnectClip { spec } => document
            .connect_clip(spec)
            .map(media_placed)
            .map_err(CommandError::Clip),
        EditorCommand::AddEffectLayer {
            effect,
            range,
            place,
        } => staged(document, |document| {
            document
                .insert_effect_layer(effect, range, place)
                .map(media_placed)
        }),
        EditorCommand::Compound(edit) => super::compounds::run(document, edit, knowledge),
        EditorCommand::Family(edit) => super::family::run(document, edit, knowledge),
        EditorCommand::PlaceSource {
            material,
            edit,
            at,
            links,
        } => staged(document, |document| {
            let matched = match material {
                Material::Media(media) => document.match_first_clip(media),
                Material::Compound(_) => false,
            };
            document
                .place_material(material, edit, at, links, knowledge)
                .map(|inserted| first_media_placed(inserted, matched))
        }),
        EditorCommand::InsertMedia { spec, place } => staged(document, |document| {
            let matched = spec
                .picture_source()
                .is_some_and(|media| document.match_first_clip(media));
            document
                .insert_media(spec, place)
                .map(|inserted| first_media_placed(inserted, matched))
        }),
        // Добавление медиаисточника: идентификатор выдаёт владелец документа.
        EditorCommand::AddMediaSource { spec } => document
            .add_source(spec)
            .map(|media| DocumentChange::MediaSourceAdded { media })
            .map_err(CommandError::Model),
        // Удаление медиаисточника: политика решает судьбу используемого материала.
        EditorCommand::RemoveMediaSource { media, policy } => document
            .remove_media_source(media, policy)
            .map(|outcome| DocumentChange::MediaSourceRemoved {
                // Источник, который ушёл из документа.
                media: outcome.media,
                // Клипы, которые ушли вместе с ним.
                clips: outcome.clips,
            })
            .map_err(CommandError::Media),
        // Relink меняет ровно path source; документ проверяет существование и пустой ввод.
        EditorCommand::RelinkMediaSource { media, path } => document
            .relink_media_source(media, &path)
            .map(|outcome| edited(outcome, DocumentChange::MediaSourceRelinked { media }))
            .map_err(CommandError::Media),
        EditorCommand::SetSourceColor { sources, color } => document
            .set_source_color(&sources, color)
            .map(|outcome| edited(outcome, DocumentChange::SourceColorSet { sources }))
            .map_err(CommandError::Media),
        EditorCommand::DeleteClips { clips, gap, links } => staged(document, |document| {
            document
                .delete_clips(&clips, gap, links, knowledge)
                .map(|clips| DocumentChange::ClipsDeleted { clips })
        }),
        EditorCommand::SplitClips { clips, at, links } => staged(document, |document| {
            document
                .split_clips(&clips, at, links)
                .map(|rights| DocumentChange::ClipsSplit { rights })
        }),
        EditorCommand::TrimClipsTo {
            clips,
            edge,
            at,
            gap,
            links,
        } => staged(document, |document| {
            document
                .trim_clips_to(&clips, edge, at, gap, links)
                .map(|()| DocumentChange::ClipsRearranged)
        }),
        EditorCommand::CloseGap { track, at, links } => staged(document, |document| {
            document
                .close_gap(track, at, links)
                .map(|()| DocumentChange::ClipsRearranged)
        }),
        EditorCommand::SetClipsReversed {
            clips,
            reversed,
            links,
        } => staged(document, |document| {
            document
                .set_clips_reversed(&clips, reversed, links)
                .map(|outcome| edited(outcome, DocumentChange::ClipsReversed))
        }),
        EditorCommand::FreezeFrame {
            clip,
            at,
            duration,
            links,
        } => staged(document, |document| {
            document
                .freeze_frame(clip, at, duration, links)
                .map(|clip| DocumentChange::FrameFrozen { clip })
        }),
        EditorCommand::RemoveRanges {
            ranges,
            gap,
            spared,
        } => staged(document, |document| {
            document
                .remove_ranges(&ranges, gap, &spared, knowledge)
                .map(|clips| DocumentChange::ClipsDeleted { clips })
        }),
        EditorCommand::FixSpeech { media, fix, heard } => staged(document, |document| {
            document
                .fix_speech(media, fix, heard, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::SpeechFixed))
        }),
        EditorCommand::RestoreCuts { places, spared } => staged(document, |document| {
            document
                .restore_cuts(places, &spared, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::ClipsRearranged))
        }),
        EditorCommand::FineTrim { trim, by } => staged(document, |document| {
            document
                .fine_trim(&trim, by)
                .map(|outcome| edited(outcome, DocumentChange::ClipsRearranged))
        }),
        EditorCommand::SetClipsEnabled {
            clips,
            enabled,
            links,
        } => staged(document, |document| {
            document
                .set_clips_enabled(&clips, enabled, links)
                .map(|outcome| edited(outcome, DocumentChange::ClipsEnabledChanged))
        }),
        EditorCommand::SetClipFades { clip, fades } => document
            .set_clip_fades(clip, fades)
            .map(|outcome| edited(outcome, DocumentChange::ClipFadesChanged))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipMotion { clip, edit } => document
            .edit_clip_motion(clip, edit, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipMotionsChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEnds { clip, ends } => document
            .set_clip_ends(clip, ends)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipsBlur { clips, blur } => staged(document, |document| {
            document
                .set_clips_blur(&clips, blur)
                .map(|outcome| edited(outcome, DocumentChange::ClipMotionsChanged))
        }),
        EditorCommand::SetClipVoiceCare { clip, care } => document
            .set_clip_voice_care(clip, care)
            .map(|outcome| edited(outcome, DocumentChange::ClipVolumeChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipSteadiness { clip, steadiness } => document
            .set_clip_steadiness(clip, steadiness)
            .map(|outcome| edited(outcome, DocumentChange::TrackingChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipVolumeLine { clip, line } => document
            .set_clip_volume_line(clip, line)
            .map(|outcome| edited(outcome, DocumentChange::ClipVolumeChanged))
            .map_err(CommandError::Clip),
        EditorCommand::PasteClipAttributes { fragment, clips } => staged(document, |document| {
            document
                .paste_clip_attributes(&fragment, &clips)
                .map(|outcome| edited(outcome, DocumentChange::AttributesPasted))
        }),
        EditorCommand::PasteClipEffects { fragment, clips } => staged(document, |document| {
            document
                .paste_clip_effects(&fragment, &clips)
                .map(|outcome| edited(outcome, DocumentChange::AttributesPasted))
        }),
        // Вставка clipboard остаётся одной документной командой: Project выдаёт IDs и делает
        // проверку всех дорожек атомарно, поэтому history никогда не увидит половину вставки.
        EditorCommand::PasteClipFragment {
            fragment,
            at,
            links,
        } => document
            .paste_clip_fragment(&fragment, at, links)
            .map(|clips| DocumentChange::ClipsPasted { clips })
            .map_err(CommandError::Clip),
        EditorCommand::PlaceRows { clip, rows, links } => document
            .place_rows(clip, rows, links)
            .map(|clips| DocumentChange::ClipsPasted { clips })
            .map_err(CommandError::Clip),
        // Переезд клипа: описание называет клип и дорожку, на которой он оказался.
        EditorCommand::MoveClip {
            clip,
            to_track,
            start,
        } => document
            .move_clip(clip, to_track, start)
            .map(|outcome| edited(outcome, DocumentChange::ClipMoved { clip, to_track }))
            .map_err(CommandError::Clip),
        // Переезд на новую дорожку: дорожка и переезд — одна правка, поэтому и описание одно.
        EditorCommand::MoveToNewTrack(row) => {
            let clips: Vec<ClipId> = row.clips.iter().map(|(clip, _)| *clip).collect();
            document
                .move_clips_to_new_track(row)
                .map(|track| {
                    // Сначала дорожка, затем переезды: в этом порядке их показывает интерфейс.
                    let moved = clips.into_iter().map(|clip| DocumentChange::ClipMoved {
                        clip,
                        to_track: track,
                    });
                    let inserted = std::iter::once(DocumentChange::TrackInserted { track });
                    DocumentChange::Group(inserted.chain(moved).collect())
                })
                .map_err(CommandError::Clip)
        }
        EditorCommand::ClearSpot { spot, keep, links } => staged(document, |document| {
            document.clear_spot(spot, &keep, links, knowledge)?;
            Ok(DocumentChange::SpotCleared)
        }),
        // Обрезка края: описание называет клип и сдвинутый край.
        EditorCommand::TrimClip { clip, edge, at } => document
            .trim_clip(clip, edge, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipTrimmed { clip, edge }))
            .map_err(CommandError::Clip),
        // Правка свойств клипа: стиль приходит готовым значением.
        EditorCommand::SetClipStyle { clip, style } => document
            .set_clip_style(clip, style, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        // Ключ добавляется или обновляется в точной clip-local позиции.
        EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value,
        } => document
            .set_clip_keyframe(clip, parameter, at, value)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPathPoint {
            clip,
            at,
            place,
            bend,
        } => document
            .set_clip_path_point(clip, at, place, bend)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipPath { clip, edit } => document
            .edit_clip_path(clip, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPlaceAxes { clip, axes } => document
            .set_clip_place_axes(clip, axes)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPivot {
            clip,
            pivot,
            seen_at,
        } => document
            .set_clip_pivot(clip, pivot, seen_at, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::HoldClipInPlace { clip, by } => document
            .hold_in_place(clip, by)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        // Удаление адресует только выбранный ключ и сохраняет остальные дорожки.
        EditorCommand::DeleteClipKeyframe {
            clip,
            parameter,
            at,
        } => document
            .delete_clip_keyframe(clip, parameter, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        // Перенос не допускает дубликатов: ошибка приходит наверх без частичной правки.
        EditorCommand::MoveClipKeyframes { clip, keys, by } => document
            .move_clip_keyframes(clip, &keys, by)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::LeadClipKnob {
            clip,
            parameter,
            lead,
        } => {
            let is_formula = lead.as_ref().is_some_and(|lead| lead.formula().is_some());
            let outcome = document
                .lead_clip_knob(clip, parameter, lead.map(|lead| *lead))
                .map_err(CommandError::Clip)?;
            Ok(edited(
                outcome,
                if is_formula {
                    DocumentChange::FormulaTyped { clip }
                } else {
                    DocumentChange::ClipKeyframesChanged { clip }
                },
            ))
        }
        EditorCommand::RecordClipKnobs { clip, takes, care } => document
            .record_clip_knobs(clip, &takes, care)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::BakeClipLead { clip, parameter } => {
            let outcome = document
                .bake_clip_lead(clip, parameter)
                .map_err(CommandError::Clip)?;
            Ok(edited(
                outcome,
                DocumentChange::ClipKeyframesChanged { clip },
            ))
        }
        EditorCommand::RepeatClipKeyframes {
            clip,
            parameter,
            way,
        } => document
            .repeat_clip_keyframes(clip, parameter, way)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipKeyframeEasing {
            clip,
            parameter,
            at,
            easing,
        } => document
            .set_clip_keyframe_easing(clip, parameter, at, easing)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::StopClipAnimation {
            clip,
            parameter,
            value,
        } => document
            .stop_clip_animation(clip, parameter, value)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        // Правка скорости клипа.
        EditorCommand::SetClipSpeeds { paces, gap, links } => staged(document, |document| {
            let changed = |pace: &ClipPace| DocumentChange::ClipSpeedChanged { clip: pace.clip };
            let change = match paces.as_slice() {
                [only] => changed(only),
                several => DocumentChange::Group(several.iter().map(changed).collect()),
            };
            document
                .retime_clips(paces, gap, links)
                .map(|outcome| edited(outcome, change))
        }),
        EditorCommand::SetClipSpeedRendering { clip, rendering } => document
            .set_clip_speed_rendering(clip, rendering)
            .map(|outcome| edited(outcome, DocumentChange::ClipSpeedChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::PlaceCaptions { captions, dress } => staged(document, |document| {
            document
                .place_captions(captions, &dress, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::CaptionsPlaced))
        }),
        EditorCommand::EditCaptions { edits } => staged(document, |document| {
            document
                .edit_captions(&edits, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::CaptionsRestyled))
        }),
        EditorCommand::EditClipText { clip, edit } => {
            let change = if edit.changes_letters() {
                DocumentChange::ClipTextChanged { clip }
            } else {
                DocumentChange::ClipTextStyleChanged { clip }
            };
            document
                .edit_clip_text(clip, edit, knowledge)
                .map(|outcome| edited(outcome, change))
                .map_err(CommandError::Clip)
        }
        EditorCommand::FrameClipShape { clip, area, at } => document
            .frame_clip_shape(clip, area, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipShape { clip, edit } => document
            .edit_clip_shape(clip, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditPins { clip, edit } => super::pin_edit::run(document, clip, edit),
        EditorCommand::EditCopies { clip, edit } => {
            super::copies_edit::run(document, clip, edit, knowledge)
        }
        EditorCommand::EditPhysics { clip, edit } => {
            super::physics_edit::run(document, clip, edit, knowledge)
        }
        EditorCommand::EditParticles { clip, edit } => {
            super::particles_edit::run(document, clip, edit)
        }
        EditorCommand::EditOutsideList { compound, edit } => document
            .edit_outside_list(compound, edit)
            .map(|outcome| edited(outcome, DocumentChange::OutsideListChanged { compound }))
            .map_err(CommandError::Clip),
        EditorCommand::EditOutside { clip, edit } => {
            let change = if edit.changes_letters() {
                DocumentChange::ClipTextChanged { clip }
            } else {
                DocumentChange::ClipShapeChanged { clip }
            };
            document
                .edit_outside(clip, edit)
                .map(|outcome| edited(outcome, change))
                .map_err(CommandError::Clip)
        }
        EditorCommand::ResetPaint { clip } => document
            .reset_paint(clip)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RepaintClip { clip, colors } => document
            .repaint_clip(clip, &colors)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        // Новый instance получает ID у документа; UI не придумывает его из позиции строки.
        EditorCommand::AddClipEffect {
            clip,
            kind,
            placement,
        } => document
            .place_clip_effect(clip, kind, placement)
            .map(|_| DocumentChange::ClipEffectsChanged { clip })
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEffectEnabled {
            clip,
            effect,
            enabled,
        } => document
            .set_clip_effect_enabled(clip, effect, enabled)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RenameClipEffect { clip, effect, name } => document
            .rename_clip_effect(clip, effect, name)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEffectKind { clip, effect, kind } => document
            .set_clip_effect_kind(clip, effect, kind)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::ChangeEffectCode { clip, effect, code } => document
            .change_effect_code(clip, effect, &code)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::UpdateEffectEverywhere { code } => {
            let outcome = document.update_effect_everywhere(&code);
            Ok(edited(outcome, DocumentChange::EffectUpdated))
        }
        EditorCommand::RemoveClipEffect { clip, effect } => document
            .remove_clip_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::PutTitleBehind { clip, mask, text } => staged(document, |document| {
            let TitleBehind { title, object } =
                document.put_title_behind(clip, mask, &text, knowledge)?;
            // Титр последним: выделение останется на нём.
            let placed = object.into_iter().chain([title]);
            let changes = placed.flat_map(|(track, clip)| {
                [
                    DocumentChange::TrackInserted { track },
                    DocumentChange::ClipInserted { track, clip },
                ]
            });
            Ok(DocumentChange::Group(changes.collect()))
        }),
        EditorCommand::EditClipMask { clip, edit } => edit_mask(document, clip, edit, knowledge),
        EditorCommand::EditTracking(edit) => staged(document, |document| {
            document
                .edit_tracking(edit, knowledge)
                .map(|outcome| match outcome {
                    TrackingOutcome::Added(object) => DocumentChange::ObjectTracked { object },
                    TrackingOutcome::Edited(outcome) => {
                        edited(outcome, DocumentChange::TrackingChanged)
                    }
                })
        }),
        EditorCommand::EditTable(edit) => staged(document, |document| {
            document
                .edit_table(edit, knowledge)
                .map(|outcome| match outcome {
                    TableOutcome::Added(table) => DocumentChange::TableAdded { table },
                    TableOutcome::Edited(outcome) => edited(outcome, DocumentChange::TableChanged),
                })
        }),
        EditorCommand::MoveClipEffect {
            clip,
            effect,
            placement,
        } => document
            .move_clip_effect(clip, effect, placement)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::ShareClipEffect {
            clip,
            effect,
            target,
        } => document
            .share_clip_effect(clip, effect, target)
            .map(|outcome| edited(outcome, DocumentChange::EffectUpdated))
            .map_err(CommandError::Clip),
        EditorCommand::AddSharedEffect { clips, kind } => document
            .add_shared_effect(&clips, kind)
            .map(|_| DocumentChange::EffectUpdated)
            .map_err(CommandError::Clip),
        EditorCommand::DetachClipEffect { clip, effect } => document
            .detach_clip_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RemoveSharedEffect { clip, effect } => document
            .remove_shared_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::EffectUpdated))
            .map_err(CommandError::Clip),
        EditorCommand::AddEffectFolder { clip, content } => document
            .add_effect_folder(clip, content)
            .map(|_| DocumentChange::ClipEffectsChanged { clip })
            .map_err(CommandError::Clip),
        EditorCommand::EditEffectFolder { clip, folder, edit } => document
            .edit_effect_folder(clip, folder, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::AddTransition {
            joint,
            duration,
            kind,
        } => document
            .add_transition(joint, duration, kind)
            .map(|transition| DocumentChange::TransitionAdded { transition })
            .map_err(CommandError::Clip),
        EditorCommand::SetTransitionKind { transition, kind } => document
            .set_transition_kind(transition, kind)
            .map(|outcome| edited(outcome, DocumentChange::TransitionChanged { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::SetTransitionDuration {
            transition,
            duration,
        } => document
            .set_transition_duration(transition, duration)
            .map(|outcome| edited(outcome, DocumentChange::TransitionChanged { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::RemoveTransition { transition } => document
            .remove_transition(transition)
            .map(|outcome| edited(outcome, DocumentChange::TransitionRemoved { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::AddVoiceTake {
            source,
            place,
            older,
        } => {
            let mut attempt = document.clone();
            let media = attempt.add_source(source).map_err(CommandError::Model)?;
            let inserted = attempt
                .insert_voice_take(media, place, &older)
                .map_err(CommandError::Clip)?;
            *document = attempt;
            let added = DocumentChange::MediaSourceAdded { media };
            Ok(DocumentChange::Group(vec![added, media_placed(inserted)]))
        }
        EditorCommand::ChangeTrackEffects { track, change } => document
            .change_track_effects(track, change)
            .map(|outcome| edited(outcome, DocumentChange::TrackStateChanged { track }))
            .map_err(CommandError::Clip),
        // Правка состояния дорожки: видимость, блокировка или звук.
        EditorCommand::SetTrackState { track, state } => document
            .set_track_state(track, state)
            .map(|outcome| edited(outcome, DocumentChange::TrackStateChanged { track }))
            .map_err(CommandError::Clip),
        // Замена настроек проекта: настройки приходят уже проверенными.
        EditorCommand::SetProjectSettings { settings } => Ok(edited(
            // Настройки проверяются конструкторами `ProjectSettings`, а не здесь.
            document.set_settings(settings),
            // Подпись изменения: настройки проекта заменены.
            DocumentChange::SettingsChanged,
        )),
        // Новый маркер на линейке.
        EditorCommand::AddMarker { at } => document
            .add_marker(at)
            .map(|marker| DocumentChange::MarkerAdded { marker })
            .map_err(CommandError::Marker),
        // Сдвиг маркера по линейке.
        EditorCommand::MoveMarker { marker, at } => document
            .move_marker(marker, at)
            .map(|outcome| edited(outcome, DocumentChange::MarkerMoved { marker }))
            .map_err(CommandError::Marker),
        // Снятие маркера с линейки.
        EditorCommand::DeleteMarker { marker } => document
            .delete_marker(marker)
            .map(|removed| DocumentChange::MarkerDeleted {
                marker: removed.id(),
            })
            .map_err(CommandError::Marker),
        // Подпись маркера: строка нормализуется владельцем документа.
        EditorCommand::RenameMarker { marker, name } => document
            .rename_marker(marker, &name)
            .map(|outcome| edited(outcome, DocumentChange::MarkerRenamed { marker }))
            .map_err(CommandError::Marker),
        // Связь клипов: метку группы выдаёт владелец документа.
        EditorCommand::LinkClips { clips } => document
            .link_clips(&clips)
            .map(|(group, outcome)| edited(outcome, DocumentChange::ClipsLinked { group }))
            .map_err(CommandError::Clip),
        // Снятие связи: клипы становятся независимыми.
        EditorCommand::UnlinkClips { clips } => document
            .unlink_clips(&clips)
            .map(|outcome| {
                // Описание помнит, с каких клипов снята связь.
                edited(
                    outcome,
                    DocumentChange::ClipsUnlinked {
                        // Клипы в том порядке, в котором их просили отвязать.
                        clips: clips.clone(),
                    },
                )
            })
            .map_err(CommandError::Clip),
    }
}

// Применяем группу команд на копии документа: либо все части, либо ни одна.
fn apply_parts(
    // Документ, который меняется только при полном успехе группы.
    document: &mut Project,
    // Части группы в порядке применения.
    parts: Vec<EditorCommand>,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Копия документа отделяет попытку группы от настоящего документа.
    // Копия делается на явную групповую команду, а не на каждый кадр отрисовки.
    let mut staged = document.clone();
    // Пока клипы группы переезжают по одному, склейки расходятся и переходы пропадают;
    // правке одной геометрии их можно вернуть в конце.
    let transitions = parts
        .iter()
        .all(EditorCommand::only_moves_clips)
        .then(|| staged.remembered_transitions());
    // Собираем описания изменений частей в порядке команд.
    let mut changes = Vec::with_capacity(parts.len());
    // Применяем части по порядку к копии документа.
    for (part, command) in parts.into_iter().enumerate() {
        // Разбираем результат части, называя её номер при отказе.
        match apply_here(&mut staged, command, knowledge) {
            // Часть применилась: запоминаем её изменение.
            Ok(change) => changes.push(change),
            // Отказ любой части отменяет группу целиком: копия просто выбрасывается.
            Err(cause) => {
                return Err(CommandError::Group {
                    part,
                    cause: Box::new(cause),
                });
            }
        }
    }
    if let Some(transitions) = transitions {
        staged.revive_transitions(&transitions);
    }
    // Схлопываем изменения частей в одно описание.
    let change = DocumentChange::group(changes);
    // Копия становится документом только после успеха всех частей группы.
    if !change.is_unchanged() {
        // Переносим готовый результат в живой документ одним присваиванием.
        *document = staged;
    }
    // Возвращаем описание изменения группы.
    Ok(change)
}

fn edit_mask(
    document: &mut Project,
    clip: ClipId,
    edit: MaskEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let added_to = match edit {
        MaskEdit::Add { owner, .. } => Some(owner),
        _ => None,
    };
    let outcome = document
        .edit_clip_mask(clip, edit, knowledge)
        .map_err(CommandError::Clip)?;
    // Новая маска встаёт в конец списка своего владельца.
    let added = added_to
        .and_then(|owner| document.clip(clip)?.masks_of(owner)?.masks().last())
        .map(|mask| DocumentChange::MaskAdded {
            clip,
            mask: mask.id(),
        });
    let change = added.unwrap_or(DocumentChange::ClipMasksChanged { clip });
    Ok(edited(outcome, change))
}

// Превращаем итог правки в описание изменения: no-op остаётся no-op.
fn edited(
    // Итог правки значения из модели документа.
    outcome: EditOutcome,
    // Описание изменения, если значение действительно поменялось.
    change: DocumentChange,
) -> DocumentChange {
    // Разбираем два честных исхода правки.
    match outcome {
        // Значение изменилось: описываем изменение для интерфейса и истории.
        EditOutcome::Changed => change,
        // Значение уже было таким: документ остался прежним.
        EditOutcome::Unchanged => DocumentChange::Unchanged,
    }
}
