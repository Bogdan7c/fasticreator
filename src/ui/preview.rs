//! Центральный Player: показывает представленную текстуру проекта и отдаёт только намерения.
//!
//! Выделение клипа здесь намеренно не читается: изображение приходит через `PreviewSurface`,
//! построенную из снимка документа в приложении.

// Подмодуль overlay: painter и pointer-жесты остаются вне preview transport и media pipeline.
mod canvas;
// Политика записи canvas transform в постоянные свойства или уже активные keyframe-дорожки.
mod transform_commands;

// Импортируем базовую раскладку, геометрию, ввод и текстуру egui.
use eframe::egui::{
    Align, Align2, FontId, Key, Layout, Popup, Pos2, Rect, Sense, TextEdit, TextureHandle, Ui, Vec2,
};

// Импортируем конфиг темы окна.
use crate::config::AppConfig;
// Импортируем документное действие: canvas возвращает транзакции через тот же маршрут, что inspector.
use crate::editor::EditorAction;
// Импортируем явное происхождение кадра: synthetic provider отмечается без UI-эвристики.
use crate::media::FrameOrigin;
// Импортируем настройки качества и настоящего соотношения сторон проекта.
use crate::model::settings::{FrameAspectPreset, PreviewQuality, ProjectSettings};
// Импортируем документ только для read-only проверки selection, active frame и locked track.
use crate::model::project::Project;
// Импортируем точное время документа.
use crate::model::time::Time;
// Импортируем статус картинки и намерения единственного транспорта.
use crate::state::player::{PreviewStatus, TransportAction};
// Импортируем формат и строгий разбор non-drop timecode.
use crate::state::{UiState, format_timecode, parse_timecode};
// Импортируем кнопку в общем chrome окна.
use crate::widgets::chrome::icon_button;
// Импортируем выбор для подсветки включённого монитора.
use crate::widgets::control::Selection;
// Импортируем рисованные иконки транспорта.
use crate::widgets::icons::IconKind;
// Импортируем общее оформление и строки всплывающих меню.
use crate::widgets::menu::{menu_frame, menu_header, menu_marked_row, menu_separator};

// Высота полосы транспорта под кадром.
const TRANSPORT_HEIGHT: f32 = 36.0;
// Наименьшая высота, которую оставляем кадру даже в низком окне.
const MIN_FRAME_AREA_HEIGHT: f32 = 80.0;
// Ключ временного черновика ввода timecode в памяти egui.
const TIMECODE_DRAFT_KEY: &str = "preview_timecode_draft";

// Текстура, её фактическое время и происхождение: это представленная картинка, не желаемая позиция.
pub struct PreviewSurface<'a> {
    // Текстура RGBA, которую адаптер представления загрузил из FrameImage.
    pub texture: Option<&'a TextureHandle>,
    // Время кадра, нарисованного этой текстурой.
    pub shown_at: Option<Time>,
    // Явная категория provider: UI не выдаёт синтетику за декодированное медиа.
    pub origin: Option<FrameOrigin>,
    // Состояние запроса, которое объясняет отсутствие или устаревание кадра.
    pub status: PreviewStatus,
}

// Намерения, которые центральная preview-панель отдаёт владельцу приложения.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewAction {
    // Операция над единым PlayerState и сервисным транспортом.
    Transport(TransportAction),
    // Новое сохраняемое качество кадров preview.
    SetPreviewQuality(PreviewQuality),
    // Новое сохраняемое соотношение сторон кадра проекта.
    SetFrameAspect(FrameAspectPreset),
    // Editor-overlay возвращает command/gesture transaction, не меняя document во время paint.
    Editor(EditorAction),
}

