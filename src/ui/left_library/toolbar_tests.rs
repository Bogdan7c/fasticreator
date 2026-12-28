//! Строка действий в узкой панели: кнопки не налезают друг на друга.

use super::*;
use crate::model::fixtures::{Fixture, FixtureId};
use egui::{Context, Pos2, RawInput, Rect};

/// Визуальных результатов у теста нет: строка действий от них не зависит.
struct NoVisuals;

impl LibraryVisuals for NoVisuals {
    fn visual_for(&self, _content: PictureKey) -> LibraryVisual<'_> {
        LibraryVisual {
            thumbnail: None,
            waveform: None,
            unavailable: false,
        }
    }
}

/// Рисуем библиотеку заданной ширины и отдаём прямоугольники подписей строки действий.
fn toolbar_labels(width: f32) -> Vec<(String, Rect)> {
    let context = Context::default();
    let config = AppConfig::default();
    crate::theme::fonts::install(&context);
    let project = Fixture::load(FixtureId::Demo).into_project();
    let imports = ImportQueue::default();
    let mut state = UiState::default();
    let mut labels = Vec::new();
    // Первый кадр нужен шрифтам, во втором размеры уже окончательные.
    for _ in 0..2 {
        let mut output = context.run_ui(RawInput::default(), |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                let inputs = LibraryInputs {
                    imports: &imports,
                    unresolved: &[],
                    analysis: Availability::enabled(),
                    media: &NoVisuals,
                };
                show(ui, &mut state, &config, &project, inputs);
            });
        });
        output.textures_delta.clear();
        labels = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    text.galley.rect.translate(text.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect();
    }
    let wanted = [notices::LIBRARY_IMPORT_LABEL, "All", "Added"];
    labels.retain(|(label, _)| wanted.contains(&label.as_str()));
    assert_eq!(labels.len(), wanted.len(), "подписи строки: {labels:?}");
    labels
}

#[test]
fn a_narrow_library_keeps_the_import_button_clear_of_the_list_settings() {
    let narrowest = AppConfig::default().layout.min_library_width;
    for width in [narrowest, 200.0, 220.0, 320.0] {
        let labels = toolbar_labels(width);
        for (index, (label, rect)) in labels.iter().enumerate() {
            assert!(rect.right() <= width, "{label} уехала за край при {width}");
            for (other, other_rect) in &labels[index + 1..] {
                assert!(
                    !rect.intersects(*other_rect),
                    "{label} налезает на {other} при ширине {width}: {rect:?} {other_rect:?}"
                );
            }
        }
    }
}
