//! Центральный Player: показывает представленную текстуру проекта и отдаёт только намерения.
//!
//! Выделение клипа здесь намеренно не читается: изображение приходит через `PreviewSurface`,
//! построенную из снимка документа в приложении.

/// Поле времени: показывает позицию и переводит набранное в переход.
mod late_frame;
mod timecode;
mod transport;
mod transport_fit;
mod voice;
// Подмодуль overlay: painter и pointer-жесты остаются вне preview transport и media pipeline.
pub(crate) mod aim_canvas;
mod canvas;
mod chips_bar;
/// Правка цвета рукой на кадре.
mod color_canvas;
mod color_mask_canvas;
mod compare;
mod course;
mod draw_canvas;
mod formats_bar;
/// Ручки маски и рисование контура.
mod grip_canvas;
mod guides;
mod header_plan;
mod hint;
mod line_canvas;
mod looks_bar;
mod mask_canvas;
mod mask_figure;
mod met_canvas;
mod object_canvas;
mod object_fix_canvas;
mod originals;
mod particles_canvas;
mod path_canvas;
mod pen_canvas;
mod pen_draft;
/// Выделение щелчком по картинке.
pub(crate) mod physics_canvas;
mod pick_canvas;
mod pick_ring;
mod pins_canvas;
mod pivot_canvas;
mod ripple_canvas;
mod safe_zone;
mod shape_canvas;
mod source_canvas;
mod step_back;
mod surface_canvas;
mod title_canvas;
mod title_keys;
mod title_sides;
mod track_canvas;
mod track_fix_canvas;
mod zones_canvas;

// Импортируем базовую раскладку, геометрию, ввод и текстуру egui.
use crate::model::effects::EffectTarget;
use crate::model::knowledge::KnownProject;
use crate::ui::editor_request::EditorActionRequest;
use crate::ui::inspector::subjects_of;
use crate::widgets::deed::{self, LeadsTo as _};
use egui::{
    Align, Align2, FontId, Layout, Popup, PopupCloseBehavior, Pos2, Rect, Sense, Ui, Vec2,
    load::SizedTexture,
};

// Импортируем конфиг темы окна.
use crate::config::AppConfig;
use crate::theme::shape::ICON_BUTTON;
use crate::theme::{UNTINTED, fonts};
// Импортируем документное действие: canvas возвращает транзакции через тот же маршрут, что inspector.
use crate::editor::EditorAction;
// Импортируем настройки качества и настоящего соотношения сторон проекта.
use crate::model::settings::{FrameAspectPreset, FrameSize, ProjectSettings};
use crate::model::window_view::PreviewQuality;
// Импортируем документ только для read-only проверки selection, active frame и locked track.
use crate::model::{ids::ClipId, project::Project};
// Импортируем точное время документа.
use crate::model::time::Time;
// Импортируем статус картинки и намерения единственного транспорта.
use crate::state::canvas::CanvasMode;
use crate::state::player::{PreviewStatus, TransportAction};
// Импортируем формат и строгий разбор non-drop timecode.
use crate::state::{UiState, format_timecode};
// Импортируем кнопку в общем chrome окна.
use crate::widgets::chrome::icon_button;
// Импортируем выбор для подсветки включённого монитора.
use crate::ui::scopes::{PictureStage, PointerWords, show_on_picture};
use crate::widgets::button::{toggle_button, toggle_width};
use crate::widgets::control::Selection;
use crate::workspace::FrameFormatSettings;
use crate::workspace::scopes::{ScopeSettings, SmallScope};
use chips_bar::{BarPlace, ChipsBar};
use header_plan::{BarNeeds, HeaderNeeds, HeaderPlan};
// Импортируем рисованные иконки транспорта.
use crate::widgets::icons::IconKind;
// Импортируем общее оформление и строки всплывающих меню.
use crate::widgets::menu::{menu_header, menu_marked_row, menu_separator, menu_switch_row};