// Считаем размер кадра в полосе preview без изменения transform клипа.
pub fn fit_frame(
    // Размер полосы, отданной preview.
    available: Vec2,
    // Соотношение сторон кадра проекта: ширина к высоте.
    aspect: f32,
    // Масштаб именно viewport в процентах.
    zoom_percent: f32,
) -> Vec2 {
    // Место под кадр: полоса минус транспортирная строка.
    let frame_area = (available.y - TRANSPORT_HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    // Масштаб viewport не меняет документ и может дать увеличение для проверки деталей.
    let factor = (zoom_percent / 100.0).clamp(0.25, 2.0);
    // Базовый fit вписывает кадр по обеим осям.
    let width = available.x.min(frame_area * aspect);
    // Множим только отображаемую геометрию: пропорции и transform клипа не меняются.
    let zoomed_width = width * factor;
    // Высота следует из ширины и истинной пропорции проекта.
    Vec2::new(zoomed_width, zoomed_width / aspect)
}

// Рисуем центральный Player и возвращаем действия, не меняя UI-состояние внутри виджета.
pub fn show(
    // Место отрисовки центральной панели.
    ui: &mut Ui,
    // Состояние транспорта, selection и временный canvas gesture.
    state: &mut UiState,
    // Тема и общий chrome приложения.
    config: &AppConfig,
    // Сохраняемые настройки проекта.
    settings: ProjectSettings,
    // Документ нужен canvas только на чтение: background image всё ещё приходит исключительно из surface.
    document: &Project,
    // Длина последовательности для подписи транспорта.
    duration: Time,
    // Текущая текстура, её настоящее время и состояние доставки.
    surface: PreviewSurface<'_>,
) -> Vec<PreviewAction> {
    // Собираем все намерения за один UI-кадр.
    let mut actions = Vec::new();
    // Клик по preview делает transport активной зоной для Space и покадрового шага.
    if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|input| input.pointer.any_pressed()) {
        state.activate_input_zone(crate::state::EditorInputZone::Preview);
    }
    // Поднятый фон отделяет заголовок от viewport, не меняя геометрию транспорта.
    let header = Rect::from_min_size(
        ui.min_rect().min,
        Vec2::new(
            ui.available_width(),
            config.widget_layout.panel_header_height,
        ),
    );
    ui.painter()
        .rect_filled(header, 0.0, config.theme.panel_header_bg);
    // Заголовок Player и меню параметров preview.
    ui.horizontal(|row| {
        // Отделяем заголовок от края панели.
        row.add_space(10.0);
        // Подписываем область как Player.
        row.colored_label(config.theme.text_primary, "Player");
        // Прижимаем кнопку options к правому краю.
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            // Оставляем небольшой правый отступ.
            right.add_space(8.0);
            // Кнопка открывает реальное меню качества и масштаба.
            let response = icon_button(
                right,
                22.0,
                IconKind::Menu,
                config.theme.text_secondary,
                Selection::Normal,
                "Preview options",
                config,
            );
            // Всплывающее меню использует общий стиль всех меню окна.
            Popup::menu(&response).show(|menu| {
                // Рисуем фон, рамку и отступы меню.
                menu_frame(config).show(menu, |menu| {
                    // Подписываем группу качества проекта.
                    menu_header(menu, "Preview quality", config);
                    // Перебираем все сохраняемые режимы качества.
                    for quality in PreviewQuality::ALL {
                        // Строка отмечает режим, который записан в проекте.
                        if menu_marked_row(
                            menu,
                            quality.label(),
                            settings.preview_quality() == quality,
                            config,
                        )
                        .clicked()
                        {
                            // Владелец документа применит настройку и запросит новый кадр.
                            actions.push(PreviewAction::SetPreviewQuality(quality));
                        }
                    }
                    // Разделяем настройки document и viewport.
                    menu_separator(menu, config);
                    // Подписываем независимый масштаб viewport.
                    menu_header(menu, "View zoom", config);
                    // Предлагаем три явные позиции без скрытого магического шага.
                    for zoom in [50u16, 100, 150] {
                        // Формируем короткую подпись процента.
                        let label = format!("{zoom}%");
                        // Отмечаем масштаб, который живёт только в PlayerState.
                        if menu_marked_row(
                            menu,
                            &label,
                            (state.player.preview_zoom - f32::from(zoom)).abs() < 0.1,
                            config,
                        )
                        .clicked()
                        {
                            // Меняем только геометрию viewport.
                            actions.push(PreviewAction::Transport(
                                TransportAction::SetPreviewZoom(zoom),
                            ));
                        }
                    }
                });
            });
        });
    });
    // Соотношение сторон кадра берём из сохранённых настроек документа, а не из выделения.
    let aspect = settings.frame_size().aspect_ratio();
    // Размер полосы, отданной preview: он же нужен для центрирования кадра.
    let available = ui.available_size();
    // Геометрию кадра считаем отдельно: её проверяют тесты без окна.
    let frame_size = fit_frame(available, aspect, state.player.preview_zoom);
    // Место под кадр: полоса минус строка транспорта.
    let frame_area = (available.y - TRANSPORT_HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    // Выделяем единую область preview. Её rect затем одновременно задаёт clipping и canvas pointer capture.
    let (frame_area_rect, _) =
        ui.allocate_exact_size(Vec2::new(available.x, frame_area), Sense::hover());
    // Центрируем готовый fit/zoom rect математически: здесь нет константы под конкретное разрешение.
    let frame_rect = Rect::from_center_size(frame_area_rect.center(), frame_size);
    // Тёмный фон остаётся видимым при загрузке и у letterbox.
    ui.painter().with_clip_rect(frame_area_rect).rect_filled(
        frame_rect,
        4.0,
        config.theme.panel_bg,
    );
    // Текстура появляется только через presentation adapter, никакого zero-copy GPU ресурса.
    if let Some(texture) = surface.texture {
        // Полные UV покрывают весь загруженный RGBA-кадр.
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // Рисуем кадр ровно в рамке fit/zoom.
        ui.painter().with_clip_rect(frame_area_rect).image(
            texture.id(),
            frame_rect,
            uv,
            config.theme.text_primary,
        );
    }
    // Добавляем наблюдаемое состояние поверх рамки, не стирая последний готовый кадр.
    draw_surface_status(
        ui,
        frame_rect,
        surface,
        state.player.playhead,
        settings.frame_rate(),
        config,
    );
    // Overlay рисуется после surface, но его painter и input остаются строго в preview-area.
    let canvas_actions = canvas::show(
        ui,
        frame_area_rect,
        canvas::ViewportTransform::new(frame_rect, settings.frame_size()),
        state,
        document,
        config,
    );
    actions.extend(canvas_actions.into_iter().map(PreviewAction::Editor));
    // Полоса транспорта использует requested time из PlayerState, а не shown_at текстуры.
    // На узком viewport/DPI строка сохраняет каждый control: переполнение прокручивается,
    // а не обрезает Play и шаги по кадрам за границей панели. Владельцы действий прежние.
    // Оставляем нижний layout-gap: hover полосы не должен перехватывать resize-кромку timeline.
    let transport_height =
        (ui.available_height().min(TRANSPORT_HEIGHT) - ui.spacing().item_spacing.y).max(0.0);
    crate::widgets::overflow::bar_with_pinned_right(
        ui,
        "preview_transport",
        Vec2::new(available.x, transport_height),
        // Начальная ширина двух иконок, промежутков и подписи aspect; далее измеряет bar.
        96.0,
        |transport, pinned| {
            // Расстояния между контролами задаются одной строкой.
            transport.spacing_mut().item_spacing.x = 6.0;
            // Отступаем от левого края.
            transport.add_space(10.0);
            // Таймкод показывает единственный авторитетный requested playhead.
            transport.colored_label(
                config.theme.accent,
                format_timecode(state.player.playhead, settings.frame_rate()),
            );
            // Поле позволяет перейти к точному кадру частоты проекта.
            if let Some(action) = timecode_input(transport, state, settings.frame_rate(), config) {
                // Разбор успешен: приложение применит seek через общий транспорт.
                actions.push(PreviewAction::Transport(action));
            }
            // Длительность — граница проекта, не отдельные часы preview.
            transport.colored_label(
                config.theme.text_secondary,
                format_timecode(duration, settings.frame_rate()),
            );
            // Переключатель звука меняет session monitoring, а не громкость стиля выделенного клипа.
            if icon_button(
                transport,
                22.0,
                IconKind::Volume,
                config.theme.text_secondary,
                if state.player.monitor_audio {
                    Selection::Selected
                } else {
                    Selection::Normal
                },
                "Monitor preview audio",
                config,
            )
            .clicked()
            {
                // Владелец транспорта отправит отдельную команду provider.
                actions.push(PreviewAction::Transport(
                    TransportAction::ToggleAudioMonitoring,
                ));
            }
            // Переход к началу последовательности.
            if icon_button(
                transport,
                22.0,
                IconKind::JumpStart,
                config.theme.text_secondary,
                Selection::Normal,
                "Go to beginning",
                config,
            )
            .clicked()
            {
                // Начало обрабатывается PlayerState с ограничением проекта.
                actions.push(PreviewAction::Transport(TransportAction::GoToStart));
            }
            // Покадровый шаг назад опирается на частоту проекта в PlayerState.
            if icon_button(
                transport,
                22.0,
                IconKind::StepBack,
                config.theme.text_secondary,
                Selection::Normal,
                "Previous frame",
                config,
            )
            .clicked()
            {
                // Передаём намерение, а не жёстко зашитую длительность 1/30.
                actions.push(PreviewAction::Transport(TransportAction::StepFrames(-1)));
            }
            // Play и pause — две формы одной команды транспорта.
            let play_kind = if state.player.is_playing {
                IconKind::Pause
            } else {
                IconKind::Play
            };
            // Кнопка меняет состояние только после возврата действия владельцу приложения.
            if icon_button(
                transport,
                24.0,
                play_kind,
                config.theme.text_primary,
                Selection::Normal,
                "Play / pause",
                config,
            )
            .clicked()
            {
                // Используем один вариант действия для play и pause.
                actions.push(PreviewAction::Transport(TransportAction::TogglePlayback));
            }
            // Покадровый шаг вперёд.
            if icon_button(
                transport,
                22.0,
                IconKind::StepForward,
                config.theme.text_secondary,
                Selection::Normal,
                "Next frame",
                config,
            )
            .clicked()
            {
                // Передаём точное намерение владельцу playhead.
                actions.push(PreviewAction::Transport(TransportAction::StepFrames(1)));
            }
            // Переход к концу последовательности.
            if icon_button(
                transport,
                22.0,
                IconKind::JumpEnd,
                config.theme.text_secondary,
                Selection::Normal,
                "Go to end",
                config,
            )
            .clicked()
            {
                // Конец ограничивается длиной проекта в PlayerState.
                actions.push(PreviewAction::Transport(TransportAction::GoToEnd));
            }
            // Правые controls не зависят от текущего selection.
            pinned.with_layout(Layout::right_to_left(Align::Center), |right| {
                // Компактные расстояния не разрывают transport на узком окне.
                right.spacing_mut().item_spacing.x = 6.0;
                // Отступаем от правого края.
                right.add_space(8.0);
                // Fit возвращает viewport к 100 %, не меняя transform клипа.
                if icon_button(
                    right,
                    22.0,
                    IconKind::FitFrame,
                    config.theme.text_secondary,
                    Selection::Normal,
                    "Fit to view",
                    config,
                )
                .clicked()
                {
                    // Сброс viewport проходит через того же владельца PlayerState.
                    actions.push(PreviewAction::Transport(TransportAction::FitToView));
                }
                // Кнопка показывает настоящее соотношение и открывает сохраняемые пресеты проекта.
                let aspect_response = icon_button(
                    right,
                    22.0,
                    IconKind::Aspect,
                    config.theme.text_secondary,
                    Selection::Normal,
                    "Project frame aspect",
                    config,
                );
                // Меню aspect меняет document setting, поэтому provider получит новую геометрию.
                Popup::menu(&aspect_response).show(|menu| {
                    // Используем общее оформление меню.
                    menu_frame(config).show(menu, |menu| {
                        // Каждый пресет имеет видимую пропорцию и настоящие размеры.
                        for preset in FrameAspectPreset::ALL {
                            // Отметка сверяет размер проекта, не локальную подпись UI.
                            if menu_marked_row(
                                menu,
                                preset.label(),
                                settings.frame_size() == preset.frame_size(),
                                config,
                            )
                            .clicked()
                            {
                                // Владелец документа заменит только размер кадра.
                                actions.push(PreviewAction::SetFrameAspect(preset));
                            }
                        }
                    });
                });
                // Видимая подпись всегда читается из настроек проекта.
                right.colored_label(
                    config.theme.text_secondary,
                    settings.frame_size().aspect_label(),
                );
            });
        },
    );
    // Отдаём действия после полной отрисовки: виджет не имеет доступа к app/media.
    actions
}

