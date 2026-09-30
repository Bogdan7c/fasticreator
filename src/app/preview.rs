//! Поток preview: строит снимок документа, ведёт последний запрос и применяет только свежий кадр.
//!
//! Этот модуль — граница между `Project` и `media`: provider получает immutable composition,
//! но не получает документ, selection или текстуру egui.

// Импортируем владельца приложения, чтобы действия UI могли остаться вне layout-модуля.
use super::EditorApp;
// Импортируем действие документа: настройки preview сохраняются историей как обычная команда.
use crate::editor::{EditorAction, EditorCommand};
use crate::media::{
    DocumentStamp, MediaClock, MediaFailure, MediaIntent, MediaService, PreviewComposition,
    PreviewContent, PreviewLayer, PreviewSource, PreviewTransform, RequestId, SubmitError,
    TransportState,
};
// Импортируем содержимое клипа, проект и вид дорожки для разрешения композиции.
use crate::model::project::{ClipContent, Project, TrackKind};
// Импортируем вид потока: аудио не участвует в изображении preview.
use crate::model::media::MediaKind;
// Импортируем точное время документа.
use crate::model::time::Time;
// Импортируем состояние единственного транспорта и его намерения.
use crate::state::player::{PlayerState, TransportAction};
// Импортируем действия UI-preview.
use crate::ui::preview::PreviewAction;
// Импортируем отдельный текст отказа транспорта: он не меняет статус кадра preview.
use crate::ui::notices;

// Последний запрос preview, который приложение ещё вправе представить на поверхности.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingPreview {
    // Идентификатор, выданный очередью media service.
    request: RequestId,
    // Ревизия документа, по которой собрана композиция.
    document: DocumentStamp,
    // Точное время, которое обязан изображать ответ.
    at: Time,
}

// Уже синхронизированная цель preview: успешный кадр не должен запускать тот же запрос повторно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PreviewTarget {
    // Ревизия документа, определяющая композицию и настройки кадра.
    document: DocumentStamp,
    // Единственное requested время UI-транспорта.
    at: Time,
}

// Состояние app-owned preview pipeline.
pub(super) struct PreviewPipeline {
    // Только самый новый принятый запрос; старые ответы не имеют права заменить текстуру.
    pending: Option<PendingPreview>,
    // Последняя синхронизированная цель: переживает получение `FrameReady`.
    target: Option<PreviewTarget>,
}

// Владелец последнего запроса preview.
impl PreviewPipeline {
    // Собираем pipeline без ожидающего кадра.
    pub(super) const fn new() -> Self {
        // В начале ни один ответ не может быть применён.
        Self {
            // Запроса ещё нет.
            pending: None,
            // И цель ещё не синхронизирована.
            target: None,
        }
    }

    pub(super) fn clear(&mut self) {
        // Даже если старый provider позже ответит, приложение его не представит.
        self.pending = None;
        // Новый документ или явная invalidation разрешают новый snapshot.
        self.target = None;
    }

    // Проверяем, ждёт ли UI результат свежего запроса.
    pub(super) const fn has_pending(&self) -> bool {
        // Наличие записи означает, что ответ или терминальное событие ещё не получены.
        self.pending.is_some()
    }

