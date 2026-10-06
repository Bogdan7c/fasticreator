//! Заливка получает только owned plan. Это simulation, а не исполнение compositor.
use crate::{
    media::{
        FrameImage, PreviewComposition, PreviewContent, PreviewLayer, PreviewSource,
        PreviewTransform,
    },
    model::{media::MediaKind, project::ClipContent, time::Time},
    playback::{plan::PlaybackPlan, time::ProjectTime},
};
use player_core::{PlayerError, PlayerErrorKind};
pub(super) fn error(message: impl std::fmt::Debug) -> PlayerError {
    PlayerError::new(
        PlayerErrorKind::RuntimeError,
        format!("Simulated playback: {message:?}"),
    )
}
pub(super) fn frame(plan: &PlaybackPlan, at: ProjectTime) -> Result<FrameImage, PlayerError> {
    let mut layers = Vec::new();
    for instance in plan.active_visual_at(at.time()) {
        let clip = instance.clip();
        let style = instance.evaluated_style();
        let content = match clip.content() {
            ClipContent::Media(media) => {
                let source = plan
                    .sources()
                    .iter()
                    .find(|s| s.content_key().media() == *media)
                    .ok_or_else(|| error("absent source"))?;
                PreviewContent::Media(PreviewSource::new(
                    *media,
                    source.name().to_owned(),
                    source
                        .resolved()
                        .asset_path()
                        .map(|p| p.as_str().to_owned()),
                    MediaKind::Video,
                ))
            }
            ClipContent::Text { text } => PreviewContent::Text(text.clone()),
        };
        layers.push(PreviewLayer::new(
            clip.id(),
            content,
            clip.time_mapping().source_at(at).map_err(error)?.time(),
            PreviewTransform {
                scale: style.scale,
                pos_x: style.pos_x,
                pos_y: style.pos_y,
                rotation: style.rotation,
                opacity: style.opacity,
                uniform_scale: style.uniform_scale,
                blend: style.blend,
            },
        ));
    }
    let composition = PreviewComposition::new(layers);
    let settings = plan.settings();
    let size = settings.preview_quality().frame_size(settings.frame_size());
    crate::media::mock::simulated_frame(
        at.time(),
        size,
        crate::media::mock::composition_marker(Some(&composition)),
    )
    .map_err(error)
}
/// Source PTS синтетического CFR потока, не requested position.
pub(super) fn coverage(plan: &PlaybackPlan, at: Time) -> Result<(Time, Time), PlayerError> {
    let step = plan.settings().frame_rate().frame_duration().ticks();
    let start = at
        .ticks()
        .div_euclid(step)
        .checked_mul(step)
        .ok_or_else(|| error("PTS overflow"))?;
    let end = start
        .checked_add(step)
        .ok_or_else(|| error("coverage overflow"))?;
    Ok((Time::from_ticks(start), Time::from_ticks(end)))
}
