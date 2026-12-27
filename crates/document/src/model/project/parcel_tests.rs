use super::*;
use crate::{
    model::{
        chart::ChartKind,
        keyframe::StyleParameter,
        lead::{KnobAddress, Lead},
        mask::MaskVector,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        outside::{OutsideValue, OutsideWhat},
        project::{
            CellEdit, ClipSpec, LaidArea, LookEdit, OutsideEdit, SequenceId, Speed, TableEdit,
            TrackKind,
        },
        ruler,
        settings::{FrameSize, ProjectSettings},
        shape::{Shape, ShapeKind},
        table::TableSpec,
        time::TimeRange,
    },
    project_file::{Renumbering, decode_renumbered, encode},
};

const MARK: TemplateMark = TemplateMark { key: 7, edition: 1 };

fn of_template(project: &Project) -> &crate::model::project::Compound {
    let mut compounds = project.compounds().iter();
    let is_ours = |mark: TemplateMark| mark.key == MARK.key;
    compounds
        .find(|entry| entry.template().is_some_and(is_ours))
        .unwrap()
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn frame(width: u32, height: u32) -> FrameSize {
    FrameSize::new(width, height).unwrap()
}

fn project(size: FrameSize) -> Project {
    Project::new(ProjectSettings::default().with_frame_size(size))
}

fn put(project: &mut Project, kind: TrackKind, spec: ClipSpec) -> ClipId {
    let track = project.add_track(kind, "");
    project.add_clip(track, spec).unwrap()
}

fn photo(project: &mut Project, path: &str) -> MediaId {
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("photo.jpg", streams, seconds(10.0));
    let spec = spec
        .into_still_image()
        .with_video_frame_size(frame(800, 600));
    project.add_source(spec.with_path(path)).unwrap()
}

/// Плашка внизу слева: титр, фигура и фото; рядом в проекте чужие клипы, файлы и графика.
struct Workshop {
    project: Project,
    clip: ClipId,
    words: property::Id,
}

fn workshop() -> Workshop {
    let mut project = project(frame(1920, 1080));
    let span = TimeRange::new(seconds(2.0), seconds(6.0)).unwrap();
    let stranger = photo(&mut project, "/home/somebody/stranger.jpg");
    let own = photo(&mut project, "/home/somebody/own.jpg");
    let alien = ClipSpec::media("stranger", stranger, span, Time::ZERO, Speed::NORMAL);
    put(&mut project, TrackKind::Video, alien);
    let title = put(
        &mut project,
        TrackKind::Text,
        ClipSpec::text("Name", "Anna", span),
    );
    let star = Shape::new(ShapeKind::Star);
    let star = put(&mut project, TrackKind::Text, ClipSpec::shape(star, span));
    let picture = ClipSpec::media("own", own, span, Time::ZERO, Speed::NORMAL);
    let picture = put(&mut project, TrackKind::Video, picture);
    for (clip, x, scale) in [
        (title, -500.0, 100.0),
        (star, -700.0, 40.0),
        (picture, -650.0, 20.0),
    ] {
        let mut style = project.clip(clip).unwrap().style().clone();
        (style.pos_x, style.pos_y, style.scale) = (x, 380.0, scale);
        project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }
    let folded = project
        .fold_into_compound(
            &[title, star, picture],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    project.tie_together(&Knowledge::default());
    let list = project.compound(folded.compound).unwrap().outside();
    let words = list.iter().find(|knob| {
        let mut sockets = knob.sockets.iter();
        sockets.any(|socket| socket.what == OutsideWhat::Words)
    });
    let words = words.expect("текст вынесен сам").id;
    let clip = folded.clips[0];
    let value = OutsideValue::Words("Oleh".to_owned());
    let edit = OutsideEdit::Put(vec![(words, value)]);
    project.edit_outside(clip, edit).unwrap();
    Workshop {
        project,
        clip,
        words,
    }
}

/// Как посылка доезжает на самом деле: через байты файла и со сдвинутыми номерами.
fn delivered(parcel: &Project, home: &Project) -> Project {
    let numbers = Renumbering {
        shift: home.free_number(),
        ..Renumbering::default()
    };
    decode_renumbered(&encode(parcel).unwrap(), numbers).unwrap()
}

fn place(home: &mut Project, parcel: &Project, at: f64) -> ClipId {
    let parcel = delivered(parcel, home);
    let delivery = Delivery::Place {
        at: seconds(at),
        links: LinkPolicy::PreserveLinks,
    };
    let placed = home
        .accept_parcel(&parcel, MARK, delivery, &Knowledge::default())
        .unwrap();
    // Влитый проект целый: он записывается и читается, все ссылки ведут куда надо.
    let read = crate::project_file::decode(&encode(&*home).unwrap()).unwrap();
    assert!(read == *home, "проект после вставки не пережил файл");
    placed[0]
}

fn area(project: &Project, clip: ClipId) -> LaidArea {
    let middle = project.clip(clip).unwrap().start().ticks() + seconds(1.0).ticks();
    let clip = project.clip(clip).unwrap();
    ruler::content_on_frame(
        project,
        clip,
        Time::from_ticks(middle),
        &Knowledge::default(),
    )
    .unwrap()
}

#[test]
fn a_parcel_holds_only_what_the_graphic_needs() {
    let Workshop { project, clip, .. } = workshop();
    let before = project.clone();
    let parcel = project.parcel_of(clip, &Knowledge::default()).unwrap();
    assert!(project == before);
    let paths = parcel.media_sources().iter().map(|it| it.asset_path());
    assert_eq!(paths.collect::<Vec<_>>(), [Some("/home/somebody/own.jpg")]);
    assert_eq!(parcel.compounds().len(), 1);
    let clips: Vec<_> = parcel.tracks().iter().flat_map(|it| it.clips()).collect();
    assert_eq!((clips.len(), clips[0].start()), (1, Time::ZERO));
}

/// Формула внутри графики едет вместе с ней и в чужом проекте читает уже свою ручку, а не тёзку по номеру.
#[test]
fn a_formula_travels_inside_the_graphic() {
    let mut from = project(frame(1920, 1080));
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), span);
    let leading = put(&mut from, TrackKind::Text, star);
    let led = put(
        &mut from,
        TrackKind::Text,
        ClipSpec::text("Led", "Led", span),
    );
    let knob = |key| crate::model::keyframe::KeyframeParameter::Style(key);
    let (scale, rotation) = (knob(StyleParameter::Scale), knob(StyleParameter::Rotation));
    for (at, value) in [(0.0, 100.0), (4.0, 200.0)] {
        from.set_clip_keyframe(leading, scale, seconds(at), value)
            .unwrap();
    }
    let (source, reader) = (
        KnobAddress {
            clip: leading,
            knob: scale,
        },
        KnobAddress {
            clip: led,
            knob: rotation,
        },
    );
    let link = from.formula_link(source, &[]).unwrap();
    let formula = from.usual_formula(reader).unwrap();
    let formula = formula.rewritten("Scale / 10 + shake(2, 8)".to_owned(), vec![link]);
    from.lead_clip_knob(led, rotation, Some(Lead::by_formula(formula)))
        .unwrap();
    let folded = from
        .fold_into_compound(
            &[leading, led],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    from.tie_together(&Knowledge::default());
    // Поворот титра внутри первой попавшейся графики проекта.
    let turned = |project: &Project| {
        let inside = SequenceId::Compound(project.compounds()[0].id());
        let clips: Vec<&Clip> = project.montage(inside).unwrap().clips().collect();
        let led = clips.iter().find(|clip| clip.lead(rotation).is_some());
        let led = led.expect("формула доехала");
        let lead = led.lead(rotation).unwrap();
        let source = lead.formula().unwrap().links()[0].pieces[0].clip;
        assert!(clips.iter().any(|clip| clip.id() == source));
        led.parameter_at(rotation, seconds(2.0)).unwrap()
    };
    let was = turned(&from);
    assert!(was.number().unwrap() > 5.0, "{was:?}");
    let mut home = project(frame(1280, 720));
    put(
        &mut home,
        TrackKind::Text,
        ClipSpec::text("Here", "Here", span),
    );
    place(
        &mut home,
        &from
            .parcel_of(folded.clips[0], &Knowledge::default())
            .unwrap(),
        5.0,
    );
    home.tie_together(&Knowledge::default());
    assert_eq!(turned(&home), was);
}

/// Плашка приезжает в чужой проект со своими словами, картинкой и местом у края.
#[test]
fn a_graphic_moves_into_another_project() {
    let Workshop {
        project: from,
        clip,
        words,
    } = workshop();
    let was = area(&from, clip);
    let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
    for size in [frame(1920, 1080), frame(3840, 2160), frame(1080, 1920)] {
        let mut home = project(size);
        photo(&mut home, "/home/another/first.jpg");
        let span = TimeRange::new(Time::ZERO, seconds(9.0)).unwrap();
        put(
            &mut home,
            TrackKind::Text,
            ClipSpec::text("Here", "Here", span),
        );
        let placed = place(&mut home, &parcel, 3.0);
        let clip = home.clip(placed).unwrap();
        assert_eq!(
            (clip.start(), clip.duration()),
            (seconds(3.0), seconds(4.0))
        );
        let changes = clip.outside().unwrap().changes_at(Time::ZERO);
        assert!(changes.contains(&(words, OutsideValue::Words("Oleh".to_owned()))));
        // Отступ от левого и нижнего края растёт вместе с кадром, и ничего не уходит за край.
        let growth = size.width().min(size.height()) as f32 / 1080.0;
        let now = area(&home, placed);
        let gaps = |area: LaidArea, size: FrameSize| {
            let half = MaskVector::new(size.width() as f32, size.height() as f32).times(0.5);
            let corner = area.size.times(0.5);
            (
                area.center.x - corner.x + half.x,
                half.y - area.center.y - corner.y,
            )
        };
        let (left, below) = gaps(was, frame(1920, 1080));
        let (new_left, new_below) = gaps(now, size);
        assert!(
            (new_left - left * growth).abs() < 3.0,
            "{size:?}: {left} {new_left}"
        );
        assert!(
            (new_below - below * growth).abs() < 3.0,
            "{size:?}: {below} {new_below}"
        );
        assert!(
            (now.size.x - was.size.x * growth).abs() < 4.0,
            "{size:?}: {was:?} {now:?}"
        );
    }
}

/// Новое издание меняет содержимое, а слова копий, их место и длина остаются.
#[test]
fn a_new_edition_keeps_what_copies_own() {
    let Workshop {
        project: mut from,
        clip,
        words,
    } = workshop();
    let mut home = project(frame(1920, 1080));
    let first = place(
        &mut home,
        &from.parcel_of(clip, &Knowledge::default()).unwrap(),
        0.0,
    );
    let value = OutsideValue::Words("Maria".to_owned());
    let edit = OutsideEdit::Put(vec![(words, value.clone())]);
    home.edit_outside(first, edit).unwrap();
    home.tie_together(&Knowledge::default());
    let kept = home.clip(first).unwrap().clone();

    // Автор заменил звезду многоугольником.
    let inside = from.clip(clip).unwrap().compound().unwrap();
    from.enter_sequence(SequenceId::Compound(inside)).unwrap();
    let clips = from.tracks().iter().flat_map(|track| track.clips());
    let star = clips
        .filter(|clip| clip.shape().is_some())
        .map(Clip::id)
        .next()
        .unwrap();
    from.delete_clip(star, &Knowledge::default()).unwrap();
    from.enter_sequence(SequenceId::Root).unwrap();
    from.tie_together(&Knowledge::default());

    let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
    let mine = of_template(&home).id();
    let numbers = Renumbering {
        shift: home.free_number(),
        known: [(parcel.parcel_subject().unwrap().value(), mine.value())].into(),
    };
    let parcel = decode_renumbered(&encode(&parcel).unwrap(), numbers).unwrap();
    let newer = TemplateMark { edition: 2, ..MARK };
    home.accept_parcel(&parcel, newer, Delivery::Renew, &Knowledge::default())
        .unwrap();
    let compound = of_template(&home);
    assert_eq!((compound.id(), compound.template()), (mine, Some(newer)));
    let inside = home.montage(SequenceId::Compound(mine)).unwrap();
    assert!(inside.clips().all(|clip| clip.shape().is_none()));
    let now = home.clip(first).unwrap();
    assert_eq!(
        now.outside().unwrap().changes_at(Time::ZERO),
        [(words, value)]
    );
    assert_eq!(
        (now.timeline(), now.style()),
        (kept.timeline(), kept.style())
    );
    let read = crate::project_file::decode(&encode(&home).unwrap()).unwrap();
    // Счётчик номеров после чтения начинается сразу за последним занятым, остальное то же самое.
    assert_eq!(encode(&read).unwrap(), encode(&home).unwrap());
}

/// Та же плитка второй раз — ещё одна копия той же графики, а не вторая графика с теми же файлами. Что внутри
/// уже поправили, остаётся.
#[test]
fn the_same_template_again_is_one_more_copy() {
    let Workshop {
        project: from,
        clip,
        ..
    } = workshop();
    let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
    let mut home = project(frame(1920, 1080));
    place(&mut home, &parcel, 0.0);
    let mine = of_template(&home).id();
    home.enter_sequence(SequenceId::Compound(mine)).unwrap();
    let star = home.tracks().iter().flat_map(|track| track.clips());
    let star = star
        .filter(|clip| clip.shape().is_some())
        .map(Clip::id)
        .next()
        .unwrap();
    home.delete_clip(star, &Knowledge::default()).unwrap();
    home.enter_sequence(SequenceId::Root).unwrap();
    let numbers = Renumbering {
        shift: home.free_number(),
        known: [(parcel.parcel_subject().unwrap().value(), mine.value())].into(),
    };
    let again = decode_renumbered(&encode(&parcel).unwrap(), numbers).unwrap();
    let delivery = Delivery::Place {
        at: seconds(5.0),
        links: LinkPolicy::PreserveLinks,
    };
    home.accept_parcel(&again, MARK, delivery, &Knowledge::default())
        .unwrap();
    assert_eq!(home.clips_using_compound(mine).len(), 2);
    assert_eq!((home.compounds().len(), home.media_sources().len()), (1, 1));
    let inside = home.montage(SequenceId::Compound(mine)).unwrap();
    assert!(inside.clips().all(|clip| clip.shape().is_none()));
}

/// Обновить можно и одну копию: у остальных графика прежняя.
#[test]
fn one_copy_can_take_the_new_edition_alone() {
    let Workshop {
        project: from,
        clip,
        words,
    } = workshop();
    let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
    let mut home = project(frame(1920, 1080));
    let first = place(&mut home, &parcel, 0.0);
    let old = of_template(&home).id();
    let fragment = home.copy_clip_fragment(&[first]).unwrap();
    let second = home
        .paste_clip_fragment(&fragment, seconds(5.0), LinkPolicy::PreserveLinks)
        .unwrap()[0];
    let newer = TemplateMark { edition: 2, ..MARK };
    let parcel = delivered(&parcel, &home);
    home.accept_parcel(
        &parcel,
        newer,
        Delivery::Swap { clip: second },
        &Knowledge::default(),
    )
    .unwrap();
    assert_eq!(home.clip(first).unwrap().compound(), Some(old));
    let new = home.clip(second).unwrap().compound().unwrap();
    assert_ne!(new, old);
    assert_eq!(home.compound(new).unwrap().template(), Some(newer));
    let changes = home
        .clip(second)
        .unwrap()
        .outside()
        .unwrap()
        .changes_at(Time::ZERO);
    assert_eq!(changes, [(words, OutsideValue::Words("Oleh".to_owned()))]);
}

/// Чужая посылка могла сохранить пути с компьютера автора: у себя следить по ним не за чем.
#[test]
fn a_parcel_from_elsewhere_forgets_where_its_files_lay() {
    let mut from = project(frame(1920, 1080));
    let sheet = sheets::read_file(b"City,People\nKyiv,5\n").unwrap().sheet;
    let spec = TableSpec {
        name: "Cities".into(),
        sheet,
        file: Some(crate::model::table::TableFile {
            path: "/home/somebody/t.csv".into(),
            is_followed: true,
        }),
        mark: None,
    };
    from.edit_table(TableEdit::Add(spec), &Knowledge::default())
        .unwrap();
    let words = |project: &Project| String::from_utf8(encode(project).unwrap()).unwrap();
    assert!(words(&from).contains("somebody"));
    let at_home = from.clone().without_origins();
    assert!(!words(&at_home).contains("somebody"));
    let names = |project: &Project| -> Vec<String> {
        let tables = project.tables().iter();
        tables.map(|table| table.name().to_owned()).collect()
    };
    assert_eq!(names(&at_home), names(&from));
}

/// Диаграмма увозит свою таблицу, а откуда та взялась, получателю знать незачем.
#[test]
fn a_chart_takes_its_table_along() {
    let mut from = project(frame(1920, 1080));
    let sheet = sheets::read_file(b"City,People\nKyiv,5\nLviv,3\n")
        .unwrap()
        .sheet;
    let file = crate::model::table::TableFile {
        path: "/home/somebody/t.csv".into(),
        is_followed: true,
    };
    let spec = TableSpec {
        name: "Cities".into(),
        sheet,
        file: Some(file),
        mark: None,
    };
    from.edit_table(TableEdit::Add(spec.clone()), &Knowledge::default())
        .unwrap();
    from.edit_table(TableEdit::Add(spec), &Knowledge::default())
        .unwrap();
    let table = from.tables().iter().next().unwrap();
    let ink = crate::model::chart::ChartInk::default();
    let chart = crate::model::chart::ChartSpec::fitting(ChartKind::Bars, frame(1920, 1080), ink);
    let chart = chart.reading(table);
    let compound = from
        .add_chart("Cities", chart, seconds(4.0), &Knowledge::default())
        .unwrap();
    let spec = from
        .whole_clip(
            crate::model::project::Material::Compound(compound),
            Time::ZERO,
        )
        .unwrap();
    let clip = put(&mut from, TrackKind::Text, spec);
    let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
    assert_eq!(parcel.tables().iter().count(), 1);
    assert!(
        !String::from_utf8(encode(&parcel).unwrap())
            .unwrap()
            .contains("somebody")
    );
    let mut home = project(frame(3840, 2160));
    place(&mut home, &parcel, 0.0);
    let table = home.tables().iter().next().unwrap().id();
    let cell = CellEdit::Write {
        row: 0,
        column: 1,
        text: "9".into(),
    };
    home.edit_table(
        TableEdit::Cells { table, edit: cell },
        &Knowledge::default(),
    )
    .unwrap();
    let mut charts = home.compounds().iter().filter_map(|entry| entry.chart());
    assert_eq!(charts.next().unwrap().rows[0].value, 9.0);
}

/// Один и тот же текст в файле не должен приниматься за номер: правка номеров не трогает чисел.
#[test]
fn shifting_numbers_changes_nothing_else() {
    let Workshop { project, .. } = workshop();
    let bytes = encode(&project).unwrap();
    let shift = 1000;
    let numbers = Renumbering {
        shift,
        ..Renumbering::default()
    };
    let moved = encode(&decode_renumbered(&bytes, numbers).unwrap()).unwrap();
    let [was, now] =
        [&bytes, &moved].map(|it| serde_json::from_slice::<serde_json::Value>(it).unwrap());
    let mut moved = 0;
    compare(&was, &now, shift, &mut moved);
    assert!(moved > 10);
}

fn compare(was: &serde_json::Value, now: &serde_json::Value, shift: u64, moved: &mut usize) {
    use serde_json::Value;
    match (was, now) {
        (Value::Object(was), Value::Object(now)) => {
            assert!(was.keys().eq(now.keys()));
            was.iter()
                .zip(now.values())
                .for_each(|((_, was), now)| compare(was, now, shift, moved));
        }
        (Value::Array(was), Value::Array(now)) => {
            assert_eq!(was.len(), now.len());
            was.iter()
                .zip(now)
                .for_each(|(was, now)| compare(was, now, shift, moved));
        }
        _ if was == now => {}
        _ => {
            assert_eq!(
                was.as_u64().map(|it| it + shift),
                now.as_u64(),
                "{was} {now}"
            );
            *moved += 1;
        }
    }
}

/// Картинка плитки: графика из вертикального проекта стоит посередине широкой плитки и не вылезает.
#[test]
fn any_graphic_is_shown_in_the_middle_of_its_tile() {
    for (size, kind) in [
        (frame(1080, 1920), ChartKind::Donut),
        (frame(1920, 1080), ChartKind::Bars),
    ] {
        let mut from = project(size);
        let sheet = sheets::read_file(b"City,People\nKyiv,3\nLviv,1\n");
        let spec = TableSpec {
            name: "Cities".into(),
            sheet: sheet.unwrap().sheet,
            file: None,
            mark: None,
        };
        from.edit_table(TableEdit::Add(spec), &Knowledge::default())
            .unwrap();
        let ink = crate::model::chart::ChartInk::default();
        let chart = crate::model::chart::ChartSpec::fitting(kind, frame(1920, 1080), ink);
        let chart = chart.reading(from.tables().iter().next().unwrap());
        let compound = from
            .add_chart("Cities", chart, seconds(4.0), &Knowledge::default())
            .unwrap();
        let material = crate::model::project::Material::Compound(compound);
        let spec = from.whole_clip(material, Time::ZERO).unwrap();
        let clip = put(&mut from, TrackKind::Text, spec);
        let mut style = from.clip(clip).unwrap().style().clone();
        style.pivot = MaskVector::new(120.0, -40.0);
        style.pos_y = -600.0;
        style.set_scale_axes(70.0, 70.0);
        from.set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        let parcel = from.parcel_of(clip, &Knowledge::default()).unwrap();
        let tile = (frame(1920, 1128), 0.8);
        let parcel = parcel.graphic_close_up(tile, &Knowledge::default());
        let clip = &parcel.tracks()[0].clips()[0];
        let area =
            ruler::content_on_frame(&parcel, clip, seconds(2.0), &Knowledge::default()).unwrap();
        assert!(area.center.length() < 2.0, "{kind:?}: {area:?}");
        let shares = [area.size.x / 1920.0, area.size.y / 1128.0];
        assert!(
            (shares[0].max(shares[1]) - 0.8).abs() < 0.01,
            "{kind:?}: {area:?}"
        );
    }
}

/// Булавка и вид приехали под своими прежними номерами. Счётчик проекта их обходит: новых тёзок им не будет.
#[test]
fn numbers_inside_a_parcel_are_not_issued_again() {
    let Workshop {
        mut project, clip, ..
    } = workshop();
    let compound = project.clip(clip).unwrap().compound().unwrap();
    let pin = project.add_pin(clip, MaskVector::ZERO, Time::ZERO).unwrap();
    let look = LookEdit::Add { like: None };
    project.edit_looks(compound, look.clone()).unwrap();
    let parcel = project.parcel_of(clip, &Knowledge::default()).unwrap();

    let mut home = self::project(frame(1920, 1080));
    assert!(home.free_number() < pin.value());
    let placed = place(&mut home, &parcel, 0.0);
    let compound = home.clip(placed).unwrap().compound().unwrap();
    let looks = |home: &Project| -> Vec<property::Id> {
        let looks = home.compound(compound).unwrap().looks().iter();
        looks.map(|look| look.id()).collect()
    };
    let came = looks(&home);
    assert_eq!(came, {
        let own = project.compounds()[0].looks().iter();
        own.map(|look| look.id()).collect::<Vec<_>>()
    });
    let free = home.free_number();
    assert!(
        free > pin.value()
            && home
                .clip(placed)
                .unwrap()
                .pins()
                .unwrap()
                .numbers()
                .eq([pin])
    );
    home.edit_looks(compound, look).unwrap();
    assert!(!came.contains(looks(&home).last().unwrap()));
}