    // Отправляем кадр только когда изменилась версия документа или requested playhead.
    fn sync(
        &mut self,
        // Очередь, которая ставит служебные идентификаторы и coalesce старые запросы.
        media: &mut MediaService,
        // Часы текущего UI-кадра для provider.
        now: MediaClock,
        // Документ только для чтения: он превращается в owned snapshot до submit.
        document: &Project,
        // Ревизия документа рядом со снимком.
        document_stamp: DocumentStamp,
        // Единственный владелец requested time и состояния поверхности.
        player: &mut PlayerState,
        // Есть ли текстура последнего кадра, которую безопасно удержать как stale.
        has_presented_frame: bool,
    ) {
        // Запрошенное время приходит только из PlayerState.
        let at = player.playhead;
        // Цель содержит только данные, которые полностью определяют document snapshot.
        let target = PreviewTarget {
            document: document_stamp,
            at,
        };
        // Успешный или ожидающий тот же target уже синхронизирован: request повторять нельзя.
        if self.target == Some(target) {
            // Новый кадр не требуется: Ready остаётся Ready после ответа provider.
            return;
        }
        // Старый pending больше не авторитетен даже до подтверждения отмены provider.
        self.pending = None;
        // Разрешаем все активные слои, пока у нас есть доступ к Project.
        let composition = match preview_composition(document, at) {
            // Снимок собран из документа без доступа provider к его полям.
            Ok(composition) => composition,
            // Ошибка модели не прячется: UI удерживает `Failed` до следующей новой цели.
            Err(()) => {
                player.mark_preview_failed();
                // Неисправимый target остаётся запомненным, чтобы не запускать retry каждый UI-кадр.
                self.target = Some(target);
                // В этом кадре отправлять provider нечего.
                return;
            }
        };
        // В gap без активных визуальных слоёв кадр не запрашивают и не выдумывают.
        if composition.layers().is_empty() {
            // Отсутствие слоёв — валидная синхронизированная цель, не повод крутить запрос каждый кадр.
            self.target = Some(target);
            // Последняя текстура остаётся только как диагностическая поверхность с `NoFrame`.
            player.mark_preview_no_frame();
            // Запроса нет, поэтому старый ответ применить нельзя.
            return;
        }
        // Называем очереди ревизию именно того документа, из которого собран snapshot.
        media.set_document(document_stamp);
        // Строим намерение целиком до передачи очереди.
        let intent = MediaIntent::PreviewFrame {
            // Provider изображает requested time, а не время selection или его собственные часы.
            at,
            // Геометрия принадлежит сохранённым настройкам проекта.
            frame_size: document.settings().frame_size(),
            // Качество тоже берётся из проекта, согласно выбору пользователя.
            quality: document.settings().preview_quality(),
            // Снимок владеет всеми данными и переживёт borrow документа.
            composition,
        };
        // Ставим запрос без ожидания декодирования.
        match media.submit(intent, now) {
            // Очередь приняла кадр и выдала его идентификатор.
            Ok(request) => {
                // Сохраняем ровно тройку, которую обязан вернуть ответ.
                self.pending = Some(PendingPreview {
                    request,
                    document: document_stamp,
                    at,
                });
                // Этот target синхронизирован и после Ready не будет подан повторно.
                self.target = Some(target);
                // Поверхность объяснит loading, seeking или stale, но не скроет текстуру.
                player.mark_preview_pending(has_presented_frame);
                // Запрос успешно начат: `pending` удерживает ожидание до terminal event.
            }
            // Отказ provider должен стать наблюдаемым состоянием, а не тихим отсутствием кадра.
            Err(error) => {
                // Неуспешная попытка остаётся target до изменения документа или requested time.
                self.target = Some(target);
                // Capability означает offline; переполненная очередь — временный failure без busy retry.
                match error {
                    SubmitError::Unsupported(_) => player.mark_preview_offline(),
                    SubmitError::QueueFull { .. } => player.mark_preview_failed(),
                }
                // Ошибка уже представлена в PlayerState и удерживается до новой цели.
            }
        }
    }

    // Принимаем FrameReady только от последнего запроса на сохранённое время.
    fn take_frame(
        &mut self,
        // Идентификатор события media service.
        request: RequestId,
        // Время события media service.
        at: Time,
        // PlayerState получает `Ready` только после полной проверки.
        player: &mut PlayerState,
    ) -> Option<DocumentStamp> {
        // Ответ обязан совпасть со всем pending record, а не только с удобным временем.
        let pending = self.pending?;
        // Старый ответ или неверная полезная нагрузка не имеют права заменить presented texture.
        if pending.request != request || pending.at != at {
            // Сохраняем pending для ожидаемого нового ответа.
            return None;
        }
        // Этот ответ больше не ожидается: следующий запрос получит новый идентификатор.
        self.pending = None;
        // Текстура после adapter станет текущей картинкой requested position.
        player.mark_preview_ready();
        // FramePresentation обязан получить document stamp именно этого snapshot, а не текущий.
        Some(pending.document)
    }

    // Обрабатываем терминальный отказ только для последнего запроса preview.
    fn take_failure(
        &mut self,
        // Идентификатор терминального события.
        request: RequestId,
        // Различимая причина media provider.
        failure: MediaFailure,
        // Состояние поверхности показывает offline отдельно от decode failure.
        player: &mut PlayerState,
    ) -> bool {
        // Отказы чужих запросов не относятся к preview pipeline.
        let Some(pending) = self.pending else {
            return false;
        };
        // Устаревший ответ не может менять текущий статус поверхности.
        if pending.request != request {
            return false;
        }
        // Терминальный результат закрывает запрос.
        self.pending = None;
        // Terminal outcome оставляет target запомненным до изменения документа или requested time.
        // Недоступность источника и provider — offline, остальные отказы — failure.
        match failure {
            MediaFailure::SourceMissing | MediaFailure::ProviderUnavailable => {
                player.mark_preview_offline()
            }
            MediaFailure::DecodeFailed => player.mark_preview_failed(),
        }
        // Caller может оставить или показать системное notice этого события.
        true
    }
}

