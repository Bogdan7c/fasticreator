//! Тесты библиотеки: очередь импорта, карточки и состояния списка.
//! Здесь проверяются правила самой библиотеки — без окна и без документа монтажа.

// Импортируем всё из родительского модуля библиотеки.
use super::*;
use crate::test_support::DirectEdits;
// Импортируем точное время: длительность источника — время документа.
use crate::model::time::Time;
// Импортируем вид материала и документ: карточки берутся из настоящего документа.
use crate::model::media::MediaKind;
use crate::model::project::Project;
use crate::model::settings::ProjectSettings;
// Импортируем путь материала: очередь работает с файлами.
use crate::media::MediaPath;

// Собираем путь теста.
fn path(name: &str) -> MediaPath {
    // Путь задаётся прямо: очередь работает с готовыми путями.
    MediaPath::new(&format!("/media/{name}")).expect("путь теста не пустой")
}

// Ставим файлы в очередь и возвращаем их идентификаторы.
fn enqueue(imports: &mut ImportQueue, names: &[&str]) -> Vec<ImportId> {
    // Пути собираются из имён файлов.
    let paths: Vec<MediaPath> = names.iter().map(|name| path(name)).collect();
    // Буфер идентификаторов заполняется очередью.
    let mut ids = Vec::new();
    imports.enqueue(paths.iter(), |_| false, &mut ids);
    // Отдаём выданные идентификаторы.
    ids
}

// Считаем строки, которые ещё ждут очереди на разбор.
fn queued(imports: &ImportQueue) -> usize {
    // Состояние строки говорит, ждёт она очереди или уже разбирается.
    imports.jobs().iter().filter(|job| job.is_queued()).count()
}

// Документ с одним источником: карточки берутся из настоящего документа.
fn document_with_source() -> Project {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Источник без пути: файл за ним ещё не закреплён.
    let _ = project
        .add_media_source("Interview.mp4", MediaKind::Video, seconds(12.0))
        .expect("источник теста добавляется");
    // Отдаём документ.
    project
}

// Собираем время документа из секунд.
fn seconds(value: f64) -> Time {
    // Тестовое время конечно, поэтому перевод не может отказать.
    Time::try_from_secs_f64(value).expect("тестовое время конечно")
}

// Проверяем, что очередь различает ожидание, разбор и отказ.
#[test]
fn queue_states_follow_the_work() {
    // Очередь с одним файлом.
    let mut imports = ImportQueue::default();
    // Ставим файл и запоминаем его строку.
    let ids = enqueue(&mut imports, &["clip.mp4"]);
    let id = ids[0];
    // Файл ждёт очереди, и очередь считает это работой.
    assert!(imports.has_work());
    assert_eq!(queued(&imports), 1);
    // Строка не ждёт отказа и не несёт запроса.
    assert!(imports.get(id).expect("строка есть").failure().is_none());
    assert!(imports.get(id).expect("строка есть").request().is_none());
    // Ставим строку на разбор: работа продолжается.
    imports.mark_probing(id, crate::media::RequestId::of_test(7));
    assert!(imports.has_work());
    assert_eq!(queued(&imports), 0);
    // Отказ виден на строке и назван причиной.
    imports.mark_failed(id, crate::media::MediaFailure::DecodeFailed);
    assert_eq!(
        imports.get(id).expect("строка есть").failure(),
        Some(crate::media::MediaFailure::DecodeFailed)
    );
    // Отказавшая строка работой не считается: она ждёт решения пользователя.
    assert!(!imports.has_work());
    // Повтор возвращает её в очередь.
    assert!(imports.retry(id));
    assert!(imports.has_work());
}

// Проверяем, что повтор принимается только у отказавшей строки.
#[test]
fn retry_takes_only_failed_rows() {
    // Очередь с одним файлом.
    let mut imports = ImportQueue::default();
    // Строка ждёт очереди: повторять нечего.
    let id = enqueue(&mut imports, &["clip.mp4"])[0];
    assert!(!imports.retry(id));
    // Чужой идентификатор не принимается.
    assert!(!imports.retry(ImportId::from_value(999)));
}

