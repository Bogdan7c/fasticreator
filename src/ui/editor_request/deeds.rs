//! До каких имён языка доводят клавиши, кнопки и строки меню окна.
use super::{EditorActionRequest, RangeEdit};
use crate::{state::player::TransportAction, widgets::deed};

impl EditorActionRequest {
    /// Берёт из выделенного только то, что под курсором времени: тогда это сказано и на кнопке.
    pub const fn at_playhead(self) -> Option<&'static str> {
        match self {
            Self::SplitAtPlayhead | Self::TrimToPlayhead(_) | Self::FreezeFrame => {
                Some(deed::UNDER_PLAYHEAD)
            }
            _ => None,
        }
    }

    /// Имена языка, до которых действие доводит. Пусто — оно меняет только само окно: что выбрано, где стоит курсор, что открыто.
    pub const fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::NewProject => &["project.new"],
            Self::OpenProject => &["project.open"],
            // У нового проекта файла ещё нет: место для него спрашивают.
            Self::SaveProject => &["project.save", "project.save_as"],
            Self::SaveProjectAs => &["project.save_as"],
            Self::ImportMedia => &["media.import"],
            Self::ExportVideo => &["export.video"],
            // Убирают то, что выбрали последним, а выбрать можно что угодно.
            Self::DeleteSelection | Self::RippleDeleteSelection => &[
                "clip.delete",
                "transition.remove",
                "marker.delete",
                "key.delete",
                "mask.remove",
                "mask.edit_points",
                "pin.remove",
                "effect.remove",
                "copies.remove_zone",
                "particles.remove_force",
                "shape.set",
                "tracking.remove",
                "timeline.remove_ranges",
                "pattern.edit_notes",
                "media.remove",
                "graphic.remove",
                "table.remove",
            ],
            Self::CutSelection => &["clip.delete"],
            Self::SplitAtPlayhead | Self::SplitAllAtPlayhead => &["clip.split"],
            Self::TrimToPlayhead(_) => &["clip.trim_to"],
            Self::PlaceSource(_) => &["material.place"],
            Self::PasteAtPlayhead | Self::DuplicateSelection => &["clip.paste"],
            Self::PasteAttributes => &["clip.paste_attributes"],
            Self::PasteEffects => &["clip.paste_effects"],
            Self::LinkSelection => &["clip.link"],
            Self::DetachAudio => &["clip.unlink"],
            Self::ToggleClipsEnabled => &["clip.set_enabled"],
            Self::FreezeFrame => &["clip.freeze_frame"],
            Self::ReverseSelection => &["clip.set_reversed"],
            Self::RecordVoice => &["voice.record", "voice.stop", "voice.add_take"],
            Self::AddSpeedPoint => &["clip.set_speeds"],
            Self::NudgeFrames(_) => &["clip.move", "timeline.fine_trim"],
            Self::CompoundSelection => &["graphic.fold"],
            Self::BreakApartCompound => &["graphic.break_apart"],
            Self::GroupSelection => &["group.make"],
            Self::UngroupSelection => &["group.release"],
            Self::ToggleMaskBelow => &["clip.set_matte"],
            Self::MakeCompoundIndependent => &["graphic.make_independent"],
            Self::RelinkDrawing => &["drawing.refresh"],
            Self::SaveTemplate(_) => &["shelf.put", "template.mark"],
            Self::UpdateFromTemplate(_) => &["template.accept"],
            // Зеркало — это эффект: он встаёт на клип и снимается.
            Self::MirrorSelection => &["effect.add", "effect.remove"],
            Self::RotateSelection => &["clip.set_look", "key.set"],
            Self::AddMarker => &["marker.add"],
            Self::PreparePhysics => &["cache.prepare"],
            Self::KeepPhysics => &["physics.keep"],
            Self::ForgetKeptPhysics | Self::ForgetSharedPhysics => &["physics.forget"],
            Self::BringPhysics => &["physics.move"],
            Self::Range(RangeEdit::Render) => &["cache.prepare"],
            Self::TogglePlayback => TransportAction::TogglePlayback.leads_to(),
            Self::Shuttle(direction) => TransportAction::Shuttle(direction).leads_to(),
            Self::Range(RangeEdit::Play) => &["player.play"],
            // Курсор встаёт в начало проверяемого. Кадры для него закажет уже показ, и заказ этот не правка человека.
            Self::CheckOriginals => TransportAction::GoToStart.leads_to(),
            Self::GoToEdit(_)
            | Self::GoToStart
            | Self::GoToEnd
            | Self::StepFrames(_)
            | Self::Range(RangeEdit::GoToStart | RangeEdit::GoToEnd) => {
                TransportAction::GoToStart.leads_to()
            }
            Self::OpenSettings
            | Self::Quit
            | Self::Undo
            | Self::Redo
            | Self::SelectTool(_)
            | Self::CopySelection
            | Self::SelectAllClips
            | Self::SelectClipAtPlayhead
            | Self::ToggleSpeedLine
            | Self::OpenCompound
            | Self::OpenChartTable
            | Self::CloseCompound
            | Self::CropSelection
            // Отрезок — дело самого окна: у программ он стоит в каждой просьбе.
            | Self::Range(
                RangeEdit::SetStart
                | RangeEdit::SetEnd
                | RangeEdit::AroundClip
                | RangeEdit::Clear,
            )
            | Self::ZoomIn
            | Self::ZoomOut
            | Self::ZoomToFit => &[],
        }
    }
}
