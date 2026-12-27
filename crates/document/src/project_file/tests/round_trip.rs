//! Круговой рейс: документ записывается в файл и возвращается без потерь.
//! Проверки идут по всему документу, а не по отдельным полям: сохранение обязано
//! возвращать тот же проект — с теми же идентификаторами, диапазонами и настройками.

use crate::model::knowledge::Knowledge;
use std::time::SystemTime;

// Импортируем наборы данных: круговой рейс проверяется на всех сценариях.
use crate::model::fixtures::FixtureId;
// Импортируем crop: transform overlay обязан пережить сохранение проекта.
use crate::editor::{DocumentOrigin, EditorCommand};
use crate::model::clip_style::CropInsets;
use crate::model::creative::EffectKind;
use crate::model::keyframe::{
    Bend, Curve, CurveHandle, Easing, KeyframeParameter, OtherWhisker, StyleParameter, Whisker,
};
use crate::model::mask::MaskVector;
use crate::model::project::{PathEdit, PlaceAxes};
use crate::model::text::{
    SubtitleOrigin, TextAlignment, TextColor, TextEdit, TextKind, TextStyle, whole_style,
};
use crate::test_support::Viewer;
// Импортируем идентификаторы: они обязаны пережить запись и чтение.
use crate::model::ids::{ClipId, LinkGroupId, MarkerId, MediaId, TrackId};
// Импортируем вид материала, потоки и описание источника: тест потока собирает документ.
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем документ: по нему сверяются связи клипов.
use crate::model::effects::BuiltInEffect;
use crate::model::project::{ClipContent, ClipSpec, MediaPlace, Project, Speed, TrackKind};
// Импортируем настройки и source geometry: round-trip обязан сохранить разные размеры.
use crate::model::settings::{FrameSize, ProjectSettings};
// Импортируем точное время: маркеры ставятся на точное время.
use crate::model::time::{Time, TimeRange};
// Импортируем разбор файла: он живёт в подмодуле чтения.
use crate::project_file::read::decode;
// Импортируем печать файла: она живёт в подмодуле записи.
use crate::project_file::write::encode;

// Импортируем общие средства тестов: документ набора и документ с путём к файлу.
use crate::test_support::{fixture_project, knob, project_with_asset_path, tuned};

// Проверяем, что каждый набор данных возвращается из файла без изменений.
fn tint(percent: i32) -> EffectKind {
    tuned(BuiltInEffect::Tint, "strength", percent as f32)
}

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

