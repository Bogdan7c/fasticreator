//! Круговой рейс: документ записывается в файл и возвращается без потерь.
//! Проверки идут по всему документу, а не по отдельным полям: сохранение обязано
//! возвращать тот же проект — с теми же идентификаторами, диапазонами и настройками.

// Импортируем наборы данных: круговой рейс проверяется на всех сценариях.
use crate::model::fixtures::FixtureId;
// Импортируем идентификаторы: они обязаны пережить запись и чтение.
use crate::model::ids::{ClipId, LinkGroupId, MarkerId, MediaId, TrackId};
// Импортируем документ: по нему сверяются связи клипов.
use crate::model::project::Project;
// Импортируем точное время: маркеры ставятся на точное время.
use crate::model::time::Time;
// Импортируем разбор файла: он живёт в подмодуле чтения.
use crate::project_file::read::decode;
// Импортируем печать файла: она живёт в подмодуле записи.
use crate::project_file::write::encode;

// Импортируем общие средства тестов: документ набора и документ с путём к файлу.
use crate::test_support::{fixture_project, project_with_asset_path};

// Проверяем, что каждый набор данных возвращается из файла без изменений.
#[test]
// Тест кругового рейса всех наборов.
fn every_fixture_survives_round_trip() {
    // Перебираем все наборы данных.
    for id in FixtureId::ALL {
        // Собираем документ набора.
        let project = fixture_project(id);
        // Печатаем файл проекта.
        let bytes = encode(&project).expect("документ набора должен записываться");
        // Читаем файл обратно.
        let restored = decode(&bytes).expect("файл набора должен читаться");
        // Документ обязан совпасть целиком: содержимое, настройки и счётчик идентификаторов.
        assert_eq!(restored, project, "набор {} пострадал", id.token());
    }
}

// Проверяем, что идентификаторы дорожек и клипов переживают запись и чтение.
#[test]
// Тест устойчивости идентификаторов.
fn identifiers_survive_round_trip() {
    // Собираем документ набора.
    let project = fixture_project(FixtureId::Demo);
    // Запоминаем номера дорожек и клипов.
    let track_ids: Vec<TrackId> = project.tracks().iter().map(|track| track.id()).collect();
    // Запоминаем номера клипов по всем дорожкам.
    let clip_ids: Vec<ClipId> = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
        .collect();
    // Возвращаем документ из файла.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Номера дорожек остались прежними.
    assert_eq!(
        restored
            .tracks()
            .iter()
            .map(|track| track.id())
            .collect::<Vec<_>>(),
        track_ids
    );
    // Номера клипов остались прежними.
    assert_eq!(
        restored
            .tracks()
            .iter()
            .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
            .collect::<Vec<_>>(),
        clip_ids
    );
}

// Проверяем, что прочитанный документ продолжает нумерацию, а не начинает её заново.
#[test]
// Тест продолжения нумерации после чтения.
fn new_objects_get_free_identifiers_after_reading() {
    // Возвращаем документ из файла.
    let project = fixture_project(FixtureId::Demo);
    // Читаем его обратно.
    let mut restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Самое большое занятое значение среди клипов документа до правки.
    let highest_clip_id = restored
        .tracks()
        .iter()
        .flat_map(|track| track.clips().iter().map(|clip| clip.id().value()))
        .max()
        // Набор данных содержит клипы: иначе тест бессмысленен.
        .expect("в наборе данных должны быть клипы");
    // Новая дорожка получает свободный номер.
    let new_track = restored.add_track(crate::model::project::TrackKind::Audio, "A9");
    // Номер дорожки не повторяет прежние номера документа.
    assert!(new_track.value() > highest_clip_id);
}

// Проверяем, что настройки проекта возвращаются точно: вертикальный проект сохраняет размер кадра.
#[test]
// Тест настроек вертикального проекта.
fn settings_survive_round_trip() {
    // Собираем вертикальный набор.
    let project = fixture_project(FixtureId::Vertical);
    // Запоминаем настройки до записи.
    let settings = project.settings();
    // Возвращаем документ из файла.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Настройки совпали полностью: размер кадра, частота кадров и звук.
    assert_eq!(restored.settings(), settings);
    // Частота кадров не потеряла точность.
    assert_eq!(
        restored.settings().frame_rate().ratio(),
        settings.frame_rate().ratio()
    );
    // Размер кадра не потерял размеры.
    assert_eq!(restored.settings().frame_size(), settings.frame_size());
}

// Проверяем, что маркеры линейки возвращаются из файла вместе с подписями.
#[test]
// Тест маркеров.
fn markers_survive_round_trip() {
    // Собираем документ и ставим два маркера на разных секундах.
    let mut project = fixture_project(FixtureId::Demo);
    // Ставим маркер на первой секунде.
    let first = project
        .add_marker(Time::try_from_secs_f64(1.0).unwrap())
        .expect("маркер должен ставиться");
    // Ставим маркер на второй секунде.
    let second = project
        .add_marker(Time::try_from_secs_f64(2.0).unwrap())
        .expect("маркер должен ставиться");
    // Даём первому маркеру имя: подпись принадлежит документу.
    project
        .rename_marker(first, "  Chorus  ")
        .expect("имя маркера принимается");
    // Возвращаем документ из файла.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Маркеры совпали вместе с номерами.
    assert_eq!(
        restored
            .markers()
            .iter()
            .map(|marker| (marker.id(), marker.at()))
            .collect::<Vec<(MarkerId, Time)>>(),
        vec![
            (first, Time::try_from_secs_f64(1.0).unwrap()),
            (second, Time::try_from_secs_f64(2.0).unwrap()),
        ]
    );
    // Имя маркера вернулось без лишних пробелов, а у второго подписи нет.
    assert_eq!(
        restored
            .markers()
            .iter()
            .map(|marker| marker.name())
            .collect::<Vec<Option<&str>>>(),
        vec![Some("Chorus"), None]
    );
}

// Проверяем, что связь клипов возвращается из файла: пара остаётся парой.
#[test]
// Тест связи клипов.
fn clip_links_survive_round_trip() {
    // Собираем документ смешанного типа: в наборе ролик связан со своим голосом.
    let project = fixture_project(FixtureId::MixedMedia);
    // Возвращаем документ из файла.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Метки связи клипов до записи и после чтения совпадают по клипам.
    let links = |project: &Project| {
        // Собираем пары «клип — метка связи» по всем дорожкам.
        project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .map(|clip| (clip.id(), clip.link()))
            .collect::<Vec<(ClipId, Option<LinkGroupId>)>>()
    };
    assert_eq!(links(&restored), links(&project));
    // Связь непустая: иначе тест проверял бы пустой документ.
    assert!(links(&project).iter().any(|(_, link)| link.is_some()));
    // Связанная пара восстанавливается тем же запросом, что и до сохранения.
    let (first, _) = links(&project)
        .into_iter()
        .find(|(_, link)| link.is_some())
        .expect("в наборе есть связанный клип");
    assert_eq!(
        restored.linked_partners(first),
        project.linked_partners(first)
    );
}

// Проверяем, что путь к файлу материала возвращается из файла проекта.
#[test]
// Тест пути источника.
fn asset_path_survives_round_trip() {
    // Собираем документ с путём к файлу материала.
    let project = project_with_asset_path("/media/clips/concert.mp4");
    // Возвращаем документ из файла.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Путь остался прежним.
    assert_eq!(
        restored
            .media_source(MediaId::from_value(1))
            .expect("источник должен быть в документе")
            .asset_path(),
        Some("/media/clips/concert.mp4")
    );
}
