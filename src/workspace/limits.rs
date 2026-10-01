//! Геометрия компоновки: сколько места получают панели и что гарантированно остаётся центру.
//!
//! Здесь нет ни одной панели egui и ни одного обращения к состоянию окна: только числа.
//! Поэтому правила компоновки проверяются тестами без окна, а панели лишь применяют готовые
//! пределы. Один расчёт обслуживает и перетаскивание кромки, и восстановление размеров,
//! и стартовую компоновку — иначе правила разъехались бы между панелями.
//!
//! Главный инвариант: центральная зона не получает нулевой или отрицательный размер.
//! Ради него минимумы панелей уступают центру, когда окно совсем маленькое, а предел каждой
//! боковой панели считается по уже принятому размеру соседа.

// Импортируем интервал значений: в нём панель держит свои размеры.
use eframe::egui::Rangef;
// Импортируем вектор: размер окна приходит парой чисел.
use eframe::egui::Vec2;

// Импортируем геометрию окна: оправу панелей, минимумы и целевые размеры центра.
use crate::config::LayoutConfig;

// Импортируем расчёт авто-режима: он даёт размер панели, которую пользователь не настраивал.
use super::auto_layout::auto_panel_sizes;

// Какие панели показаны: скрытая панель не отнимает места у центра и соседей.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelVisibility {
    // Показана ли левая панель библиотеки.
    pub library: bool,
    // Показана ли правая панель свойств.
    pub inspector: bool,
    // Показан ли нижний таймлайн.
    pub timeline: bool,
}

// Реализация значения по умолчанию: все панели показаны.
impl Default for PanelVisibility {
    // Возвращаем компоновку со всеми панелями.
    fn default() -> Self {
        // Скрытых панелей нет.
        Self {
            // Библиотека показана.
            library: true,
            // Панель свойств показана.
            inspector: true,
            // Таймлайн показан.
            timeline: true,
        }
    }
}

// Размеры панелей по их осям: ширина у боковых панелей, высота у таймлайна.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSizes {
    // Ширина левой панели библиотеки.
    pub library: f32,
    // Ширина правой панели свойств.
    pub inspector: f32,
    // Высота нижней панели таймлайна.
    pub timeline: f32,
}

// Что просят для одной панели: поделить окно автоматически или держать размер пользователя.
//
// Это не `Option<f32>`: на месте вызова `Auto` и `Fixed(px)` читаются без пояснений, а
// «ничего не просили» и «просили ноль» не сливаются в одно значение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PanelRequest {
    // Пользователь кромку не двигал: размер считает авто-режим по долям окна.
    Auto,
    // Пользователь задал внешний размер панели в точках; он приводится к пределам.
    Fixed(f32),
}

// Запросы размеров всех панелей: ширина у боковых, высота у таймлайна.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelRequests {
    // Запрос ширины левой панели библиотеки.
    pub library: PanelRequest,
    // Запрос ширины правой панели свойств.
    pub inspector: PanelRequest,
    // Запрос высоты нижней панели таймлайна.
    pub timeline: PanelRequest,
}

// Реализация значения по умолчанию: ничего не настроено, всё считает авто-режим.
impl Default for PanelRequests {
    // Возвращаем запросы «везде авто».
    fn default() -> Self {
        // Ни одна панель не настраивалась пользователем.
        Self {
            // Библиотека считается по доле окна.
            library: PanelRequest::Auto,
            // Инспектор получает остаток ширины.
            inspector: PanelRequest::Auto,
            // Таймлайн получает остаток высоты.
            timeline: PanelRequest::Auto,
        }
    }
}

// Реализация разбора запросов в конкретные размеры.
impl PanelRequests {
    // Превращаем запросы в размеры: `Auto` берёт значение авто-режима, `Fixed` — своё.
    fn resolve(self, auto: PanelSizes) -> PanelSizes {
        // Каждая ось решается независимо: пользователь мог двигать только одну кромку.
        PanelSizes {
            // Ширина библиотеки.
            library: resolve_axis(self.library, auto.library),
            // Ширина панели свойств.
            inspector: resolve_axis(self.inspector, auto.inspector),
            // Высота таймлайна.
            timeline: resolve_axis(self.timeline, auto.timeline),
        }
    }
}

