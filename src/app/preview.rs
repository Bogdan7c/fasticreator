//! Поток preview: строит снимок документа, ведёт последний запрос и применяет только свежий кадр.
//!
//! Этот модуль — граница между `Project` и `media`: provider получает immutable composition,
//! но не получает документ, selection или текстуру egui.

// Импортируем владельца приложения, чтобы действия UI могли остаться вне layout-модуля.
use super::EditorApp;
// Импортируем действие документа: настройки preview сохраняются историей как обычная команда.
use crate::editor::{EditorAction, EditorCommand};
#[cfg(test)]
use crate::media::{
    PreviewComposition, PreviewContent, PreviewLayer, PreviewSource, PreviewTransform,
};
// Импортируем содержимое клипа, проект и вид дорожки для разрешения композиции.
#[cfg(test)]
use crate::model::project::{ClipContent, Project, TrackKind};
// Импортируем вид потока: аудио не участвует в изображении preview.
#[cfg(test)]
use crate::model::media::MediaKind;
// Импортируем точное время документа.
#[cfg(test)]
use crate::model::time::Time;
// Импортируем состояние единственного транспорта и его намерения.
use crate::state::player::TransportAction;
// Импортируем действия UI-preview.
use crate::ui::preview::PreviewAction;
// Импортируем отдельный текст отказа транспорта: он не меняет статус кадра preview.

// Разрешаем immutable composition проекта для одного точного момента времени.
#[cfg(test)]
fn preview_composition(document: &Project, at: Time) -> Result<PreviewComposition, ()> {
    // Список растёт только по числу активных визуальных клипов.
    let mut layers = Vec::new();
    // Project хранит tracks сверху вниз, поэтому compositor получает их снизу вверх.
    for track in document.tracks().iter().rev() {
        // Невидимая дорожка не даёт ни одного слоя в изображение.
        if !track.visible() {
            continue;
        }
        // Звук не образует слой кадра; video и text могут быть наложены.
        if !matches!(track.kind(), TrackKind::Video | TrackKind::Text) {
            continue;
        }
        // Клип обрабатывается как самостоятельный слой: overlap одного трека сохраняет порядок.
        for clip in track.clips() {
            // Полуоткрытый диапазон не включает конец клипа, поэтому split не двоит кадр.
            if !clip.timeline().contains(at) {
                continue;
            }
            // Стиль вычисляется моделью в одном месте: provider получает то же keyframe-
            // значение, которое видят inspector и synthetic overlay, без второй интерполяции.
            let style = clip.evaluated_style_at(at);
            // Преобразование принадлежит экземпляру клипа, а не выбранному в UI объекту.
            let transform = PreviewTransform {
                scale: style.scale,
                pos_x: style.pos_x,
                pos_y: style.pos_y,
                rotation: style.rotation,
                opacity: style.opacity,
                uniform_scale: style.uniform_scale,
                blend: style.blend,
            };
            // Разрешаем содержимое, не оставляя provider права читать Project.
            let content = match clip.content() {
                // Медиаклип получает источник, путь, поток и вычисленное source time.
                ClipContent::Media(media) => {
                    // Аудиопоток не может рисовать preview даже на visual track.
                    if clip.stream() != MediaKind::Video {
                        continue;
                    }
                    // Ссылка обязана существовать в документе; нарушение показывает `Failed`.
                    let source = document.media_source(*media).ok_or(())?;
                    // Owned source содержит даже optional asset path, не занимая Project у provider.
                    PreviewContent::Media(PreviewSource::new(
                        *media,
                        source.name().to_string(),
                        source.asset_path().map(str::to_string),
                        clip.stream(),
                    ))
                }
                // Текст уже owned в документе и не требует несуществующего media source.
                ClipContent::Text { text } => PreviewContent::Text(text.clone()),
            };
            // Точное source time учитывает trim и скорость: split-клипы получают разные значения.
            let source_time = clip.source_time_at(at).map_err(|_| ())?;
            // Добавляем слой с полной resolved information в порядке будущего compositor.
            layers.push(PreviewLayer::new(
                clip.id(),
                content,
                source_time,
                transform,
            ));
        }
    }
    // Снимок владеет готовыми слоями и может безопасно уйти в асинхронный provider.
    Ok(PreviewComposition::new(layers))
}