// Проверяем, что ответ медиасервиса находит свою строку по запросу.
#[test]
fn request_finds_its_import_row() {
    // Очередь с двумя файлами.
    let mut imports = ImportQueue::default();
    // Обе строки уходят на разбор с разными запросами.
    let ids = enqueue(&mut imports, &["first.mp4", "second.mp4"]);
    imports.mark_probing(ids[0], crate::media::RequestId::of_test(1));
    imports.mark_probing(ids[1], crate::media::RequestId::of_test(2));
    // Ответ на второй запрос относится ко второй строке.
    assert_eq!(
        imports.find_by_request(crate::media::RequestId::of_test(2)),
        Some(ids[1])
    );
    // Неизвестный запрос строки не находит.
    assert!(
        imports
            .find_by_request(crate::media::RequestId::of_test(9))
            .is_none()
    );
}

// Проверяем, что библиотека показывает источники документа, а не выдуманный каталог.
#[test]
fn cards_come_from_the_document() {
    // Документ с одним источником.
    let document = document_with_source();
    // Пустая очередь импорта.
    let imports = ImportQueue::default();
    // Буфер адресов карточек.
    let mut cards = Vec::new();
    // Собираем карточки вкладки медиа.
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &LibraryQuery::default(),
        &[],
        &mut cards,
    );
    // В библиотеке ровно один адрес — источник документа.
    assert_eq!(cards.len(), 1);
    // Факты карточки берутся у источника.
    let card = resolve_card(cards[0], &document, &imports, &[]).expect("карточка есть");
    assert_eq!(card.name, "Interview.mp4");
    assert_eq!(card.kind, super::CardKind::Media(MediaKind::Video));
    assert_eq!(card.duration, Some(seconds(12.0)));
    // Источник без пути доступен: недоступность называет поток работы с файлом, а не отсутствие
    // пути само по себе — так выглядят материалы наборов данных.
    assert_eq!(card.state, CardState::Ready);
    // Когда файл признан недоступным, карточка это показывает.
    let offline = resolve_card(
        cards[0],
        &document,
        &imports,
        &[card
            .media()
            .expect("у карточки источника есть идентификатор")],
    )
    .expect("карточка есть");
    assert_eq!(offline.state, CardState::Offline);
    assert!(offline.state.is_usable());
    // Вкладка звука тот же источник не показывает: это видеоматериал.
    collect_cards(
        &document,
        &imports,
        LibraryTab::Audio,
        &LibraryQuery::default(),
        &[],
        &mut cards,
    );
    assert!(cards.is_empty());
    // Вкладка эффектов пуста: её содержимое придёт на шаге 17, и файл за пресет не выдаётся.
    collect_cards(
        &document,
        &imports,
        LibraryTab::Effects,
        &LibraryQuery::default(),
        &[],
        &mut cards,
    );
    assert!(cards.is_empty());
}

// Проверяем, что незавершённый импорт виден в списке и не имеет длительности.
#[test]
fn pending_import_is_a_card_without_duration() {
    // Пустой документ: источников в нём нет.
    let document = Project::new(ProjectSettings::default());
    // Очередь с одним файлом, который уже разбирается.
    let mut imports = ImportQueue::default();
    let id = enqueue(&mut imports, &["Voice.wav"])[0];
    imports.mark_probing(id, crate::media::RequestId::of_test(3));
    // Буфер адресов карточек.
    let mut cards = Vec::new();
    // Собираем карточки вкладки медиа: незавершённый файл виден и там.
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &LibraryQuery::default(),
        &[],
        &mut cards,
    );
    // В библиотеке одна карточка незавершённого импорта.
    assert_eq!(cards.len(), 1);
    // Факты карточки: имя файла, состояние разбора и отсутствие длительности.
    let card = resolve_card(cards[0], &document, &imports, &[]).expect("карточка есть");
    assert_eq!(card.name, "Voice.wav");
    assert_eq!(card.state, CardState::Probing);
    assert_eq!(card.duration, None);
    // В монтаж такая карточка пока не годится: источника в документе ещё нет.
    assert!(!card.state.is_usable());
    assert_eq!(card.media(), None);
    assert_eq!(card.import(), Some(id));
}