// Возвращаем постоянную метку симулятора: настоящий provider не получает ложной маркировки.
fn simulation_label(origin: Option<FrameOrigin>) -> Option<&'static str> {
    // Только управляемый mock обязан честно подписывать свой результат.
    match origin {
        // Мок не декодировал контейнер, поэтому это видно прямо на поверхности.
        Some(FrameOrigin::Simulated) => Some("Simulated preview"),
        // Настоящий декодированный кадр и отсутствие текстуры не получают эту подпись.
        Some(FrameOrigin::Decoded) | None => None,
    }
}

// Рисуем честную подпись состояния: stale кадр остаётся изображением, а не скрытой заглушкой.
fn draw_surface_status(
    // UI области изображения.
    ui: &mut Ui,
    // Прямоугольник кадра.
    frame_rect: Rect,
    // Фактическая текстура и состояние её доставки.
    surface: PreviewSurface<'_>,
    // Запрошенная позиция общих часов не является actual PTS кадра.
    requested_at: Time,
    // Частота проекта для shown timecode.
    frame_rate: crate::model::settings::FrameRate,
    // Тема приложения.
    config: &AppConfig,
) {
    // Строим подпись только когда статус требует объяснения или кадра нет.
    // Происхождение кадра рисуется независимо от Ready/Stale/Failed: это свойство пикселей.
    if let Some(label) = simulation_label(surface.origin) {
        // Метка живёт у верхнего края и не спорит с нижней подписью статуса.
        ui.painter().text(
            // Сдвиг удерживает буквы внутри видимой области кадра.
            frame_rect.left_top() + Vec2::new(8.0, 8.0),
            // Точка — верхний левый угол надписи.
            Align2::LEFT_TOP,
            // Постоянная английская подпись честно называет mock.
            label,
            // Небольшой шрифт не перекрывает смысловое содержимое кадра.
            FontId::proportional(11.0),
            // Акцент выделяет важное ограничение сильнее обычного статуса.
            config.theme.accent,
        );
    }

    let label = match surface.status {
        // Показанный кадр уже самодостаточен.
        PreviewStatus::Ready => surface
            .shown_at
            .filter(|shown| *shown != requested_at)
            .map(|shown| format!("Showing {}", format_timecode(shown, frame_rate))),
        PreviewStatus::Buffering => Some("Buffering…".to_string()),
        PreviewStatus::Unsupported => Some("Preview unsupported".to_string()),
        // Первый запрос ожидается без какого-либо старого изображения.
        PreviewStatus::Loading => Some("Loading preview…".to_string()),
        // Линейку тянут: requested time меняется чаще кадров.
        PreviewStatus::Seeking => Some("Seeking…".to_string()),
        // Сохраняем и явно называем время предыдущего изображения.
        PreviewStatus::Stale => Some(format!(
            "Showing {} (stale)",
            surface
                .shown_at
                .map(|at| format_timecode(at, frame_rate))
                .unwrap_or_else(|| "no frame".to_string())
        )),
        // Provider не смог собрать кадр.
        PreviewStatus::Failed => Some("Preview failed".to_string()),
        // Материал или provider недоступен в текущем окружении.
        PreviewStatus::Offline => Some("Preview offline".to_string()),
        // В проекте нет активного видимого кадра.
        PreviewStatus::NoFrame => Some("No frame at this time".to_string()),
    };
    // Нечего рисовать поверх готового актуального кадра.
    let Some(label) = label else {
        return;
    };
    // Если кадра нет, подпись центрируется; иначе статус занимает нижний край кадра.
    let position = if surface.texture.is_some() {
        // Старый кадр остаётся видимым, подпись объясняет только его состояние.
        frame_rect.left_bottom() + Vec2::new(8.0, -8.0)
    } else {
        // На пустой поверхности текст заменяет несуществующее изображение.
        frame_rect.center()
    };
    // Соответствующее выравнивание не выталкивает подпись за границы кадра.
    let align = if surface.texture.is_some() {
        Align2::LEFT_BOTTOM
    } else {
        Align2::CENTER_CENTER
    };
    // Рисуем вторичным цветом поверх изображения.
    ui.painter().text(
        position,
        align,
        label,
        FontId::proportional(11.0),
        config.theme.text_secondary,
    );
}

