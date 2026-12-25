use super::*;
use figures::Rule;
use std::collections::BTreeSet;

fn svg(inside: &str) -> Picture {
    let file = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100" width="200" height="100">{inside}</svg>"##
    );
    read(file.as_bytes(), &spare()).unwrap()
}

/// Запасной шрифт: тот же, что в самом редакторе.
fn spare() -> SpareFonts {
    SpareFonts {
        spare: include_bytes!("../../lettering/fonts/InterVariable.ttf"),
        names: &["Inter"],
        folder: None,
    }
}

fn names(picture: &Picture) -> Vec<&str> {
    let parts = picture.parts.iter();
    parts.map(|part| part.name.as_str()).collect()
}

/// Порядок, имена, краски и места деталей — те же, что в файле.
#[test]
fn parts_keep_their_order_names_and_places() {
    let picture = svg(r##"<g id="Hills" transform="translate(10 20) scale(2)">
             <path d="M0 0 L10 0 L10 10 Z" fill="#ff0000" fill-opacity="0.5"/>
             <circle id="Sun" cx="5" cy="5" r="2" fill="none" stroke="#00ff00" stroke-width="3"/>
           </g>"##);
    assert_eq!(picture.size, [200.0, 100.0]);
    assert_eq!(names(&picture), ["Hills", "Sun"]);
    let hills = &picture.parts[0];
    assert_eq!(hills.fill, Some(Paint::Color([1.0, 0.0, 0.0, 0.5])));
    let track = &hills.pieces[0].tracks[0];
    assert!(track.is_closed);
    let places: Vec<_> = track.knots.iter().map(|knot| knot.at).collect();
    assert_eq!(places, [[10.0, 20.0], [30.0, 20.0], [30.0, 40.0]]);
    let line = picture.parts[1].line.as_ref().unwrap();
    assert_eq!(line.width, 6.0, "обводка растёт вместе с группой");
    assert!(picture.skipped.is_empty());
}

/// Дуга в файле и дуга из наших усов — одна и та же кривая: круг остался кругом.
#[test]
fn curves_stay_round() {
    let picture = svg(r##"<circle cx="50" cy="50" r="40" fill="#000"/>"##);
    let track = &picture.parts[0].pieces[0].tracks[0];
    for [x, y] in figures::Figure::Track(track.clone()).polyline(0.001) {
        let radius = (x - 50.0).hypot(y - 50.0);
        assert!((radius - 40.0).abs() < 0.05, "{radius}");
    }
    assert_eq!(track.knots.len(), 4, "лишней точки на стыке нет");
}

/// Безымянные соседи одной краски — одна деталь, а разной или с именем — разные.
#[test]
fn neighbours_of_one_paint_are_one_part() {
    let bar = |x: i32, rest: &str| format!(r##"<rect x="{x}" width="5" height="50" {rest}/>"##);
    let picture = svg(&format!(
        r##"<g id="Bars">{}{}{}{}</g><g id="Bars">{}</g>"##,
        bar(0, r##"fill="#123456""##),
        bar(10, r##"fill="#123456""##),
        bar(20, r##"fill="#ffffff""##),
        bar(30, r##"id="Last" fill="#ffffff""##),
        bar(40, r##"fill="#ffffff""##),
    ));
    assert_eq!(names(&picture), ["Bars", "Bars 2", "Last", "Bars 3"]);
    assert_eq!(picture.parts[0].pieces.len(), 2);
}

/// Непрозрачность групп перемножается, а правило дырок своё у каждого контура.
#[test]
fn opacity_and_holes_come_from_the_file() {
    let picture = svg(r##"<g opacity="0.5"><g opacity="0.5">
             <path fill="#fff" fill-rule="evenodd" d="M0 0H20V20H0Z M5 5H15V15H5Z"/>
           </g></g>"##);
    let part = &picture.parts[0];
    assert_eq!(part.fill, Some(Paint::Color([1.0, 1.0, 1.0, 0.25])));
    assert_eq!(part.pieces[0].rule, Rule::EvenOdd);
    assert_eq!(part.pieces[0].tracks.len(), 2);
}

/// Градиент стоит на листе там же, где в файле, хотя задан долями самой детали.
#[test]
fn a_gradient_stands_where_it_did() {
    let picture = svg(
        r##"<linearGradient id="g"><stop offset="0" stop-color="#fff"/>
             <stop offset="1" stop-color="#000" stop-opacity="0.5"/></linearGradient>
           <rect x="20" y="10" width="100" height="40" fill="url(#g)"/>"##,
    );
    let Some(Paint::Gradient { stops, course }) = &picture.parts[0].fill else {
        panic!("{:?}", picture.parts[0].fill);
    };
    assert_eq!(stops[1].color, [0.0, 0.0, 0.0, 0.5]);
    let Course::Line { from, to } = course else {
        panic!("{course:?}");
    };
    assert_eq!((from[0], to[0]), (20.0, 120.0));
}

/// Обо всём, чего мы не умеем, сказано. Обрезка листом ничего не прячет, и о ней молчим.
#[test]
fn what_is_not_supported_is_told() {
    let picture = svg(
        r##"<defs><clipPath id="sheet"><rect width="200" height="100"/></clipPath>
             <filter id="blur"><feGaussianBlur stdDeviation="3"/></filter>
             <mask id="m"><rect width="9" height="9" fill="#fff"/></mask></defs>
           <script>alert(1)</script>
           <g clip-path="url(#sheet)"><rect width="50" height="50" fill="#f00"/></g>
           <g filter="url(#blur)"><rect width="50" height="50" fill="#0f0"/></g>
           <g mask="url(#m)"><rect width="50" height="50" fill="#00f"/></g>
           <rect width="5" height="5" fill="#111"><animate attributeName="x" to="9" dur="1s"/></rect>
           <image href="/etc/passwd" width="10" height="10"/>"##,
    );
    let told = [
        Skipped::Pictures,
        Skipped::Effects,
        Skipped::Masks,
        Skipped::Movement,
        Skipped::Scripts,
    ];
    assert_eq!(picture.skipped, BTreeSet::from(told));
    let flat = svg(
        r##"<filter id="blur"><feGaussianBlur stdDeviation="3"/></filter>
           <rect width="5" height="5" fill="#111"/>
           <path filter="url(#blur)" stroke="#000" d="M8 23h8"/>"##,
    );
    assert!(flat.skipped.contains(&Skipped::Effects));
    let clean = svg(
        r##"<defs><clipPath id="sheet"><rect width="200" height="100"/></clipPath></defs>
           <g clip-path="url(#sheet)"><rect width="50" height="50" fill="#f00"/></g>"##,
    );
    assert!(clean.skipped.is_empty(), "{:?}", clean.skipped);
}

/// Имена Illustrator читаются, а повторы получают номер, даже если такой номер уже занят.
#[test]
fn names_are_readable_and_unique() {
    let rect = |id: &str, tone: i32| {
        format!(r##"<rect id="{id}" width="9" height="9" fill="#0000{tone}"/>"##)
    };
    let picture = svg(&format!(
        "{}{}{}{}",
        rect("Big_x20_hill", 10),
        rect("Hill 2", 20),
        rect("Hill", 30),
        rect("Hill", 40),
    ));
    assert_eq!(names(&picture), ["Big hill", "Hill 2", "Hill", "Hill 3"]);
}

/// Негодный файл, пустой лист и рисунок из тысяч деталей — отказ, а не падение.
#[test]
fn a_bad_file_is_refused() {
    assert!(matches!(
        read(b"not svg", &spare()),
        Err(ReadError::Broken(_))
    ));
    let empty = br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"##;
    assert!(matches!(read(empty, &spare()), Err(ReadError::Empty)));
    let many: String = (0..500)
        .map(|index| format!(r##"<rect id="p{index}" width="9" height="9"/>"##))
        .collect();
    let many =
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">{many}</svg>"##);
    assert!(matches!(
        read(many.as_bytes(), &spare()),
        Err(ReadError::TooComplex(500))
    ));
}

/// Надпись видна, даже если её шрифта нет, и о замене сказано. Жирная шире обычной.
#[test]
fn text_without_its_font_is_still_drawn() {
    let word = |family: &str, weight: u32| {
        svg(&format!(
            r##"<text x="10" y="50" font-family="{family}" font-weight="{weight}" font-size="40">Name</text>"##
        ))
    };
    let own = word("Inter", 400);
    assert_eq!(names(&own), ["Name"]);
    // Все буквы и дырка «a»: они лежат в одном куске, иначе дырка бы закрасилась.
    assert!(own.parts[0].pieces[0].tracks.len() > 4);
    assert!(own.replaced_fonts.is_empty() && own.skipped.is_empty());
    let other = word("Gotham Nowhere", 400);
    assert_eq!(names(&other), ["Name"]);
    assert_eq!(
        other.replaced_fonts,
        BTreeSet::from(["Gotham Nowhere".to_owned()])
    );
    let width = |picture: &Picture| {
        let (outlines, _) = figures::Outlines::centered(picture.parts[0].pieces.clone()).unwrap();
        outlines.size()[0]
    };
    assert!(width(&word("Inter Variable", 800)) > width(&word("Inter Variable", 400)) + 1.0);
}
