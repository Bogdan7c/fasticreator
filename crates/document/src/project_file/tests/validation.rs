//! Проверки при чтении файла: повреждённый и недопустимый файл документом не становится.
//! Каждая проверка портит ровно одно поле готового файла и убеждается, что разбор отказал.

// Импортируем разбор JSON: тесты портят одно поле готового файла.
use serde_json::{Value, json};

// Импортируем причину отказа модели.
use crate::model::error::ModelError;
// Импортируем набор данных: файл берётся из настоящего документа.
use crate::model::fixtures::FixtureId;
// Импортируем ошибку keyframe-инварианта: повреждённый файл обязан назвать её точно.
use crate::model::keyframe::KeyframeError;
// Импортируем виды идентификаторов.
use crate::model::ids::IdKind;
// Импортируем причину отказа маркеров.
use crate::model::marker::MarkerOpError;
// Импортируем причину отказа монтажа.
use crate::model::project::ClipOpError;
// Импортируем причину отказа сборки документа.
use crate::model::project::restore::RestoreError;
// Импортируем причину отказа чтения.
use crate::project_file::LoadError;
// Импортируем разбор файла: он живёт в подмодуле чтения.
use crate::project_file::read::decode;
// Импортируем имена полей формата и константы версии.
use crate::project_file::schema::{FORMAT_NAME, FORMAT_VERSION};
// Импортируем печать файла: она живёт в подмодуле записи.
use crate::project_file::write::encode;

// Импортируем общие средства тестов: документ набора данных.
use crate::test_support::fixture_project;

// Готовим файл демо-набора как свободное дерево значений.
fn demo_file() -> Value {
    // Собираем документ набора данных.
    let project = fixture_project(FixtureId::Demo);
    // Печатаем файл так же, как это делает сохранение.
    let bytes = encode(&project).expect("документ набора должен записываться");
    // Разбираем текст в дерево значений: поля можно менять по имени.
    serde_json::from_slice(&bytes).expect("файл обязан быть JSON")
}

// Превращаем изменённое дерево значений обратно в байты и разбираем их как проект.
fn decode_mutated(value: &Value) -> Result<crate::model::project::Project, LoadError> {
    // Печатаем изменённый файл.
    let bytes = serde_json::to_vec(value).expect("дерево значений должно печататься");
    // Разбираем его как файл проекта.
    decode(&bytes)
}

// Проверяем, что обрезанный файл отклоняется с позицией повреждения.
#[test]
// Тест обрезанного файла.
fn truncated_file_is_rejected() {
    // Берём готовый файл и обрезаем его вдвое.
    let bytes = encode(&fixture_project(FixtureId::Demo)).expect("файл должен печататься");
    // Разбор обязан отказать из-за незакрытой структуры.
    match decode(&bytes[..bytes.len() / 2]) {
        // Причина отказа сообщает место повреждения.
        Err(LoadError::Malformed { line, .. }) => assert!(line > 0),
        // Любой другой исход означает, что повреждение не замечено.
        other => panic!("ожидался отказ разбора, получено {other:?}"),
    }
}

// Проверяем, что пустой файл отклоняется.
#[test]
// Тест пустого файла.
fn empty_file_is_rejected() {
    // Пустой файл не является проектом.
    assert!(matches!(decode(b""), Err(LoadError::Malformed { .. })));
}

// Проверяем, что файл другого формата узнаётся и отклоняется.
#[test]
// Тест чужого формата.
fn foreign_format_is_rejected() {
    // Файл чужого приложения не читается как проект.
    let bytes = serde_json::to_vec(&json!({
        // Имя чужого формата.
        "format": "other-editor-project",
        // Версия чужого формата.
        "version": 1,
        // Тело чужого файла разбирать не нужно.
        "project": {},
    }))
    .expect("чужой файл должен печататься");
    // Разбор обязан назвать чужой формат.
    assert_eq!(
        decode(&bytes),
        Err(LoadError::NotAProjectFile {
            found: "other-editor-project".to_string(),
        })
    );
}

// Проверяем, что файл новой версии отклоняется до разбора тела.
#[test]
// Тест неподдерживаемой версии.
fn newer_version_is_rejected() {
    // Версия новее нашей не читается.
    let bytes = serde_json::to_vec(&json!({
        // Наше имя формата.
        "format": FORMAT_NAME,
        // Версия из будущего.
        "version": FORMAT_VERSION + 1,
        // Тело нового формата приложение разбирать не умеет.
        "project": {},
    }))
    .expect("файл новой версии должен печататься");
    // Разбор обязан сообщить обе версии.
    assert_eq!(
        decode(&bytes),
        Err(LoadError::UnsupportedVersion {
            found: FORMAT_VERSION + 1,
            supported: FORMAT_VERSION,
        })
    );
}

// Проверяем, что файл без номера версии отклоняется.
#[test]
// Тест версии без номера.
fn version_without_number_is_rejected() {
    // Файл нашего формата без версии читать нельзя.
    let bytes = serde_json::to_vec(&json!({
        // Наше имя формата.
        "format": FORMAT_NAME,
        // Тело проекта.
        "project": {},
    }))
    .expect("файл должен печататься");
    // Ноль означает «версии нет».
    assert_eq!(
        decode(&bytes),
        Err(LoadError::UnsupportedVersion {
            found: 0,
            supported: FORMAT_VERSION,
        })
    );
}