// Интеграция preview pipeline с владельцем приложения.
impl EditorApp {
    // Применяем действия preview по владельцам: транспорт, document settings и adapter sync.
    pub(super) fn apply_preview_actions(&mut self, actions: Vec<PreviewAction>) {
        // Сохраняем порядок кликов, введённого timecode и меню в одном UI-кадре.
        for action in actions {
            // Разбираем намерение по области ответственности.
            match action {
                // Транспорт меняет один PlayerState и при необходимости уведомляет provider.
                PreviewAction::Transport(action) => self.apply_transport_action(action),
                // Canvas возвращает обычные команды и границы жеста: история остаётся владельцем controller.
                PreviewAction::Editor(action) => self.apply_actions(vec![action]),
                // Качество является настройкой документа и поэтому идёт через history command.
                PreviewAction::SetPreviewQuality(quality) => {
                    // Берём прежние настройки без заимствования controller на время команды.
                    let settings = self
                        .controller
                        .document()
                        .settings()
                        .with_preview_quality(quality);
                    // Применяем обычной командой, чтобы Undo вернул предыдущее качество.
                    self.apply_actions(vec![EditorAction::Command(
                        EditorCommand::SetProjectSettings { settings },
                    )]);
                    // Новая ревизия и качество требуют нового снимка.
                    self.sync_preview();
                }
                // Пропорция кадра — тоже сохранённая геометрия проекта.
                PreviewAction::SetFrameAspect(preset) => {
                    // Меняем только размер, сохраняя частоту, звук и качество.
                    let settings = self
                        .controller
                        .document()
                        .settings()
                        .with_frame_size(preset.frame_size());
                    // Команда становится отдельной исторической правкой документа.
                    self.apply_actions(vec![EditorAction::Command(
                        EditorCommand::SetProjectSettings { settings },
                    )]);
                    // Новой геометрии соответствует новый кадр preview.
                    self.sync_preview();
                }
            }
        }
    }

    pub(super) fn apply_transport_action(&mut self, action: TransportAction) {
        self.route_playback_transport(action);
    }

    pub(super) fn sync_preview(&mut self) {
        // Continuous playback — единственный active producer поверхности.
        self.sync_playback_plan();
    }
}

#[cfg(test)]
mod keyframe_tests {
    use super::preview_composition;
    use crate::model::fixtures::FixtureId;
    use crate::model::keyframe::KeyframeParameter;
    #[cfg(test)]
    use crate::model::media::MediaKind;
    #[cfg(test)]
    use crate::model::time::Time;
    use crate::test_support::fixture_project;

    // Preview snapshot получает уже вычисленный style, а не постоянный style клипа.
    #[test]
    fn preview_composition_uses_the_same_keyframe_evaluator_as_the_ui() {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| clip.stream() == MediaKind::Video)
            .expect("fixture has video")
            .id();
        let source = project.clip(clip).expect("clip exists").clone();
        let local_mid = Time::from_ticks(source.duration().ticks() / 2);
        let at = Time::from_ticks(source.start().ticks().saturating_add(local_mid.ticks()));
        project
            .set_clip_keyframe(clip, KeyframeParameter::PositionX, Time::ZERO, 0.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, KeyframeParameter::PositionX, local_mid, 320.0)
            .unwrap();

        let expected = project
            .clip(clip)
            .expect("clip remains")
            .evaluated_style_at(at)
            .pos_x;
        let composition = preview_composition(&project, at).expect("composition resolves");
        let layer = composition
            .layers()
            .iter()
            .find(|layer| layer.clip() == clip)
            .expect("active video reaches preview layer");
        assert_eq!(layer.transform().pos_x, expected);
        assert_eq!(
            expected, 320.0,
            "synthetic object reaches the keyed position"
        );
    }
}
