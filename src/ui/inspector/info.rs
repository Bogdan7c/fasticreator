//! Сведения о выделении: где клип стоит и из какого он файла. Менять здесь нечего.

use super::rows::{label_column, section_header};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::model::media::MediaSource;
use crate::model::physics::{MatterKind, Physics};
use crate::model::project::{Clip, ClipContent};
use crate::model::time::Time;
use crate::state::format_timecode;
use crate::widgets::control::Availability;
use egui::{Label, Ui};

pub(super) fn show(ui: &mut Ui, config: &AppConfig, selection: &InspectorSelection<'_>) {
    let document = selection.document();
    let timecode = |time: Time| format_timecode(time, document.settings().frame_rate());
    let mut clips: Vec<&Clip> = selection.clips().collect();
    // Видео и его звук — один предмет: место на монтаже показывает картинка.
    if let [first, second] = clips[..]
        && first.link().is_some()
        && first.link() == second.link()
    {
        let picture = if is_picture(first) { first } else { second };
        clips = vec![picture];
    }
    title(ui, config, "On the timeline");
    if let [clip] = clips[..] {
        row(ui, config, "Kind", kind_of(selection, clip));
        let track = document
            .tracks()
            .iter()
            .find(|track| track.clip(clip.id()).is_some())
            .map(|track| track.name())
            .filter(|name| !name.is_empty());
        if let Some(track) = track {
            row(ui, config, "Track", track);
        }
        row(ui, config, "Starts at", &timecode(clip.start()));
        row(ui, config, "Ends at", &timecode(clip.end()));
        row(ui, config, "Duration", &timecode(clip.duration()));
    } else {
        row(ui, config, "Clips", &clips.len().to_string());
        let start = clips.iter().map(|clip| clip.start()).min();
        let end = clips.iter().map(|clip| clip.end()).max();
        if let (Some(start), Some(end)) = (start, end) {
            row(ui, config, "From", &timecode(start));
            row(ui, config, "To", &timecode(end));
        }
    }
    let files = selection.source_files();
    if let [file] = files[..]
        && let Some(source) = document.media_source(file)
    {
        show_file(ui, config, source, &timecode(source.duration()));
    } else if files.len() > 1 {
        title(ui, config, "Files");
        for source in files.iter().filter_map(|file| document.media_source(*file)) {
            ui.add(Label::new(source.name()).truncate());
        }
    }
}

fn show_file(ui: &mut Ui, config: &AppConfig, source: &MediaSource, duration: &str) {
    title(ui, config, "File");
    row(ui, config, "Name", source.name());
    if let Some(path) = source.asset_path() {
        row(ui, config, "Location", path);
    }
    if let Some(size) = source.frame_size() {
        row(ui, config, "Frame size", &size.label());
    }
    if !source.is_still() {
        if let Some(rate) = source.frame_rate() {
            row(ui, config, "Frame rate", &format!("{} fps", rate.label()));
        }
        row(ui, config, "Duration", duration);
    }
    if source.frame_size().is_some() {
        row(ui, config, "Color profile", source.color().label());
    }
}

fn is_picture(clip: &Clip) -> bool {
    clip.accepts_effects_on(crate::model::effects::EffectTarget::Picture)
}

fn kind_of(selection: &InspectorSelection<'_>, clip: &Clip) -> &'static str {
    let source = clip
        .media_source()
        .and_then(|media| selection.document().media_source(media));
    match clip.content() {
        ClipContent::Text { .. } => "Title",
        ClipContent::Shape(shape) => shape.kind().label(),
        ClipContent::Simulation(_) => "Particles",
        ClipContent::Adjustment => "Effect layer",
        ClipContent::Group { .. } => "Group",
        ClipContent::Force => "Force",
        ClipContent::Matter => clip
            .physics()
            .and_then(Physics::matter)
            .map_or("Matter", MatterKind::label),
        ClipContent::Compound(_) => "Compound clip",
        ClipContent::Instrument(_) => "Instrument",
        ClipContent::Media(_) if !is_picture(clip) => "Sound",
        ClipContent::Media(_) if source.is_some_and(MediaSource::is_still) => "Image",
        ClipContent::Media(_) => "Video",
    }
}

fn title(ui: &mut Ui, config: &AppConfig, text: &str) {
    let _ = section_header(ui, config, text, None, Availability::enabled());
}

/// Длинное значение обрезается, а целиком видно под указателем.
fn row(ui: &mut Ui, config: &AppConfig, label: &str, value: &str) {
    ui.horizontal(|line| {
        label_column(line, label, config);
        line.add(Label::new(value).truncate().selectable(true))
            .on_hover_text(value);
    });
}