// Разрешаем immutable composition проекта для одного точного момента времени.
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

    // Применяем одно намерение к единственному requested playhead и при необходимости provider.
    pub(super) fn apply_transport_action(&mut self, action: TransportAction) {
        // Частота и длительность принадлежат текущему проекту.
        let settings = self.controller.document().settings();
        // Длина последовательности ограничивает seek и покадровый шаг.
        let duration = self.controller.document().content_duration();
        // Только эти действия меняют transport command provider; zoom/fit остаются чисто viewport.
        let send_transport = matches!(
            action,
            TransportAction::TogglePlayback
                | TransportAction::Seek(_)
                | TransportAction::GoToStart
                | TransportAction::GoToEnd
                | TransportAction::StepFrames(_)
                | TransportAction::BeginScrub { .. }
                | TransportAction::UpdateScrub(_)
                | TransportAction::EndScrub(_)
                | TransportAction::ToggleAudioMonitoring
        );
        // PlayerState остаётся единственным владельцем requested time и режима play/pause.
        self.state
            .player
            .apply_action(action, settings.frame_rate(), duration);
        // Provider получает команду как потребитель, но его подтверждение никогда не перезаписывает UI.
        if send_transport {
            self.submit_transport();
        }
        // Новый requested time или document-independent monitor может требовать кадр.
        self.sync_preview();
    }

    // Строим однонаправленную команду media transport из текущего UI PlayerState.
    fn submit_transport(&mut self) {
        // Очередь должна пометить команду актуальной версией документа для диагностики.
        self.media.set_document(self.document_stamp());
        // Состояние provider выводится из UI, но обратно в UI не приходит.
        let state = if self.state.player.is_playing {
            TransportState::Playing
        } else {
            TransportState::Paused
        };
        // Отправляем последнюю команду: service coalesce прежние команды транспорта.
        if let Err(error) = self.media.submit(
            MediaIntent::Transport {
                at: self.state.player.playhead,
                state,
                monitor_audio: self.state.player.monitor_audio,
            },
            self.media_clock,
        ) {
            // Транспорт и preview frames — независимые capabilities, поэтому текстура не меняет статус.
            self.state.notify(notices::transport_submit_text(error));
        }
    }

    // Синхронизируем requested playhead с новым snapshot, не создавая второго playback clock.
    pub(super) fn sync_preview(&mut self) {
        // Версия создаётся до borrow документа: она обязана соответствовать переданному snapshot.
        let document_stamp = self.document_stamp();
        // Адаптер уже мог держать предыдущую текстуру, которую UI покажет как stale.
        let has_presented_frame = self.frames.current().is_some();
        // Документ читается только на время синхронной сборки owned composition.
        let document = self.controller.document();
        // Файл мог отсутствовать уже при Open. Статус библиотеки и preview обязаны
        // согласоваться до submit: иначе mock рисовал бы «готовый» кадр offline-источника.
        // Проверяем каноническую композицию, поэтому скрытый/неактивный источник не мешает
        // остальным кадрам. Ошибку композиции ниже обработает сам pipeline как Failed.
        let unresolved = self.save.unresolved_sources();
        if !unresolved.is_empty()
            && preview_composition(document, self.state.player.playhead).is_ok_and(|composition| {
                composition.layers().iter().any(|layer| {
                    matches!(layer.content(), PreviewContent::Media(source) if unresolved.contains(&source.media()))
                })
            })
        {
            // Снимаем право позднего ответа менять поверхность; последний кадр может остаться
            // только под явной меткой Offline. Relink меняет document revision и разрешит retry.
            self.preview.clear();
            self.state.player.mark_preview_offline();
            return;
        }
        // Pipeline строит snapshot, подаёт его service и запоминает ровно последний RequestId.
        self.preview.sync(
            &mut self.media,
            self.media_clock,
            document,
            document_stamp,
            &mut self.state.player,
            has_presented_frame,
        );
    }

    // Принимаем идентификатор свежего кадра до передачи его без копирования presentation adapter.
    pub(super) fn accept_preview_frame(
        &mut self,
        // Идентификатор ответа media service.
        request: RequestId,
        // Время, которое ответ обязуется изображать.
        at: Time,
    ) -> Option<DocumentStamp> {
        // Только последний request/time получает сохранённую версию документа snapshot.
        self.preview.take_frame(request, at, &mut self.state.player)
    }

    // Принимаем отказ preview только для последнего ожидаемого request.
    pub(super) fn accept_preview_failure(
        &mut self,
        // Идентификатор терминального ответа.
        request: RequestId,
        // Типизированная причина provider.
        failure: MediaFailure,
    ) -> bool {
        // Устаревший отказ не имеет права испортить статус нового кадра.
        self.preview
            .take_failure(request, failure, &mut self.state.player)
    }
}

#[cfg(test)]
mod keyframe_tests {
    use super::preview_composition;
    use crate::model::fixtures::FixtureId;
    use crate::model::keyframe::KeyframeParameter;
    use crate::model::media::MediaKind;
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
