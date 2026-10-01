//! Тесты перехода с формата 1 (фиксированные пиксели) на формат 2 (авто-режим по долям окна).
//!
//! Проверяется путь «файл на диске → загрузка владельцем → запись»: именно так пользователь
//! со старой компоновкой встречает новую версию приложения.

// Импортируем всё из родительского модуля рабочего пространства.
use super::*;
// Импортируем геометрию окна: загрузка принимает её для стартовых значений.
use crate::config::LayoutConfig;
// Импортируем временный каталог: настоящий файл настроек тест не трогает.
use crate::test_support::TempDir;

// Файл версии 1 со всеми размерами, скрытой библиотекой и выбранным масштабом.
const LEGACY_FILE: &str = "\
version = 1
scale = \"125\"
library_width = 520.0
library_visible = false
inspector_width = 320.0
inspector_visible = true
timeline_height = 268.0
timeline_visible = true
pause_on_scrub = false
";

// Старые размеры сбрасываются в авто-режим, остальные настройки пользователя сохраняются.
#[test]
fn legacy_file_keeps_user_preferences_and_drops_pixel_sizes() {
    // Разбираем файл версии 1.
    let settings = store::decode(LEGACY_FILE).expect("файл версии 1 обязан читаться");
    // Размеры вернулись к авто-режиму: старый файл не отличал выбор пользователя от умолчания.
    assert_eq!(settings.library_width, None);
    assert_eq!(settings.inspector_width, None);
    assert_eq!(settings.timeline_height, None);
    // Настройки, которые пользователь выбирал осознанно, не потеряны.
    assert_eq!(settings.scale, UiScale::Percent125);
    assert!(
        !settings.library_visible,
        "скрытая библиотека осталась скрытой"
    );
    assert!(!settings.pause_on_scrub);
    // Настройки уже в текущем формате: следующая запись получит новую версию.
    assert_eq!(settings.version, settings::WORKSPACE_FORMAT_VERSION);
}

// Недопустимый размер в старом файле не отвергает файл: размеры всё равно отбрасываются.
#[test]
fn legacy_file_with_impossible_size_is_migrated_not_rejected() {
    // Нулевая ширина раньше давала отказ, но теперь это значение просто не читается.
    let settings = store::decode("version = 1\ninspector_width = 0.0\nscale = \"150\"\n")
        .expect("размеры версии 1 отбрасываются до проверки значений");
    // Размер сброшен, остальное на месте.
    assert_eq!(settings.inspector_width, None);
    assert_eq!(settings.scale, UiScale::Percent150);
}

// Через настоящий файл: загрузка принимает старый файл, а запись превращает его в новый формат.
#[test]
fn loading_a_legacy_file_then_saving_writes_the_current_format() {
    // Кладём старый файл туда, где владелец ищет настройки.
    let directory = TempDir::new("workspace-legacy-migration");
    let path = directory.file(store::FILE_NAME);
    std::fs::write(&path, LEGACY_FILE).expect("тестовый файл должен записаться");
    let layout = LayoutConfig::default();
    // Владелец загружает настройки: файл принят, а не отвергнут с жалобой пользователю.
    let mut workspace = Workspace::load(WorkspaceStore::at(path.clone()), &layout);
    assert_eq!(
        workspace.take_new_complaint(),
        None,
        "миграция не должна ругаться на файл"
    );
    assert_eq!(workspace.settings().library_width, None);
    assert_eq!(workspace.settings().scale, UiScale::Percent125);
    // Пользователь двигает таймлайн: с этого момента размер явный и попадает в файл.
    let ctx = eframe::egui::Context::default();
    let plan = workspace.plan(eframe::egui::Vec2::new(1360.0, 780.0), &layout);
    workspace.observe_size(PanelId::Timeline, plan.sizes.timeline + 40.0, &plan, &ctx);
    workspace.flush();
    // Файл переписан в текущем формате: версия 2, без размеров, которых пользователь не задавал.
    let text = std::fs::read_to_string(&path).expect("файл настроек должен читаться");
    assert!(text.contains("version = 2"), "{text}");
    assert!(
        text.contains("timeline_height"),
        "явный размер обязан сохраниться: {text}"
    );
    assert!(
        !text.contains("library_width"),
        "авто-размер не пишется: {text}"
    );
    assert!(
        !text.contains("inspector_width"),
        "авто-размер не пишется: {text}"
    );
}