// Проверяем новый transform-контракт: independent scale и crop сохраняются вместе со всем стилем.
#[test]
fn canvas_transform_and_crop_survive_round_trip() {
    let mut project = fixture_project(FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    let mut style = project
        .clip(clip)
        .expect("fixture clip exists")
        .style()
        .clone();
    style.set_uniform_scale(false);
    style.set_scale_axes(135.0, 72.0);
    style.set_crop(CropInsets::new(0.12, 0.08, 0.05, 0.15));
    project
        .set_clip_style(clip, style.clone(), &Knowledge::default())
        .expect("fixture track is editable");
    let restored =
        decode(&encode(&project).expect("project must encode")).expect("project must decode");
    assert_eq!(
        restored.clip(clip).expect("clip survives").style(),
        &style,
        "canvas values use the same persisted style as inspector values"
    );
}

/// Ключи вида и ручек эффекта возвращаются с тем же временем, значением и плавностью.
#[test]
fn animation_survives_round_trip() {
    let mut project = fixture_project(FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let effect = project.add_clip_effect(clip, blur).unwrap();
    let radius = KeyframeParameter::Effect {
        effect,
        key: knob("radius"),
    };
    let handle = |time, value| CurveHandle::new(time, value).unwrap();
    let own_curve = Easing::Curve(Curve {
        start: handle(0.1, 0.7),
        finish: handle(0.3, 1.3),
    });
    let moments = [0.0, 0.5, 1.0].map(|at| Time::try_from_secs_f64(at).unwrap());
    for parameter in [radius, StyleParameter::CropLeft.into()] {
        for (at, value) in moments.into_iter().zip([12.0, 80.0, 40.0]) {
            project
                .set_clip_keyframe(clip, parameter, at, value)
                .unwrap();
        }
        for (at, easing) in moments.into_iter().zip([own_curve, Easing::Hold]) {
            project
                .set_clip_keyframe_easing(clip, parameter, at, easing)
                .unwrap();
        }
    }
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
}

/// Путь со всеми видами точек, точка вращения и раздельные оси возвращаются такими же.
#[test]
fn the_path_and_the_pivot_survive_round_trip() {
    let mut project = fixture_project(FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    let place = MaskVector::new;
    let moments = [0.0, 0.5, 1.0].map(|at| Time::try_from_secs_f64(at).unwrap());
    let points = [
        (place(-300.0, 0.0), Bend::Smooth),
        (place(0.0, -250.5), Bend::Smooth),
        (place(300.0, 20.0), Bend::Corner),
    ];
    for (at, (place, bend)) in moments.into_iter().zip(points) {
        project.set_clip_path_point(clip, at, place, bend).unwrap();
    }
    let edit = PathEdit::Pull {
        at: moments[1],
        side: Whisker::Leaving,
        tip: place(80.0, -40.0),
        other: OtherWhisker::Stays,
    };
    project.edit_clip_path(clip, edit).unwrap();
    project
        .set_clip_keyframe_easing(clip, KeyframeParameter::Position, moments[0], Easing::Hold)
        .unwrap();
    let pivot = place(10.0, 500.0);
    project
        .set_clip_pivot(clip, pivot, moments[1], &Knowledge::default())
        .unwrap();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let known = restored.clip(clip).unwrap();
    assert_eq!(known.keyframes().path().track().keys().len(), 3);
    assert_eq!(known.style().pivot, pivot);

    project.set_clip_place_axes(clip, PlaceAxes::Apart).unwrap();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    assert!(restored.clip(clip).unwrap().style().separate_axes);
}

// Проверяем, что отредактированный inspector text — содержимое файла, а не временная строка UI.
#[test]
fn edited_text_clip_survives_round_trip() {
    let mut project = fixture_project(FixtureId::MixedMedia);
    let text_clip = project.tracks()[0].clips()[0].id();
    project
        .edit_clip_text(
            text_clip,
            TextEdit::Write("Saved title".to_owned()),
            &Knowledge::default(),
        )
        .expect("fixture text track is editable");

    let restored =
        decode(&encode(&project).expect("edited text must encode")).expect("file must decode");

    assert_eq!(
        restored
            .clip(text_clip)
            .expect("text clip survives")
            .content(),
        &ClipContent::Text {
            text: "Saved title".to_owned()
        }
    );
}

/// Сквозная приёмка creative document data: Add → Edit → Save → Open → Undo.
///
/// Open намеренно начинает новую историю. Поэтому после него тест делает ещё одну реальную
/// правку test effect и отменяет именно её: это доказывает, что сохранённый документ стал
/// живым владельцем controller, а не только был декодирован во временное значение.
#[test]
fn subtitle_and_test_effect_add_edit_save_open_and_undo() {
    let mut project = Project::new(ProjectSettings::default());
    let text_track = project.add_track(TrackKind::Text, "T1");
    let mut controller = Viewer::new(project);
    let subtitle = match controller
        .apply(EditorCommand::InsertMedia {
            place: MediaPlace::Track(text_track),
            spec: ClipSpec::subtitle(
                "Subtitle",
                "First subtitle",
                TimeRange::new(Time::ZERO, Time::try_from_secs_f64(3.0).unwrap()).unwrap(),
            ),
        })
        .expect("manual subtitle is added through the controller")
        .change()
    {
        crate::editor::DocumentChange::Group(parts) => match parts[..] {
            [crate::editor::DocumentChange::ClipInserted { clip, .. }] => clip,
            _ => panic!("expected one insertion, got {parts:?}"),
        },
        other => panic!("expected insertion, got {other:?}"),
    };
    let mut text_style = TextStyle::default();
    text_style.format.size = 56.0;
    text_style.format.alignment = TextAlignment::Left;
    text_style.look.color = TextColor::rgba(255, 230, 128, 255);
    controller
        .apply(EditorCommand::EditClipText {
            clip: subtitle,
            edit: TextEdit::Write("Reviewed subtitle".to_owned()),
        })
        .expect("subtitle content edits through the controller");
    for edit in whole_style(text_style.clone()) {
        controller
            .apply(EditorCommand::EditClipText {
                clip: subtitle,
                edit,
            })
            .expect("subtitle style edits through the controller");
    }
    controller
        .apply(EditorCommand::AddClipEffect {
            clip: subtitle,
            kind: tint(35),
            placement: crate::model::creative::EffectPlacement::Last,
        })
        .expect("test effect is added through the controller");
    let effect = controller
        .document()
        .clip(subtitle)
        .expect("subtitle exists")
        .effects()
        .instances()[0]
        .id();
    controller
        .apply(EditorCommand::SetClipEffectKind {
            clip: subtitle,
            effect,
            kind: tint(70),
        })
        .expect("typed effect parameter edits through the controller");

    let bytes = encode(controller.document()).expect("edited project saves");
    let opened = decode(&bytes).expect("saved project opens");
    let opened_clip = opened.clip(subtitle).expect("subtitle survives open");
    assert_eq!(
        opened_clip.content(),
        &ClipContent::Text {
            text: "Reviewed subtitle".to_owned(),
        }
    );
    assert_eq!(
        opened_clip.text_presentation().unwrap().kind(),
        TextKind::Subtitle {
            origin: SubtitleOrigin::Manual
        }
    );
    assert_eq!(
        opened_clip.text_presentation().unwrap().style(),
        &text_style
    );
    assert_eq!(
        opened_clip.effects().instance(effect).unwrap().kind(),
        &tint(70)
    );

    // Open заменяет документ controller и корректно начинает отдельную history файла.
    controller.replace_document(
        opened,
        DocumentOrigin::File {
            identity: None,
            written_at: Some(SystemTime::UNIX_EPOCH),
        },
    );
    assert!(
        !controller.can_undo(),
        "история прежнего проекта не может перейти в открытый файл"
    );
    controller
        .apply(EditorCommand::SetClipEffectKind {
            clip: subtitle,
            effect,
            kind: tint(80),
        })
        .expect("opened project remains editable through the controller");
    controller
        .undo()
        .expect("undo after opening reverts the post-open edit");
    assert_eq!(
        controller
            .document()
            .clip(subtitle)
            .unwrap()
            .effects()
            .instance(effect)
            .unwrap()
            .kind(),
        &tint(70)
    );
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

// Проверяем круговой рейс подтверждённой геометрии видеопотока.
#[test]
fn source_frame_geometry_survives_round_trip() {
    // Создаём документ без зависимости от fixture project frame size.
    let mut project = Project::new(ProjectSettings::default());
    // Вертикальный source отличается от обычного широкого холста проекта.
    let portrait = FrameSize::new(1080, 1920).expect("valid portrait source geometry");
    let rate = crate::model::settings::FrameRate::new(30_000, 1001).unwrap();
    // Источник получает geometry через production specification boundary.
    let media = project
        .add_source(
            MediaSourceSpec::new(
                "portrait.mp4",
                MediaStreams::only(MediaKind::Video),
                Time::from_ticks(10),
            )
            .with_video_frame_size(portrait)
            .with_frame_rate(rate),
        )
        .expect("portrait source is valid");
    let restored =
        decode(&encode(&project).expect("project must encode")).expect("project must decode");
    // Геометрия остаётся связанной со своим source, а не с настройками холста.
    assert_eq!(
        restored
            .media_source(media)
            .expect("portrait source is restored")
            .frame_size(),
        Some(portrait)
    );
    assert_eq!(
        restored.media_source(media).unwrap().frame_rate(),
        Some(rate)
    );
}

// Проверяем, что выбранный поток клипа переживает запись и чтение.
#[test]
// Тест потока клипа в файле.
fn chosen_clip_stream_survives_round_trip() {
    // Создаём документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Источник несёт и кадры, и звук: из него делаются клипы обоих видов.
    let source = project
        .add_source(MediaSourceSpec::new(
            "clip.mp4",
            MediaStreams {
                video: true,
                audio: true,
            },
            Time::try_from_secs_f64(20.0).unwrap(),
        ))
        .expect("источник теста должен добавиться");
    // Дорожки обоих видов.
    let video = project.add_track(TrackKind::Video, "V1");
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Интервал клипа: первые четыре секунды.
    let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    // Ролик берёт кадры.
    project
        .add_clip(
            video,
            ClipSpec::media_stream(
                "clip.mp4",
                source,
                MediaKind::Video,
                span,
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("видеоклип теста должен добавиться");
    // Звук берёт волну того же источника.
    project
        .add_clip(
            audio,
            ClipSpec::media_stream(
                "clip.mp4",
                source,
                MediaKind::Audio,
                span,
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("аудиоклип теста должен добавиться");
    // Печатаем файл и читаем его обратно.
    let restored =
        decode(&encode(&project).expect("файл должен печататься")).expect("файл должен читаться");
    // Документ совпал целиком: потоки клипов тоже записаны.
    assert_eq!(restored, project);
    // Звуковой клип после чтения по-прежнему берёт волну.
    assert_eq!(restored.tracks()[1].clips()[0].stream(), MediaKind::Audio);
}

// Проверяем функциональный путь файла прежнего вида: у клипа нет поля потока, и его
// выводит вид источника при чтении.
#[test]
fn legacy_file_without_clip_streams_reads_the_source_kind() {
    // Создаём документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Чисто звуковой источник: у файла прежнего вида это был единственный поток.
    let audio_source = project
        .add_media_source(
            "voice.wav",
            MediaKind::Audio,
            Time::try_from_secs_f64(20.0).unwrap(),
        )
        .expect("источник теста должен добавиться");
    // Звуковая дорожка с клипом.
    let audio = project.add_track(TrackKind::Audio, "A1");
    project
        .add_clip(
            audio,
            ClipSpec::media_stream(
                "voice.wav",
                audio_source,
                MediaKind::Audio,
                TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap(),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("аудиоклип теста должен добавиться");
    // Печатаем файл и снимаем у клипов поле потока: так выглядит файл прежнего вида.
    let bytes = encode(&project).expect("файл должен печататься");
    let mut file: serde_json::Value =
        serde_json::from_slice(&bytes).expect("файл обязан быть JSON");
    // У каждого клипа убираем записанный поток.
    for track in file["project"]["tracks"]
        .as_array_mut()
        .expect("дорожки есть в файле")
    {
        for clip in track["clips"].as_array_mut().expect("клипы есть в файле") {
            clip.as_object_mut()
                .expect("клип — это объект")
                .remove("stream");
        }
    }
    // Читаем файл прежнего вида обратно.
    let restored = decode(&serde_json::to_vec(&file).expect("файл должен печататься"))
        .expect("файл прежнего вида должен читаться");
    // Поток выведен из вида источника: документ совпал целиком.
    assert_eq!(restored, project);
    assert_eq!(restored.tracks()[0].clips()[0].stream(), MediaKind::Audio);
}

/// Проекты версий без видеодвижка хранят «пробные» эффекты: они открываются как настоящие.
#[test]
fn trial_effects_of_old_files_become_real_ones() {
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(3.0)).unwrap();
    let first = project
        .add_clip(track, ClipSpec::subtitle("Subtitle", "Text", range))
        .unwrap();
    for _ in 0..3 {
        project.add_clip_effect(first, tint(10)).unwrap();
    }
    let mut file: serde_json::Value = serde_json::from_slice(&encode(&project).unwrap()).unwrap();
    let old_kinds = [
        serde_json::json!({"kind": "test_tint", "strength_percent": 35}),
        serde_json::json!({"kind": "test_monochrome"}),
        serde_json::json!({"kind": "test_vignette", "strength_percent": 60}),
    ];
    let effects = file["project"]["tracks"][0]["clips"][0]["effects"]
        .as_array_mut()
        .unwrap();
    for (effect, old_kind) in effects.iter_mut().zip(old_kinds) {
        effect["kind"] = old_kind;
    }

    let opened = decode(&serde_json::to_vec(&file).unwrap()).unwrap();
    let kinds: Vec<_> = opened
        .clip(first)
        .unwrap()
        .effects()
        .instances()
        .iter()
        .map(|effect| effect.kind().clone())
        .collect();
    let vignette = tuned(BuiltInEffect::Vignette, "strength", 60.0);
    assert_eq!(
        kinds,
        [
            tint(35),
            EffectKind::from(BuiltInEffect::Monochrome),
            vignette,
        ]
    );
}

/// Ход клипа, выключатель, нарастания и пометка картинки возвращаются из файла, а у обычного
/// клипа новых полей нет: файл остаётся понятен прежней версии.
#[test]
fn retimed_disabled_and_faded_clips_survive_round_trip() {
    use crate::model::project::{ClipFades, ClipMotion, LinkPolicy::IgnoreLinks};
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let picture = MediaStreams::only(MediaKind::Video);
    let film = MediaSourceSpec::new("film.mp4", picture, seconds(20.0));
    let photo = MediaSourceSpec::new("photo.png", picture, seconds(5.0)).into_still_image();
    let film = project.add_source(film).unwrap();
    let photo = project.add_source(photo).unwrap();
    let mut add = |source, start, end| {
        let range = TimeRange::new(seconds(start), seconds(end)).unwrap();
        let spec = ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, spec).unwrap()
    };
    let reversed = add(film, 0.0, 4.0);
    // Картинка длиннее своей условной длительности.
    let still = add(photo, 4.0, 60.0);
    let plain = String::from_utf8(encode(&project).unwrap()).unwrap();
    assert!(!plain.contains("reverse") && !plain.contains("fades") && !plain.contains("disabled"));

    project
        .set_clips_reversed(&[reversed], true, IgnoreLinks)
        .unwrap();
    project
        .set_clips_enabled(&[reversed], false, IgnoreLinks)
        .unwrap();
    let sounds = project.add_track(TrackKind::Audio, "A1");
    let song = MediaStreams::only(MediaKind::Audio);
    let song = MediaSourceSpec::new("song.wav", song, seconds(20.0));
    let song = project.add_source(song).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let sound = MediaKind::Audio;
    let spec = ClipSpec::media_stream("song", song, sound, range, Time::ZERO, Speed::NORMAL);
    let song = project.add_clip(sounds, spec).unwrap();
    let fades = ClipFades::new(seconds(0.5), seconds(1.0));
    project.set_clip_fades(song, fades).unwrap();

    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let clip = restored.clip(reversed).unwrap();
    assert_eq!(
        (clip.motion(), clip.enabled()),
        (ClipMotion::Reverse, false)
    );
    assert_eq!(restored.clip(song).unwrap().fades(), fades);
    assert_eq!(restored.clip(still).unwrap().motion(), ClipMotion::Hold);
}

/// Слои возвращаются из файла со всеми свойствами.
#[test]
fn effect_layers_survive_round_trip() {
    use crate::model::project::NewTrackPlace;
    let mut project = fixture_project(FixtureId::Demo);
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
    for (kind, effect) in [
        (TrackKind::Video, tint(40)),
        (TrackKind::Audio, EffectKind::from(BuiltInEffect::LowPass)),
    ] {
        let top = project
            .tracks()
            .iter()
            .find(|track| track.kind() == kind)
            .unwrap()
            .id();
        let place = MediaPlace::NewTrack(NewTrackPlace::Above(top));
        project.insert_effect_layer(effect, range, place).unwrap();
    }
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let layers = restored
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|clip| clip.is_adjustment());
    let streams: Vec<_> = layers.map(|clip| clip.stream()).collect();
    assert_eq!(streams, [MediaKind::Video, MediaKind::Audio]);
}

/// Вырезанный предмет возвращается со всеми точками, а без единой точки — отказ.
#[test]
fn a_cut_out_object_survives_round_trip() {
    use crate::model::{
        mask::{
            ClueSide, FixAction, FixFigure, FixStroke, MaskObject, MaskOwner, MaskParameter,
            MaskTemplate, ObjectClue, ObjectEdge, SeenCells,
        },
        project::MaskEdit,
    };
    let clue = |x, side| ObjectClue { at: [x, 0.5], side };
    let object = MaskObject {
        shown_at: Time::try_from_secs_f64(1.25).unwrap(),
        frame: Some([0.1, 0.2, 0.8, 0.9]),
        clues: vec![clue(0.4, ClueSide::Object), clue(0.7, ClueSide::Extra)],
        reading: Some(2),
        edge: ObjectEdge::Hair,
        fixes: Vec::new(),
    };
    let mut project = fixture_project(FixtureId::Demo);
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let is_footage = |clip: &&crate::model::project::Clip| {
        clip.stream() == MediaKind::Video
            && matches!(clip.content(), crate::model::project::ClipContent::Media(_))
    };
    let clip = clips.clone().find(is_footage).unwrap().id();
    let title = clips
        .clone()
        .find(|clip| {
            matches!(
                clip.content(),
                crate::model::project::ClipContent::Text { .. }
            )
        })
        .map(|clip| clip.id());
    let owner = MaskOwner::Clip;
    let add = |object: MaskObject| MaskEdit::Add {
        owner,
        template: MaskTemplate::cut_out(object),
    };
    project
        .edit_clip_mask(clip, add(object.clone()), &Knowledge::default())
        .unwrap();
    // Из титра вырезать нечего, и предмет обязан быть назван.
    if let Some(title) = title {
        assert!(
            project
                .edit_clip_mask(title, add(object.clone()), &Knowledge::default())
                .is_err()
        );
    }
    let nameless = MaskObject {
        frame: None,
        clues: vec![clue(0.7, ClueSide::Extra)],
        ..object.clone()
    };
    assert!(
        project
            .edit_clip_mask(clip, add(nameless), &Knowledge::default())
            .is_err()
    );
    let mask = project.clip(clip).unwrap().masks().masks()[0].id();
    let mut sharper = MaskObject {
        edge: ObjectEdge::Hard,
        ..object
    };
    let shape = SeenCells::new(4, (0..16).collect()).unwrap();
    let frame = TimeRange::new(Time::from_ticks(70_000_000), Time::from_ticks(71_000_000)).unwrap();
    let strokes = [
        (FixAction::Add, FixFigure::Brush { reach: 0.04 }),
        (FixAction::Hair, FixFigure::Brush { reach: 0.1 }),
        (FixAction::Remove, FixFigure::Pulled { snap: 0.02 }),
        (FixAction::Add, FixFigure::Pulled { snap: 0.0 }),
    ];
    for (action, figure) in strokes {
        let points = vec![[0.25, 0.5], [0.5, 0.75], [0.75, 0.5]];
        let stroke = FixStroke {
            action,
            figure,
            points,
        };
        sharper.add_stroke(frame, shape.clone(), stroke);
    }
    let edit = MaskEdit::Object {
        mask,
        object: sharper.clone(),
    };
    project
        .edit_clip_mask(clip, edit, &Knowledge::default())
        .unwrap();
    let calm = MaskEdit::Values {
        mask,
        values: vec![(MaskParameter::CalmEdge, 35.0)],
    };
    project
        .edit_clip_mask(clip, calm, &Knowledge::default())
        .unwrap();
    let bytes = encode(&project).unwrap();
    let read = decode(&bytes).unwrap();
    assert_eq!(read, project);
    let known = &read.clip(clip).unwrap().masks().masks()[0];
    assert_eq!(known.values().get(MaskParameter::CalmEdge), 35.0);
    assert_eq!(known.object(), Some(&sharper));
    let text = String::from_utf8(bytes).unwrap();
    let broken = text.replace("\"object\": {", "\"object_\": {");
    assert_ne!(broken, text);
    assert!(matches!(
        decode(broken.as_bytes()),
        Err(crate::project_file::LoadError::BrokenMask { .. })
    ));
}

/// Маски и режимы возвращаются целиком, вместе с позами контура.
#[test]
fn masks_and_blend_modes_survive_round_trip() {
    use crate::model::{
        blend::BlendMode,
        mask::{
            Contour, ContourPoint, MaskAnchor, MaskOperation, MaskOwner, MaskParameter,
            MaskSettings, MaskShape, MaskTemplate, MaskValues, MaskVector,
        },
        project::MaskEdit,
    };
    let mut project = fixture_project(FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    let mut style = project.clip(clip).unwrap().style().clone();
    style.blend = BlendMode::SoftLight;
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    let effect = project.add_clip_effect(clip, tint(40)).unwrap();
    let contour = |size: f32| {
        let point = |x, y| ContourPoint {
            position: MaskVector::new(x * size, y * size),
            handle_in: MaskVector::new(-size, 0.5),
            handle_out: MaskVector::new(size, 0.0),
        };
        Contour::new(vec![point(-1.0, 1.0), point(1.0, 1.0), point(0.0, -1.0)]).unwrap()
    };
    let settings = MaskSettings {
        enabled: false,
        operation: MaskOperation::Subtract,
        anchor: MaskAnchor::Frame,
        inverted: true,
    };
    for (owner, shape) in [
        (MaskOwner::Clip, MaskShape::Contour),
        (MaskOwner::Clip, MaskShape::Line),
        (MaskOwner::Effect(effect), MaskShape::Rectangle),
        (MaskOwner::Effect(effect), MaskShape::Ellipse),
        (MaskOwner::Effect(effect), MaskShape::Color),
    ] {
        let mut template = MaskTemplate {
            settings,
            values: MaskValues::default().with(MaskParameter::Feather, 12.5),
            ..MaskTemplate::centered(shape, (1920.0, 1080.0))
        };
        if shape == MaskShape::Contour {
            template.contour = contour(10.0);
        }
        project
            .edit_clip_mask(
                clip,
                MaskEdit::Add { owner, template },
                &Knowledge::default(),
            )
            .unwrap();
    }
    let mask = project.clip(clip).unwrap().masks().masks()[0].id();
    for (at, size) in [(1.0, 30.0), (0.0, 20.0)] {
        let edit = MaskEdit::Shape {
            mask,
            key: Some(Time::try_from_secs_f64(at).unwrap()),
            contour: contour(size),
        };
        project
            .edit_clip_mask(clip, edit, &Knowledge::default())
            .unwrap();
    }
    let bytes = encode(&project).unwrap();
    assert_eq!(decode(&bytes).unwrap(), project);
    // Потерянная поза — отказ, а не маска наугад.
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let poses = &mut file["project"]["tracks"][2]["clips"][0]["masks"][0]["poses"];
    poses.as_array_mut().unwrap().pop();
    assert!(matches!(
        decode(&serde_json::to_vec(&file).unwrap()),
        Err(crate::project_file::LoadError::BrokenMask { .. })
    ));
}