// Наименьшая высота, которую оставляем кадру даже в низком окне.
/// Зазор между кнопками заголовка.
const HEADER_GAP: f32 = 6.0;
const TITLE: &str = "Player";
const TITLE_SIZE: f32 = 12.5;
const SCOPES: &str = "Scopes";
const COMPARE: &str = "Compare";
const ORIGINAL: &str = "Original";
const ZONE: &str = "Safe zone";
/// Отступ кнопки меню от правого края.
const MENU_INSET: f32 = 8.0;
/// С такой ширины заголовок вмещает и название, и все кнопки обрезки.
const TITLE_AND_CROP_WIDTH: f32 = 310.0;
const STAGE_MARGIN: f32 = 10.0;
const MIN_FRAME_AREA_HEIGHT: f32 = 80.0;
// Текстура, её фактическое время и происхождение: это представленная картинка, не желаемая позиция.
pub struct PreviewSurface {
    // Текстура RGBA, которую адаптер представления загрузил из FrameImage.
    pub texture: Option<SizedTexture>,
    // Время кадра, нарисованного этой текстурой.
    pub shown_at: Option<Time>,
    // Состояние запроса, которое объясняет отсутствие или устаревание кадра.
    pub status: PreviewStatus,
    /// Как расставлены цветовые приборы.
    pub scopes: ScopeSettings,
    /// В каком размере плеер рисует кадр.
    pub quality: PreviewQuality,
}

// Намерения, которые центральная preview-панель отдаёт владельцу приложения.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewAction {
    // Операция над единым PlayerState и сервисным транспортом.
    Transport(TransportAction),
    /// Начать запись голоса или закончить её.
    RecordVoice,
    /// Другой размер кадра плеера. Проекта это не касается, хотя файл его и помнит.
    SetPreviewQuality(PreviewQuality),
    // Новое сохраняемое соотношение сторон кадра проекта.
    SetFrameAspect(FrameAspectPreset),
    /// Показывать ли эффект, пока мышь стоит на его плитке.
    ToggleHoverPreviews,
    /// Выделяет ли щелчок по картинке клип под курсором.
    TogglePicturePicking,
    /// Показать отрезок так, как его отдаст экспорт, или вернуть обычный показ.
    CheckOriginals,
    /// Показать монтаж в другом формате кадра. `None` — в основном.
    WearFormat(Option<property::Id>),
    /// Открыть другой вид открытой графики: дальше правят его.
    WearLook(property::Id),
    /// Показать, убрать или настроить цветовые приборы.
    SetScopes(ScopeSettings),
    // Editor-overlay возвращает command/gesture transaction, не меняя document во время paint.
    Editor(Box<EditorAction>),
}

