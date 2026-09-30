//! Приёмка геометрии отрисованной карточки для виртуализированной сетки.

use super::*;
use crate::library::{CardKey, ImportQueue, resolve_card};
use crate::model::fixtures::{Fixture, FixtureId};
use eframe::egui::{Context, RawInput};

#[test]
fn rendered_grid_height_matches_the_virtualized_row_height() {
    let context = Context::default();
    let project = Fixture::load(FixtureId::Demo).into_project();
    let imports = ImportQueue::default();
    let source = &project.media_sources()[0];
    let entry = resolve_card(CardKey::Source(source.id()), &project, &imports, &[]).unwrap();
    let config = AppConfig::default();
    let width = 100.0;
    let mut output = context.run_ui(RawInput::default(), |ui| {
        // Между рядами нужен промежуток; внутри карточки он не должен прибавляться повторно.
        ui.spacing_mut().item_spacing.y = 10.0;
        let row = CardRow {
            entry,
            thumbnail: None,
            thumbnail_origin: None,
            has_media_source: true,
            waveform: None,
            media_unavailable: false,
            width,
            selected: false,
            retry_available: Availability::enabled(),
        };
        let rendered = ui.scope(|child| {
            grid_card(child, row, &config, &mut Vec::new());
        });
        assert!(
            (rendered.response.rect.height() - grid_row_height(width)).abs() < 1.0,
            "высота отрисованной карточки {} не совпала с расчётной {}",
            rendered.response.rect.height(),
            grid_row_height(width),
        );
    });
    // Headless-приёмка не отправляет атлас шрифтов на GPU, но закрывает его выдачу явно.
    output.textures_delta.clear();
}