// Готовый план компоновки: что просить у панелей и что они не смогут отнять у центра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelPlan {
    // Размеры, которые панели получают в этом кадре.
    pub sizes: PanelSizes,
    // Допустимый диапазон ширины левой панели.
    pub library: Rangef,
    // Допустимый диапазон ширины правой панели.
    pub inspector: Rangef,
    // Допустимый диапазон высоты таймлайна.
    pub timeline: Rangef,
    // Размер, который остаётся центральной зоне под превью.
    pub center: Vec2,
}

// Реализация расчёта плана компоновки.
impl PanelPlan {
    // Считаем план для текущего размера окна.
    // `requested` — что просили для панелей: авто-режим или размер, заданный пользователем раньше;
    // оба варианта приводятся к пределам.
    // `visible` — какие панели показаны: скрытая панель места не занимает.
    pub fn for_window(
        window: Vec2,
        layout: &LayoutConfig,
        requested: PanelRequests,
        visible: PanelVisibility,
    ) -> Self {
        // Авто-режим считается до пределов: правило эталона отдельно от защиты центра.
        let requested = requested.resolve(auto_panel_sizes(window, layout));
        // Считаем, сколько места центр получает по горизонтали.
        let center_width = center_width_for(window.x, layout);
        // Считаем, сколько места центр получает по вертикали.
        let center_height = center_height_for(window.y, layout);
        // Считаем нижний предел ширины левой панели: в крошечном окне он уступает центру.
        let library_floor = share_floor(
            layout.min_library_width,
            window.x,
            LayoutConfig::SIDE_MIN_SHARE,
        );
        // Считаем нижний предел ширины правой панели тем же правилом.
        let inspector_floor = share_floor(
            layout.min_inspector_width,
            window.x,
            LayoutConfig::SIDE_MIN_SHARE,
        );
        // Считаем нижний предел высоты таймлайна: у него своя доля высоты окна.
        let timeline_floor = share_floor(
            layout.min_timeline_height,
            window.y,
            LayoutConfig::TIMELINE_MIN_SHARE,
        );
        // Скрытая правая панель не отнимает места у левой: её минимум не учитываем.
        let inspector_reserve = if visible.inspector {
            inspector_floor
        } else {
            0.0
        };
        // Верхний предел левой панели оставляет место центру и соседу.
        let library_ceiling = (window.x - center_width - inspector_reserve)
            .max(library_floor)
            .max(0.0);
        // Приводим запрошенную ширину библиотеки к её пределам.
        let library = requested.library.clamp(library_floor, library_ceiling);
        // Скрытая панель места не занимает: её размер равен нулю.
        let library = if visible.library { library } else { 0.0 };
        // Скрытая панель не имеет и пределов: тянуть её некому.
        let library_ceiling = if visible.library {
            library_ceiling
        } else {
            0.0
        };
        // Минимум скрытой панели тоже равен нулю.
        let library_floor = if visible.library { library_floor } else { 0.0 };
        // Верхний предел правой панели считается по уже принятой ширине левой:
        // иначе обе панели могли бы одновременно дойти до максимума и съесть центр.
        let inspector_ceiling = (window.x - center_width - library)
            .max(inspector_floor)
            .max(0.0);
        // Приводим запрошенную ширину панели свойств к её пределам.
        let inspector = requested
            .inspector
            .clamp(inspector_floor, inspector_ceiling);
        // Скрытая панель места не занимает: её размер равен нулю.
        let inspector = if visible.inspector { inspector } else { 0.0 };
        // Скрытая панель не имеет и пределов.
        let inspector_ceiling = if visible.inspector {
            inspector_ceiling
        } else {
            0.0
        };
        // Минимум скрытой панели тоже равен нулю.
        let inspector_floor = if visible.inspector {
            inspector_floor
        } else {
            0.0
        };
        // Верхний предел таймлайна оставляет центру минимальную высоту.
        let timeline_ceiling =
            (window.y - layout.top_bar_height - layout.status_bar_height - center_height)
                .max(timeline_floor)
                .max(0.0);
        // Приводим запрошенную высоту таймлайна к её пределам.
        let timeline = requested.timeline.clamp(timeline_floor, timeline_ceiling);
        // Скрытый таймлайн места не занимает: центр получает всю высоту.
        let timeline = if visible.timeline { timeline } else { 0.0 };
        // Скрытый таймлайн не имеет и пределов.
        let timeline_ceiling = if visible.timeline {
            timeline_ceiling
        } else {
            0.0
        };
        // Минимум скрытого таймлайна тоже равен нулю.
        let timeline_floor = if visible.timeline {
            timeline_floor
        } else {
            0.0
        };
        // Отдаём план: размеры, пределы для перетаскивания и остаток центру.
        Self {
            // Размеры панелей этого кадра.
            sizes: PanelSizes {
                // Ширина библиотеки.
                library,
                // Ширина панели свойств.
                inspector,
                // Высота таймлайна.
                timeline,
            },
            // Пределы левой панели: кромка не даст увести её за них.
            library: Rangef::new(library_floor, library_ceiling),
            // Пределы правой панели.
            inspector: Rangef::new(inspector_floor, inspector_ceiling),
            // Пределы таймлайна.
            timeline: Rangef::new(timeline_floor, timeline_ceiling),
            // Остаток окна после панелей: ширина по горизонтали, высота по вертикали.
            center: Vec2::new(
                // Ширина центра после показанных боковых панелей.
                window.x - library - inspector,
                // Высота центра после шапки, статуса и таймлайна.
                window.y - layout.top_bar_height - layout.status_bar_height - timeline,
            ),
        }
    }