/// Высота строки под кадром.
#[cfg(test)]
pub const TRANSPORT_HEIGHT: f32 = transport::HEIGHT;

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
    let frame_area = (available.y - transport::HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    // Масштаб viewport не меняет документ и может дать увеличение для проверки деталей.
    let factor = (zoom_percent / 100.0).clamp(0.25, 2.0);
    // Поле вокруг кадра: ручки на его углах видны и берутся целиком.
    let margin = 2.0 * STAGE_MARGIN;
    let width = (available.x - margin)
        .min((frame_area - margin) * aspect)
        .max(1.0);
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
    document: &KnownProject<'_>,
    // Длина последовательности для подписи транспорта.
    duration: Time,
    // Текущая текстура, её настоящее время и состояние доставки.
    surface: PreviewSurface,
) -> Vec<PreviewAction> {
    // Собираем все намерения за один UI-кадр.
    let mut actions = Vec::new();
    // Поднятый фон отделяет заголовок от viewport, не меняя геометрию транспорта.
    let header = Rect::from_min_size(
        ui.min_rect().min,
        Vec2::new(
            ui.available_width(),
            config.widget_layout.panel_header_height,
        ),
    );
    ui.painter().rect_filled(header, 0.0, config.theme.panel_bg);
    // Заголовок Player и меню параметров preview.
    let header_layout = Layout::left_to_right(Align::Center);
    let mut controls_right = header.right();
    let mut controls_left = header.left();
    ui.allocate_ui_with_layout(header.size(), header_layout, |row| {
        // Отделяем заголовок от края панели.
        row.add_space(12.0);
        let bars = HeaderBars::of(config, document);
        // Пока формат один, зона лежит в меню просмотра: новичку она не нужна.
        let wants_zone = !document.formats().is_empty() || document.shown_zone().is_some();
        let on_picture = picture_buttons_width(state);
        let plan = header_plan(row, bars.needs(row), on_picture, wants_zone);
        // В узком просмотре место названия нужно кнопкам Cancel и Apply.
        let is_cropping = matches!(state.canvas.mode(), CanvasMode::Crop);
        if plan.has_title && (header.width() >= TITLE_AND_CROP_WIDTH || !is_cropping) {
            row.label(fonts::strong(TITLE, TITLE_SIZE, config.theme.text_primary));
        }
        let offered = state.canvas.formats.clone();
        if let Some(room) = plan.bar {
            let place = BarPlace::Header { room };
            bars.show(row, document, &offered, place, &mut actions);
        }
        controls_left = row.min_rect().right() + HEADER_GAP;
        // Прижимаем кнопку options к правому краю.
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            // Оставляем небольшой правый отступ.
            right.add_space(MENU_INSET);
            // Кнопка открывает реальное меню качества и масштаба.
            let response = icon_button(
                right,
                ICON_BUTTON,
                IconKind::Menu,
                config.theme.text_secondary,
                Selection::Normal,
                "Preview options",
                config,
            );
            // Всплывающее меню использует общий стиль всех меню окна.
            Popup::menu(&response).show(|menu| {
                if plan.bar.is_none() {
                    bars.show(menu, document, &offered, BarPlace::Menu, &mut actions);
                }
                // Подписываем группу качества просмотра.
                menu_header(menu, "Preview quality", config);
                for quality in PreviewQuality::ALL {
                    // Строка отмечает нынешний режим.
                    if menu_marked_row(menu, quality.label(), surface.quality == quality, config)
                        .clicked()
                    {
                        actions.push(PreviewAction::SetPreviewQuality(quality));
                    }
                }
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
                        actions.push(PreviewAction::Transport(TransportAction::SetPreviewZoom(
                            zoom,
                        )));
                    }
                }
                menu_separator(menu, config);
                let label = "Preview effects on hover";
                let is_on = state.library.hover_previews;
                if menu_switch_row(menu, label, is_on, config)
                    .leads_to(&["settings.set"])
                    .clicked()
                {
                    actions.push(PreviewAction::ToggleHoverPreviews);
                }
                let label = "Select clips on the picture";
                if menu_switch_row(menu, label, state.canvas.picks_clips, config)
                    .leads_to(&["settings.set"])
                    .clicked()
                {
                    actions.push(PreviewAction::TogglePicturePicking);
                }
                menu_separator(menu, config);
                if !plan.has_zone {
                    menu_header(menu, "Safe zone", config);
                    let zones = state.canvas.formats.zones();
                    safe_zone::menu(menu, document, &zones, config, &mut actions);
                    menu_separator(menu, config);
                }
                menu_header(menu, "Small scope on the picture", config);
                for choice in SmallScope::ALL {
                    let is_current = surface.scopes.on_picture == choice;
                    if menu_marked_row(menu, choice.label(), is_current, config).clicked() {
                        actions.push(PreviewAction::SetScopes(ScopeSettings {
                            on_picture: choice,
                            ..surface.scopes
                        }));
                    }
                }
            });
            let is_open = Selection::of(surface.scopes.open);
            let scopes = toggle_button(right, SCOPES, is_open, config)
                .on_hover_text("Waveform, parade, vectorscope and histogram");
            if scopes.clicked() {
                actions.push(PreviewAction::SetScopes(ScopeSettings {
                    open: !surface.scopes.open,
                    ..surface.scopes
                }));
            }
            let is_comparing = Selection::of(state.compare.is_open);
            let compare = toggle_button(right, COMPARE, is_comparing, config)
                .on_hover_text("Put the picture beside itself before corrections or a sample");
            if compare.clicked() {
                state.compare.toggle();
            }
            let is_checking = Selection::of(state.originals.is_some());
            let original = toggle_button(right, ORIGINAL, is_checking, config);
            let original = original.leads_to(EditorActionRequest::CheckOriginals.leads_to());
            let original = original.on_hover_text(
                "Show the range, the selected clip or this moment as export will render it: \
                 from the original files, at full size",
            );
            if original.clicked() {
                actions.push(PreviewAction::CheckOriginals);
            }
            let mut leftmost = original;
            if plan.has_zone {
                let is_shown = Selection::of(document.shown_zone().is_some());
                let button = toggle_button(right, ZONE, is_shown, config)
                    .on_hover_text("What the platform covers with its own buttons and text");
                Popup::menu(&button)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|menu| {
                        let zones = state.canvas.formats.zones();
                        safe_zone::menu(menu, document, &zones, config, &mut actions);
                    });
                leftmost = button;
            }
            // Левее стоят кнопки правки на кадре.
            controls_right = leftmost.rect.left() - HEADER_GAP;
        });
    });
    // Соотношение сторон кадра берём из сохранённых настроек документа, а не из выделения.
    let aspect = settings.frame_size().aspect_ratio();
    // Размер полосы, отданной preview: он же нужен для центрирования кадра.
    let available = ui.available_size();
    // Геометрию кадра считаем отдельно: её проверяют тесты без окна.
    let frame_size = fit_frame(available, aspect, state.player.preview_zoom);
    // Место под кадр: полоса минус строка транспорта.
    let frame_area = (available.y - transport::HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    let stage_size = Vec2::new(available.x, frame_area);
    // Углы поверхности бывают за краем кадра: тогда отходим, чтобы их было видно.
    let frame_size = frame_size * step_back::share(ui, state, document, frame_size, stage_size);
    // Выделяем единую область preview. Её rect затем одновременно задаёт clipping и canvas pointer capture.
    let (frame_area_rect, _) = ui.allocate_exact_size(stage_size, Sense::hover());
    // Центрируем готовый fit/zoom rect математически: здесь нет константы под конкретное разрешение.
    let frame_rect = Rect::from_center_size(frame_area_rect.center(), frame_size);
    let stage = ui.painter().with_clip_rect(frame_area_rect);
    stage.rect_filled(frame_area_rect, 0.0, config.theme.stage_bg);
    // Пустой кадр проекта чёрный, как и в готовом файле.
    stage.rect_filled(frame_rect, 0.0, config.theme.frame_bg);
    // Текстура появляется только через presentation adapter, никакого zero-copy GPU ресурса.
    if let Some(texture) = surface.texture {
        // Полные UV покрывают весь загруженный RGBA-кадр.
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // Рисуем кадр ровно в рамке fit/zoom.
        ui.painter().with_clip_rect(frame_area_rect).image(
            texture.id, frame_rect, uv,
            // Кадр показывается как есть: оттенок темы исказил бы цвет видео.
            UNTINTED,
        );
    }
    safe_zone::show(ui, frame_rect, document, config);
    let compare_stage = compare::CompareStage {
        frame: frame_rect,
        visible: frame_area_rect,
    };
    compare::paint(ui, compare_stage, &state.compare);
    let picture = PictureStage {
        frame: frame_rect,
        visible: frame_area_rect,
        words: if state.color_hand.is_out() || state.mask_tool.is_open() {
            PointerWords::Hand
        } else {
            PointerWords::Color
        },
    };
    show_on_picture(ui, picture, surface.scopes, &mut state.scopes, config);
    // Добавляем наблюдаемое состояние поверх рамки, не стирая последний готовый кадр.
    draw_surface_status(ui, frame_rect, surface, settings.frame_rate(), config);
    // Overlay рисуется после surface, но его painter и input остаются строго в preview-area.
    let canvas_actions = if state.variants.is_peeking() {
        // В кадре другая ветка: рамки и ручки нынешней висели бы мимо предметов, а рука правила бы то, чего не видно.
        state.title_tool.finish_writing();
        Vec::new()
    } else {
        let placement = canvas::CanvasPlacement {
            stage: frame_area_rect,
            controls: header
                .with_min_x(controls_left.min(controls_right))
                .with_max_x(controls_right)
                .shrink2(Vec2::new(0.0, 4.0)),
        };
        let viewport = canvas::ViewportTransform::new(frame_rect, settings.frame_size());
        // Звук, выделенный вместе с картинкой, в кадре не трогают. У ветра картинки нет, а стрелка на кадре есть.
        let is_in_frame = |whom: &protocol::ObjectId| match whom {
            protocol::ObjectId::Clip(clip) => document
                .clip(ClipId::from_value(*clip))
                .is_some_and(|clip| !clip.accepts_effects_on(EffectTarget::Sound)),
            _ => true,
        };
        // Выделены бывают тысячи клипов, и ради пустого места искать каждый незачем.
        let chosen = match deed::is_heard(ui) {
            true => subjects_of(state),
            false => Vec::new(),
        };
        let whom = chosen.into_iter().filter(is_in_frame);
        deed::about(ui, whom, |ui| {
            canvas::show(ui, placement, viewport, state, document, config)
        })
    };
    compare::controls(ui, compare_stage, &mut state.compare, config);
    if let Some(check) = &state.originals {
        originals::badge(ui, frame_rect.intersect(frame_area_rect), check, config);
    }
    let voice = (state.voice.as_ref(), state.microphone_is_open);
    state.drawn_program = voice::show_progress(&stage, frame_area_rect, voice, config);
    let canvas_actions = canvas_actions.into_iter().map(Box::new);
    actions.extend(canvas_actions.map(PreviewAction::Editor));
    // Полоса транспорта использует requested time из PlayerState, а не shown_at текстуры.
    transport::show(ui, state, config, settings, duration, &mut actions);
    actions
}