// Проверяем, что два объекта с одним номером отклоняются.
#[test]
// Тест повторяющегося номера.
fn duplicate_id_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Забираем номер первого источника.
    let source_id = value["project"]["sources"][0]["id"].clone();
    // Он нужен тесту как число: сравнивать будем с ним.
    let source_value = source_id.as_u64().expect("номер источника — число");
    // Ставим этот же номер первой дорожке.
    value["project"]["tracks"][0]["id"] = source_id;
    // Разбор обязан назвать вид объекта, который занял чужой номер.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Restore(RestoreError::DuplicateId {
            kind: IdKind::Track,
            value: source_value,
        }))
    );
}

// Проверяем, что клип с оборванной ссылкой отклоняется.
#[test]
// Тест оборванной ссылки.
fn dangling_reference_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку с медиаклипом.
    let clip = first_media_clip(&mut value);
    // Ставим ссылку на источник, которого в документе нет.
    clip["content"]["source"] = json!(9_999);
    // Разбор обязан сообщить об отсутствующем источнике.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Restore(RestoreError::ClipRejected(
            ClipOpError::MediaSourceNotFound
        )))
    );
}

// Проверяем, что пустой интервал клипа отклоняется.
#[test]
// Тест пустого интервала.
fn empty_range_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку с медиаклипом.
    let clip = first_media_clip(&mut value);
    // Конец интервала делаем равным началу.
    let start = clip["timeline"]["start_ticks"].clone();
    clip["timeline"]["end_ticks"] = start;
    // Разбор обязан отказать с причиной модели.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::RangeEmpty))
    );
}

// Проверяем, что интервал до нуля отклоняется.
#[test]
// Тест отрицательного начала интервала.
fn negative_range_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку с медиаклипом.
    let clip = first_media_clip(&mut value);
    // Начало интервала уходит до нуля.
    clip["timeline"]["start_ticks"] = json!(-1);
    // Разбор обязан отказать с причиной модели.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::RangeBeforeZero))
    );
}

// Проверяем, что файл не может спрятать ключ за clip-local концом.
#[test]
fn keyframe_after_clip_end_is_rejected() {
    let mut value = demo_file();
    let clip = first_media_clip(&mut value);
    // Диапазон fixture намного короче этой позиции, поэтому ключ не принадлежит клипу.
    clip["keyframes"] = json!({
        "opacity": {
            "interpolation": "linear",
            "keys": [{ "at_ticks": 9_999_999_999_i64, "value": 50.0 }]
        }
    });
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Keyframe(KeyframeError::OutsideClip))
    );
}

// Проверяем, что два ключа одного параметра в одной точке не становятся неоднозначной дорожкой.
#[test]
fn duplicate_keyframe_position_is_rejected() {
    let mut value = demo_file();
    let clip = first_media_clip(&mut value);
    clip["keyframes"] = json!({
        "opacity": {
            "keys": [
                { "at_ticks": 0, "value": 10.0 },
                { "at_ticks": 0, "value": 90.0 }
            ]
        }
    });
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Keyframe(KeyframeError::PositionTaken))
    );
}

// Проверяем, что вырожденный размер кадра отклоняется.
#[test]
// Тест вырожденных настроек.
fn degenerate_frame_size_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Обнуляем ширину кадра.
    value["project"]["settings"]["frame_size"]["width"] = json!(0);
    // Разбор обязан отказать с причиной модели.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::ZeroFrameSize))
    );
}

// Проверяем, что вырожденная geometry исходного видеопотока отклоняется при чтении файла.
#[test]
fn degenerate_source_frame_size_is_rejected() {
    // Берём готовый файл с хотя бы одним source.
    let mut value = demo_file();
    // Добавляем внешний source geometry с нулевой шириной.
    value["project"]["sources"][0]["frame_size"] = json!({
        "width": 0,
        "height": 1920,
    });
    // Разбор обязан отказать той же типизированной причиной размера кадра.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::ZeroFrameSize))
    );
}

// Проверяем, что нулевая скорость клипа отклоняется.
#[test]
// Тест нулевой скорости.
fn zero_speed_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку с медиаклипом.
    let clip = first_media_clip(&mut value);
    // Обнуляем числитель скорости.
    clip["speed"]["numerator"] = json!(0);
    // Разбор обязан отказать с причиной модели.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::InvalidSpeed))
    );
}

// Проверяем, что скорость с нулевым знаменателем отклоняется.
#[test]
// Тест дроби без знаменателя.
fn zero_denominator_speed_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку с медиаклипом.
    let clip = first_media_clip(&mut value);
    // Обнуляем знаменатель скорости.
    clip["speed"]["denominator"] = json!(0);
    // Разбор обязан отказать с причиной модели.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Value(ModelError::ZeroDivisor))
    );
}