    // Отдаём пределы панели по её имени.
    pub fn range(&self, panel: crate::workspace::settings::PanelId) -> Rangef {
        // Выбираем пределы нужной панели.
        match panel {
            // Пределы левой библиотеки.
            crate::workspace::settings::PanelId::Library => self.library,
            // Пределы правой панели свойств.
            crate::workspace::settings::PanelId::Inspector => self.inspector,
            // Пределы таймлайна.
            crate::workspace::settings::PanelId::Timeline => self.timeline,
        }
    }

    // Отдаём размер панели по её имени.
    pub fn size(&self, panel: crate::workspace::settings::PanelId) -> f32 {
        // Выбираем размер нужной панели.
        match panel {
            // Ширина библиотеки.
            crate::workspace::settings::PanelId::Library => self.sizes.library,
            // Ширина панели свойств.
            crate::workspace::settings::PanelId::Inspector => self.sizes.inspector,
            // Высота таймлайна.
            crate::workspace::settings::PanelId::Timeline => self.sizes.timeline,
        }
    }
}

// Берём размер оси: пользовательский, если он есть, иначе значение авто-режима.
fn resolve_axis(request: PanelRequest, auto: f32) -> f32 {
    // Разбираем запрос по смыслу, а не по «магическому» числу.
    match request {
        // Пользователь кромку не двигал.
        PanelRequest::Auto => auto,
        // Пользователь задал размер: он и остаётся.
        PanelRequest::Fixed(size) => size,
    }
}

// Считаем ширину центральной зоны: целевая ширина, но не больше доли узкого окна.
fn center_width_for(window_width: f32, layout: &LayoutConfig) -> f32 {
    // Берём долю окна и держим её между жёстким минимумом и целевой шириной.
    (window_width * LayoutConfig::CENTER_SHARE).clamp(
        // Ниже жёсткого минимума превью перестаёт читаться.
        layout.min_center_width,
        // Выше целевой ширины центру не нужно: остальное отдаётся панелям.
        LayoutConfig::TARGET_CENTER_WIDTH,
    )
}

// Считаем высоту центральной зоны: целевая высота, но не больше доли низкого окна.
fn center_height_for(window_height: f32, layout: &LayoutConfig) -> f32 {
    // Берём долю окна и держим её между жёстким минимумом и целевой высотой.
    (window_height * LayoutConfig::CENTER_SHARE).clamp(
        // Ниже жёсткого минимума превью перестаёт читаться.
        layout.min_center_height,
        // Выше целевой высоты центру не нужно: остальное отдаётся таймлайну.
        LayoutConfig::TARGET_CENTER_HEIGHT,
    )
}

// Считаем нижний предел панели: настроенный минимум, но не больше доли окна.
// Доля нужна для крошечных окон: иначе сумма минимумов сжала бы центр в ноль.
fn share_floor(configured: f32, window: f32, share: f32) -> f32 {
    // Берём меньшее из настроенного минимума и доли окна, но не отрицательное число.
    configured.min(window * share).max(0.0)
}