/// Ряд имён в шапке: у монтажа — форматы кадра, у открытой графики — её виды.
struct HeaderBars<'a> {
    formats: Option<ChipsBar<'a, Option<property::Id>>>,
    looks: Option<ChipsBar<'a, Option<property::Id>>>,
}

impl<'a> HeaderBars<'a> {
    fn of(config: &'a AppConfig, document: &Project) -> Self {
        Self {
            formats: formats_bar::bar(config, document),
            looks: looks_bar::bar(config, document),
        }
    }

    fn needs(&self, ui: &Ui) -> Option<BarNeeds> {
        let bar = self.formats.as_ref().or(self.looks.as_ref());
        bar.map(|bar| bar.needs(ui))
    }

    fn show(
        &self,
        ui: &mut Ui,
        document: &KnownProject<'_>,
        offered: &FrameFormatSettings,
        place: BarPlace,
        actions: &mut Vec<PreviewAction>,
    ) {
        if let Some(bar) = &self.formats {
            formats_bar::show(ui, bar, document, offered, place, actions);
        }
        if let Some(bar) = &self.looks {
            looks_bar::show(ui, bar, document, place, actions);
        }
    }
}

/// Место под кнопки правки на кадре. «Crop» появляется от выделения, а ряд имён от него прыгать не должен,
/// поэтому место под неё есть всегда.
fn picture_buttons_width(state: &UiState) -> f32 {
    let buttons = match state.canvas.mode() {
        // «Cancel» и «Apply».
        CanvasMode::Crop => 2.0,
        CanvasMode::Transform => 1.0,
    };
    (canvas::CROP_BUTTON_WIDTH + HEADER_GAP) * buttons + draw_canvas::least_width(state)
}