// Проверяем, что вид содержимого обязан совпадать с видом дорожки.
#[test]
// Тест несовместимого вида дорожки.
fn text_track_with_media_clip_is_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Находим дорожку, на которой стоит медиаклип.
    let track_index = media_clip_track_index(&value);
    // Меняем вид дорожки на текстовый: медиаклип на ней невозможен.
    value["project"]["tracks"][track_index]["kind"] = json!("text");
    // Разбор обязан отказать из-за несовместимости.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Restore(RestoreError::ClipRejected(
            ClipOpError::TrackKindMismatch
        )))
    );
}

// Проверяем, что два маркера в одном кадре проекта отклоняются.
#[test]
// Тест занятого кадра маркера.
fn markers_in_one_frame_are_rejected() {
    // Берём готовый файл.
    let mut value = demo_file();
    // Ставим два маркера на одно и то же время.
    value["project"]["markers"] = json!([
        // Первый маркер в начале линейки.
        { "id": 900, "at_ticks": 0 },
        // Второй маркер в той же точке.
        { "id": 901, "at_ticks": 0 },
    ]);
    // Разбор обязан отказать из-за занятого кадра.
    assert_eq!(
        decode_mutated(&value),
        Err(LoadError::Restore(RestoreError::MarkerRejected(
            MarkerOpError::DuplicateInFrame
        )))
    );
}

// Находим номер дорожки, на которой стоит медиаклип.
fn media_clip_track_index(value: &Value) -> usize {
    // Перебираем дорожки вместе с их номерами.
    value["project"]["tracks"]
        .as_array()
        .expect("дорожки — список")
        .iter()
        .enumerate()
        // Ищем дорожку, у которой есть медиаклип.
        .find(|(_, track)| {
            track["clips"]
                .as_array()
                .expect("клипы — список")
                .iter()
                .any(|clip| clip["content"]["kind"] == json!("media"))
        })
        // Нам нужен только номер дорожки.
        .map(|(index, _)| index)
        // Набор данных обязан содержать медиаклип: иначе тест бессмысленен.
        .expect("в наборе данных не нашлось дорожки с медиаклипом")
}

// Находим первый медиаклип в дереве файла.
fn first_media_clip(value: &mut Value) -> &mut Value {
    // Перебираем дорожки и их клипы.
    for track in value["project"]["tracks"]
        .as_array_mut()
        .expect("дорожки — список")
    {
        // Перебираем клипы дорожки.
        for clip in track["clips"].as_array_mut().expect("клипы — список") {
            // Медиаклип отличается видом содержимого.
            if clip["content"]["kind"] == json!("media") {
                // Отдаём найденный клип для правки одного поля.
                return clip;
            }
        }
    }
    // Набор данных обязан содержать медиаклип: иначе тест бессмысленен.
    panic!("в наборе данных не нашлось медиаклипа");
}

// Проверяем, что текстовый клип не утверждает в файле фиктивный видеопоток.
#[test]
// Тест контракта потока у текстового клипа.
fn text_clip_does_not_claim_a_stream_in_the_file() {
    // Файл набора смешанных дорожек: в нём есть текстовые клипы.
    let bytes =
        encode(&fixture_project(FixtureId::MixedMedia)).expect("файл набора должен печататься");
    // Разбираем файл в дерево значений.
    let file: Value = serde_json::from_slice(&bytes).expect("файл обязан быть JSON");
    // Считаем текстовые клипы и проверяем их поле потока.
    let mut text_clips = 0;
    // Перебираем дорожки и их клипы.
    for track in file["project"]["tracks"]
        .as_array()
        .expect("дорожки — список")
    {
        // Перебираем клипы дорожки.
        for clip in track["clips"].as_array().expect("клипы — список") {
            // Текстовый клип узнаётся по виду содержимого.
            if clip["content"]["kind"] == json!("text") {
                // Считаем найденный текст: проверка не должна быть пустой.
                text_clips += 1;
                // У текста потока нет: ключ не пишется вовсе, и любое его значение —
                // фикция, включая пустое.
                match clip.get("stream") {
                    // Ключа нет: фиктивного потока файл не утверждает.
                    None => {}
                    // Любое поле потока у текста — фикция.
                    other => panic!("текстовый клип заявляет поток: {other:?}"),
                }
            }
        }
    }
    // Набор действительно содержит текстовые клипы: иначе проверка ничего не доказывает.
    assert!(text_clips > 0, "в наборе есть текстовые клипы");
}

// Проверяем, что источник без единого потока не проходит чтение файла.
#[test]
// Тест пустых потоков источника.
fn source_without_any_stream_is_rejected() {
    // Берём готовый файл и опустошаем потоки источника.
    let mut file = demo_file();
    // Источник без потоков не может дать ни одного клипа.
    file["project"]["sources"][0]["streams"] = json!({ "video": false, "audio": false });
    // Разбор обязан отказать с причиной модели, а не собрать мёртвый источник.
    assert_eq!(
        decode_mutated(&file),
        Err(LoadError::Restore(RestoreError::SourceRejected(
            ModelError::EmptyStreams
        )))
    );
}