// Проверяем, что поиск и фильтр убирают карточки, но не сбивают порядок выбранного вида.
#[test]
fn search_and_filter_narrow_the_list() {
    // Документ с двумя источниками: видео и звук.
    let mut document = Project::new(ProjectSettings::default());
    let _ = document
        .add_media_source("Interview.mp4", MediaKind::Video, seconds(12.0))
        .expect("видеоисточник добавляется");
    let _ = document
        .add_media_source("Music.wav", MediaKind::Audio, seconds(30.0))
        .expect("звуковой источник добавляется");
    // Пустая очередь импорта.
    let imports = ImportQueue::default();
    // Буфер адресов карточек.
    let mut cards = Vec::new();
    // Фильтр звука оставляет только звуковой материал.
    let query = LibraryQuery {
        // Фильтр по типу.
        filter: CardFilter::Audio,
        // Остальные настройки по умолчанию.
        ..LibraryQuery::default()
    };
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    assert_eq!(cards.len(), 1);
    // Поиск по имени оставляет только совпавший файл.
    let query = LibraryQuery {
        // Ищем фрагмент имени в другом регистре.
        search: "INTERVIEW".to_string(),
        // Остальные настройки по умолчанию.
        ..LibraryQuery::default()
    };
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    assert_eq!(cards.len(), 1);
    assert_eq!(
        resolve_card(cards[0], &document, &imports, &[])
            .expect("карточка есть")
            .name,
        "Interview.mp4"
    );
    // Несовпадающий поиск даёт пустой список — это состояние «ничего не найдено».
    let query = LibraryQuery {
        // Ищем то, чего в библиотеке нет.
        search: "nothing-like-this".to_string(),
        // Остальные настройки по умолчанию.
        ..LibraryQuery::default()
    };
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    assert!(cards.is_empty());
}

// Проверяем порядок по имени и по длительности.
#[test]
fn sorting_orders_the_cards() {
    // Документ с тремя источниками в порядке добавления.
    let mut document = Project::new(ProjectSettings::default());
    let _ = document
        .add_media_source("zeta.mp4", MediaKind::Video, seconds(4.0))
        .expect("первый источник добавляется");
    let _ = document
        .add_media_source("alpha.mp4", MediaKind::Video, seconds(20.0))
        .expect("второй источник добавляется");
    let _ = document
        .add_media_source("mid.mp4", MediaKind::Video, seconds(9.0))
        .expect("третий источник добавляется");
    // Очередь импорта пуста.
    let imports = ImportQueue::default();
    // Буфер адресов карточек.
    let mut cards = Vec::new();
    // Порядок по имени: список идёт по алфавиту.
    let query = LibraryQuery {
        // Сортировка по имени.
        sort: CardSort::Name,
        // Остальные настройки по умолчанию.
        ..LibraryQuery::default()
    };
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    // Имена карточек идут по алфавиту.
    let names: Vec<&str> = cards
        .iter()
        .map(|key| {
            resolve_card(*key, &document, &imports, &[])
                .expect("карточка есть")
                .name
        })
        .collect();
    assert_eq!(names, ["alpha.mp4", "mid.mp4", "zeta.mp4"]);
    // Порядок по длительности: короткие первыми.
    let query = LibraryQuery {
        // Сортировка по длительности.
        sort: CardSort::Duration,
        // Остальные настройки по умолчанию.
        ..LibraryQuery::default()
    };
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    assert_eq!(
        resolve_card(cards[0], &document, &imports, &[])
            .expect("карточка есть")
            .name,
        "zeta.mp4"
    );
    // Порядок по появлению сохраняет порядок добавления источников.
    let query = LibraryQuery::default();
    collect_cards(
        &document,
        &imports,
        LibraryTab::Media,
        &query,
        &[],
        &mut cards,
    );
    assert_eq!(
        resolve_card(cards[0], &document, &imports, &[])
            .expect("карточка есть")
            .name,
        "zeta.mp4"
    );
    assert_eq!(
        resolve_card(cards[2], &document, &imports, &[])
            .expect("карточка есть")
            .name,
        "mid.mp4"
    );
}