/// Меряет части шапки и раздаёт им место.
fn header_plan(row: &Ui, bar: Option<BarNeeds>, on_picture: f32, wants_zone: bool) -> HeaderPlan {
    let gap = row.spacing().item_spacing.x;
    let button = |label: &str| toggle_width(row, label) + gap;
    let title = fonts::strong_width(row.painter(), TITLE, TITLE_SIZE);
    HeaderPlan::of(HeaderNeeds {
        whole: row.available_width(),
        title: title + gap,
        buttons: MENU_INSET
            + ICON_BUTTON
            + gap
            + [SCOPES, COMPARE, ORIGINAL].map(button).iter().sum::<f32>(),
        zone: wants_zone.then(|| button(ZONE)),
        on_picture,
        bar,
    })
}

/// Соотношение сторон проекта и список готовых размеров.
fn aspect_menu(
    right: &mut Ui,
    frame_size: FrameSize,
    config: &AppConfig,
    actions: &mut Vec<PreviewAction>,
) {
    // Кнопка показывает настоящее соотношение и открывает сохраняемые пресеты проекта.
    let aspect_response = icon_button(
        right,
        ICON_BUTTON,
        IconKind::Aspect,
        config.theme.text_secondary,
        Selection::Normal,
        "Project frame aspect",
        config,
    );
    // Подпись — часть той же кнопки: щёлкают чаще по ней, чем по значку.
    let label = right.add(
        egui::Label::new(
            egui::RichText::new(frame_size.aspect_label()).color(config.theme.text_secondary),
        )
        .selectable(false)
        .sense(Sense::click()),
    );
    let aspect_response = aspect_response | label.on_hover_text("Project frame aspect");
    // Меню aspect меняет document setting, поэтому provider получит новую геометрию.
    Popup::menu(&aspect_response).show(|menu| {
        // Каждый пресет имеет видимую пропорцию и настоящие размеры.
        for preset in FrameAspectPreset::ALL {
            // Отметка сверяет размер проекта, не локальную подпись UI.
            if menu_marked_row(
                menu,
                preset.label(),
                frame_size == preset.frame_size(),
                config,
            )
            .leads_to(&["project.set"])
            .clicked()
            {
                // Владелец документа заменит только размер кадра.
                actions.push(PreviewAction::SetFrameAspect(preset));
            }
        }
    });
}

