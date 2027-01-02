//! Контекстные меню дорожек: операции над клипом и над пустым местом.

use super::TimelineAction;
use super::clips::ClipsContext;
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::{Clip, ClipEdge, ClipMotion, LinkPolicy};
use crate::model::time::Time;
use crate::ui::editor_request::{EditorActionRequest, main_chord_of};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::menu::{menu_hint_row, menu_row};
use egui::{Response, Ui};
use protocol::ObjectId;
use std::iter;

/// Пункты собирают, только когда меню открыто: ради них обходят весь монтаж, а клипов на экране бывают тысячи.
pub(super) fn show(
    response: &Response,
    ctx: ClipsContext<'_>,
    (clip, selected): (&Clip, &[ClipId]),
    actions: &mut Vec<TimelineAction>,
) {
    // Меню открывают на одном клипе, а правит оно всё выделенное.
    let whom = selected.iter().map(|own| ObjectId::Clip(own.value()));
    response.context_menu(|menu| {
        deed::about(menu, whom, |menu| {
            rows(menu, ctx, (clip, selected), actions)
        })
    });
}

fn rows(
    menu: &mut Ui,
    ctx: ClipsContext<'_>,
    (clip, selected): (&Clip, &[ClipId]),
    actions: &mut Vec<TimelineAction>,
) {
    use EditorActionRequest as Do;
    let link = if ctx.document.has_link(clip.id()) {
        Some(("Detach audio", Do::DetachAudio))
    } else {
        // Связать можно не всякие клипы, и обещать то, в чём документ откажет, незачем.
        let is_possible = ctx.document.check_link(selected).is_ok();
        is_possible.then_some(("Link clips", Do::LinkSelection))
    };
    let presence = if clip.enabled() {
        "Disable clip"
    } else {
        "Enable clip"
    };
    let direction = if clip.motion() == ClipMotion::Reverse {
        "Play forward"
    } else {
        "Play backward"
    };
    let compound: &[(&str, EditorActionRequest)] = if clip.compound().is_some() {
        &[
            ("Open compound clip", Do::OpenCompound),
            ("Make independent", Do::MakeCompoundIndependent),
            ("Break apart", Do::BreakApartCompound),
            ("New compound clip", Do::CompoundSelection),
        ]
    } else {
        &[("New compound clip", Do::CompoundSelection)]
    };
    let family: &[(&str, EditorActionRequest)] = if clip.is_group() {
        &[
            ("Group", Do::GroupSelection),
            ("Ungroup", Do::UngroupSelection),
        ]
    } else {
        &[("Group", Do::GroupSelection)]
    };
    let mask: &[(&str, EditorActionRequest)] = if !ctx.document.cut_by(clip.id()).is_empty() {
        &[("Stop masking the clip below", Do::ToggleMaskBelow)]
    } else if ctx.document.clip_under(clip.id()).is_some() {
        &[("Mask the clip below", Do::ToggleMaskBelow)]
    } else {
        &[]
    };
    let switches = iter::once((presence, Do::ToggleClipsEnabled)).chain(link);
    let switches: Vec<_> = switches.collect();
    let groups: [&[(&str, EditorActionRequest)]; 8] = [
        &[
            ("Split at playhead", Do::SplitAtPlayhead),
            (
                "Trim start to playhead",
                Do::TrimToPlayhead(ClipEdge::Start),
            ),
            ("Trim end to playhead", Do::TrimToPlayhead(ClipEdge::End)),
        ],
        &[
            ("Cut", Do::CutSelection),
            ("Copy", Do::CopySelection),
            ("Duplicate", Do::DuplicateSelection),
            ("Paste attributes", Do::PasteAttributes),
            ("Paste effects", Do::PasteEffects),
        ],
        &[
            (direction, Do::ReverseSelection),
            ("Freeze frame", Do::FreezeFrame),
            ("Speed line", Do::ToggleSpeedLine),
        ],
        &switches,
        family,
        mask,
        compound,
        &[
            ("Delete", Do::DeleteSelection),
            ("Delete and close gap", Do::RippleDeleteSelection),
        ],
    ];
    let groups = groups.into_iter().filter(|group| !group.is_empty());
    for (index, group) in groups.enumerate() {
        if index > 0 {
            menu.separator();
        }
        for item in group {
            request_row(menu, ctx, *item, actions);
        }
    }
}

/// Точка, на которой открыли меню пустого места: указатель с тех пор уехал к пунктам.
#[derive(Debug, Clone, Copy)]
struct ClickedGap {
    track: TrackId,
    at: Time,
}

/// Меню пустого места дорожек: сомкнуть дыру под указателем, вставить скопированное.
pub(super) fn show_background(
    response: &Response,
    ctx: ClipsContext<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let memory = response.id.with("clicked_gap");
    if response.secondary_clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let at = ctx.frame.time_at_screen_x(ctx.view, pointer.x);
        let gap = ctx
            .rows
            .index_at(pointer.y)
            .and_then(|index| ctx.document.tracks().get(index))
            .map(|track| track.id())
            .filter(|track| ctx.document.gap_at(*track, at).is_some())
            .map(|track| ClickedGap { track, at });
        response
            .ctx
            .data_mut(|data| data.insert_temp::<Option<ClickedGap>>(memory, gap));
    }
    let gap = response
        .ctx
        .data(|data| data.get_temp::<Option<ClickedGap>>(memory))
        .flatten();
    response.context_menu(|menu| {
        if let Some(ClickedGap { track, at }) = gap {
            if menu_row(menu, "Close gap", ctx.config)
                .leads_to(&["track.close_gap"])
                .clicked()
            {
                let links = LinkPolicy::of(ctx.modes.linked);
                let command = EditorCommand::CloseGap { track, at, links };
                actions.push(EditorAction::Command(command).into());
                menu.close();
            }
            menu.separator();
        }
        request_row(
            menu,
            ctx,
            ("Paste at playhead", EditorActionRequest::PasteAtPlayhead),
            actions,
        );
        request_row(
            menu,
            ctx,
            ("Select all", EditorActionRequest::SelectAllClips),
            actions,
        );
    });
}

fn request_row(
    menu: &mut Ui,
    ctx: ClipsContext<'_>,
    row: (&str, EditorActionRequest),
    actions: &mut Vec<TimelineAction>,
) {
    editor_row(menu, ctx.config, row, actions);
}

/// Строка меню с запросом монтажа и его клавишами.
pub(super) fn editor_row(
    menu: &mut Ui,
    config: &AppConfig,
    (label, request): (&str, EditorActionRequest),
    actions: &mut Vec<TimelineAction>,
) {
    let hint = main_chord_of(request).unwrap_or_default();
    if menu_hint_row(menu, label, &hint, config)
        .leads_to(request.leads_to())
        .about(request.at_playhead())
        .clicked()
    {
        actions.push(TimelineAction::Editor(request));
        menu.close();
    }
}