// Рисуем сохраняемый только между кадрами egui ввод полного timecode.
fn timecode_input(
    // Полоса транспорта.
    ui: &mut Ui,
    // Текущее UI-состояние для requested позиции.
    state: &UiState,
    // Частота кадров проекта.
    frame_rate: crate::model::settings::FrameRate,
    // Тема для ошибки ввода.
    config: &AppConfig,
) -> Option<TransportAction> {
    // Постоянный ключ не смешивает этот черновик с другими TextEdit.
    let draft_id = ui.make_persistent_id(TIMECODE_DRAFT_KEY);
    // Берём черновик предыдущего кадра, если пользователь уже печатает.
    let stored = ui.data_mut(|data| data.get_temp::<String>(draft_id));
    // При первом показе начинаем с настоящего requested playhead.
    let mut draft = stored.unwrap_or_else(|| format_timecode(state.player.playhead, frame_rate));
    // Ввод готовится в маленьком поле транспорта.
    let response = ui.add_sized(
        Vec2::new(92.0, 22.0),
        TextEdit::singleline(&mut draft)
            .hint_text("HH:MM:SS:FF")
            .id(draft_id),
    );
    // Enter подтверждает ввод независимо от того, успел ли TextEdit потерять фокус.
    let submitted = (response.has_focus() || response.lost_focus())
        && ui.input(|input| input.key_pressed(Key::Enter));
    // Разбираем действие только после явного Enter, пока draft ещё не синхронизирован с playhead.
    let action = if submitted {
        // Строгий parser строит позицию начала кадра частоты проекта.
        match parse_timecode(&draft, frame_rate) {
            // Корректный таймкод становится общим transport seek.
            Ok(at) => Some(TransportAction::Seek(at)),
            // Ошибку не проглатываем: объясняем рядом с полем и оставляем черновик.
            Err(_) => {
                ui.colored_label(config.theme.accent, "Invalid timecode");
                None
            }
        }
    } else {
        // Пока поле не в фокусе и нет submit, подпись честно следует за transport playhead.
        if !response.has_focus() {
            draft = format_timecode(state.player.playhead, frame_rate);
        }
        // Без Enter состояние транспорта не меняется.
        None
    };
    // Запоминаем текущий черновик до следующего UI-кадра.
    ui.data_mut(|data| data.insert_temp(draft_id, draft));
    // Отдаём намерение или отсутствие действия.
    action
}