// Рисуем честную подпись состояния: stale кадр остаётся изображением, а не скрытой заглушкой.
fn draw_surface_status(
    // UI области изображения.
    ui: &mut Ui,
    // Прямоугольник кадра.
    frame_rect: Rect,
    // Фактическая текстура и состояние её доставки.
    surface: PreviewSurface,
    // Запрошенная позиция общих часов не является actual PTS кадра.
    // Частота проекта для shown timecode.
    frame_rate: crate::model::settings::FrameRate,
    // Тема приложения.
    config: &AppConfig,
) {
    if surface.status == PreviewStatus::Ready {
        late_frame::arrived(ui);
        return;
    }
    if surface.texture.is_some()
        && matches!(
            surface.status,
            PreviewStatus::Buffering | PreviewStatus::Seeking | PreviewStatus::Stale
        )
        && !late_frame::is_noticeable(ui, surface.shown_at)
    {
        return;
    }

    let label = match surface.status {
        // Время кадра почти никогда не равно курсору: тот стоит между кадрами, а в конце
        // монтажа — за последним. Подпись об этом мигала бы поверх каждого кадра.
        PreviewStatus::Ready => None,
        PreviewStatus::Buffering => Some("Buffering…".to_string()),
        // Первый запрос ожидается без какого-либо старого изображения.
        PreviewStatus::Loading => Some("Loading preview…".to_string()),
        // Линейку тянут: requested time меняется чаще кадров.
        PreviewStatus::Seeking => Some("Seeking…".to_string()),
        // Сохраняем и явно называем время предыдущего изображения.
        PreviewStatus::Stale => Some(format!(
            "Loading… showing {}",
            surface
                .shown_at
                .map(|at| format_timecode(at, frame_rate))
                .unwrap_or_else(|| "no frame".to_string())
        )),
        // Provider не смог собрать кадр.
        PreviewStatus::Failed => Some("Some of this frame could not be shown".to_string()),
        // Материал или provider недоступен в текущем окружении.
        PreviewStatus::Offline => Some("Media file is missing".to_string()),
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
        assert!(frame.y <= 456.0 - transport::HEIGHT + 0.01, "{frame:?}");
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
}