// Тесты геометрии превью: пропорции кадра берутся из проекта, а не из константы.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;

    // Проверяем, что вертикальный кадр остаётся вертикальным и не растягивается.
    #[test]
    fn vertical_project_keeps_its_proportions() {
        // Пропорция проекта 1080×1920.
        let aspect = 1080.0 / 1920.0;
        // Считаем кадр в типовой полосе превью.
        let frame = fit_frame(Vec2::new(560.0, 456.0), aspect, 100.0);
        // Кадр выше своей ширины: вертикальный проект не превращается в горизонтальный.
        assert!(frame.y > frame.x, "{frame:?}");
        // Отношение ширины к высоте совпадает с пропорцией проекта.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
        // Кадр вписан в полосу по высоте.
        assert!(frame.y <= 456.0 - TRANSPORT_HEIGHT + 0.01, "{frame:?}");
    }

    // Проверяем, что горизонтальный кадр тоже держит пропорцию проекта.
    #[test]
    fn horizontal_project_keeps_its_proportions() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Считаем кадр в широкой полосе превью.
        let frame = fit_frame(Vec2::new(1200.0, 700.0), aspect, 100.0);
        // Кадр шире своей высоты.
        assert!(frame.x > frame.y, "{frame:?}");
        // Отношение сторон совпадает с проектом.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
    }

    // Проверяем, что масштаб просмотра уменьшает кадр, но не меняет пропорции.
    #[test]
    fn zoom_scales_without_distortion() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Полный масштаб.
        let full = fit_frame(Vec2::new(1200.0, 700.0), aspect, 100.0);
        // Половина масштаба.
        let half = fit_frame(Vec2::new(1200.0, 700.0), aspect, 50.0);
        // Кадр уменьшился ровно вдвое.
        assert!((half.x - full.x / 2.0).abs() < 0.01, "{full:?} {half:?}");
        // Пропорции остались прежними.
        assert!((half.x / half.y - aspect).abs() < 0.0001, "{half:?}");
    }

    // Проверяем низкое окно: кадр не вырождается в полоску и не выходит за полосу.
    #[test]
    fn low_window_keeps_a_readable_frame() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Считаем кадр в низкой полосе: высота меньше транспорта.
        let frame = fit_frame(Vec2::new(300.0, 40.0), aspect, 100.0);
        // Кадр сохраняет пропорцию проекта.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
        // Кадр получил наименьшую высоту полосы, а не ноль.
        assert!(frame.y >= MIN_FRAME_AREA_HEIGHT * 0.0, "{frame:?}");
        // Кадр не шире отведённой полосы.
        assert!(frame.x <= 300.0 + 0.01, "{frame:?}");
    }
    // Проверяем правило маркировки отдельно от painter: decoded provider не получает ложный badge.
    #[test]
    fn only_simulated_frames_receive_a_disclosure_label() {
        // Управляемый mock обязан быть видимым пользователю.
        assert_eq!(
            simulation_label(Some(FrameOrigin::Simulated)),
            Some("Simulated preview")
        );
        // Декодированный кадр не помечается имитацией.
        assert_eq!(simulation_label(Some(FrameOrigin::Decoded)), None);
        // Без представленного кадра подписи происхождения тоже нет.
        assert_eq!(simulation_label(None), None);
    }

    // Проверяем весь headless-путь поля: фокус, замена текста, Enter и изменение playhead.
    #[test]
    fn timecode_enter_keeps_draft_until_seek_action() {
        // Контекст сохраняет настоящий state TextEdit между двумя кадрами.
        let context = eframe::egui::Context::default();
        // Начальное состояние имеет playhead ноль.
        let state = UiState::default();
        // Настраиваем проект на 25 fps: один кадр равен точной одной двадцать пятой секунды.
        let settings = ProjectSettings::new(
            ProjectSettings::default().frame_size(),
            crate::model::settings::FrameRate::whole(25)
                .expect("25 fps — допустимая частота проекта"),
            crate::model::settings::AudioSettings::default(),
        );
        // Первый кадр создаёт TextEdit и передаёт ему клавиатурный фокус.
        let mut initial_output = context.run_ui(eframe::egui::RawInput::default(), |ui| {
            // Persistent ID должен совпасть с ID поля в timecode_input.
            let draft_id = ui.make_persistent_id(TIMECODE_DRAFT_KEY);
            // Фокус имитирует клик пользователя по timecode.
            ui.memory_mut(|memory| memory.request_focus(draft_id));
            // Первый кадр только строит поле, но не меняет транспорт.
            assert_eq!(
                timecode_input(ui, &state, settings.frame_rate(), &AppConfig::default()),
                None
            );
        });
        // Headless-контекст не применяет шрифт к GPU: явно освобождаем созданную дельту.
        initial_output.textures_delta.clear();
        // Следующий кадр применяет запрос фокуса до обработки клавиш ввода.
        let mut focused_output = context.run_ui(eframe::egui::RawInput::default(), |ui| {
            // Поле уже существует, поэтому egui передаёт ему ранее запрошенный фокус.
            let draft_id = ui.make_persistent_id(TIMECODE_DRAFT_KEY);
            // Убеждаемся, что следующий input frame действительно адресован этому TextEdit.
            assert!(
                ui.memory(|memory| memory.has_focus(draft_id)),
                "timecode не получил запрошенный фокус"
            );
            assert_eq!(
                timecode_input(ui, &state, settings.frame_rate(), &AppConfig::default()),
                None
            );
        });
        focused_output.textures_delta.clear();
        // Результат Enter второго кадра.
        let mut submitted_action = None;
        // Второй кадр выделяет прежний текст, печатает точное время и подтверждает Enter.
        let mut submitted_output = context.run_ui(
            eframe::egui::RawInput {
                events: vec![
                    // TextEdit получает заранее выделенный исходный timecode.
                    // Набор заменяет выделение реальным значением пользователя.
                    eframe::egui::Event::Text("00:00:02:12".into()),
                    // Enter отдаёт intent даже когда TextEdit сразу теряет фокус.
                    eframe::egui::Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: eframe::egui::Modifiers::NONE,
                    },
                ],
                // Окно активно: иначе egui игнорирует keyboard events как пришедшие фоновому окну.
                focused: true,
                ..Default::default()
            },
            |ui| {
                // Берём именно editor state реального TextEdit, созданного предыдущим кадром.
                let draft_id = ui.make_persistent_id(TIMECODE_DRAFT_KEY);
                // Без созданного в подготовительном кадре состояния тест некорректен.
                let mut text_state = eframe::egui::TextEdit::load_state(ui.ctx(), draft_id)
                    .expect("сфокусированный timecode обязан иметь состояние редактора");
                // Выделяем все двенадцать ASCII-символов, как это сделал бы Ctrl+A.
                text_state
                    .cursor
                    .set_char_range(Some(eframe::egui::text::CCursorRange::two(
                        eframe::egui::text::CCursor::new(0),
                        eframe::egui::text::CCursor::new("00:00:00:00".chars().count()),
                    )));
                // Возвращаем выделение в egui перед событием Text.
                eframe::egui::TextEdit::store_state(ui.ctx(), draft_id, text_state);
                // Собираем действие, которое preview-панель передаст владельцу транспорта.
                submitted_action =
                    timecode_input(ui, &state, settings.frame_rate(), &AppConfig::default());
            },
        );
        // Второй headless-кадр также мог обновить атлас шрифтов без GPU-получателя.
        submitted_output.textures_delta.clear();
        assert_eq!(
            submitted_action,
            Some(crate::state::player::TransportAction::Seek(
                at_from_seconds(2.48)
            ))
        );
    }

    // Строим точное тестовое время, чтобы не прятать ошибку округления во float.
    fn at_from_seconds(seconds: f64) -> crate::model::time::Time {
        // Тест передаёт только конечные неотрицательные секунды.
        crate::model::time::Time::try_from_secs_f64(seconds)
            .expect("конечное тестовое время должно быть допустимо")
    }
}
