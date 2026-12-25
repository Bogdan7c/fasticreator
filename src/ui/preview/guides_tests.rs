use super::*;

fn boxed(left: f32, top: f32, width: f32, height: f32) -> Bounds {
    let corners = [(left, top), (left + width, top + height)];
    Bounds::around(corners.map(|(x, y)| MaskVector::new(x, y))).unwrap()
}

/// Кадр 1920 на 1080 и клипы в нём; липнет с десяти точек.
fn guides(others: Vec<Bounds>) -> Guides {
    Guides {
        frame: Bounds::of_frame(FrameSize::new(1920, 1080).unwrap()),
        others,
        reach: 10.0,
        finds_gaps: true,
    }
}

#[test]
fn edges_stick_to_edges_and_middles_to_middles() {
    let title = boxed(-300.0, 200.0, 200.0, 50.0);
    let snapped = guides(vec![title]).moved(boxed(-306.0, 300.0, 90.0, 40.0));
    assert_eq!(snapped.by, MaskVector::new(6.0, 0.0), "левые края сошлись");
    let line = GuideLine::Along {
        from: MaskVector::new(-300.0, 200.0),
        to: MaskVector::new(-300.0, 340.0),
    };
    assert_eq!(snapped.lines, [line], "линия идёт через оба клипа");

    let middle = guides(Vec::new()).moved(boxed(-53.0, -24.0, 100.0, 50.0));
    assert_eq!(middle.by, MaskVector::new(3.0, -1.0), "середина кадра");
    assert_eq!(middle.lines.len(), 2);

    let far = guides(vec![title]).moved(boxed(-320.0, 300.0, 90.0, 40.0));
    assert_eq!(far, Snapped::default(), "дальше десяти точек не тянет");
}

/// Третий клип в ряду встаёт на том же расстоянии: после двух, перед ними и ровно посередине.
#[test]
fn three_in_a_row_get_equal_gaps() {
    let row = vec![
        boxed(-500.0, 100.0, 100.0, 60.0),
        boxed(-370.0, 100.0, 100.0, 60.0),
    ];
    let after = guides(row.clone()).moved(boxed(-237.0, 107.0, 77.0, 33.0));
    assert_eq!(after.by.x, -3.0);
    let gap = |from, to| {
        let across = 107.0 + after.by.y + 16.5;
        GuideLine::Gap {
            from: MaskVector::new(from, across),
            to: MaskVector::new(to, across),
        }
    };
    assert!(after.lines.contains(&gap(-400.0, -370.0)), "{after:?}");
    assert!(after.lines.contains(&gap(-270.0, -240.0)), "{after:?}");

    let before = guides(row).moved(boxed(-611.0, 113.0, 77.0, 33.0));
    assert_eq!(before.by.x, 4.0);

    let wide = vec![
        boxed(-500.0, 100.0, 100.0, 60.0),
        boxed(-100.0, 100.0, 90.0, 60.0),
    ];
    let between = guides(wide).moved(boxed(-296.0, 110.0, 100.0, 33.0));
    assert_eq!(between.by.x, -4.0, "по сто с обеих сторон");
    // Клип в другом ряду промежутков не делит.
    let row = vec![
        boxed(-500.0, 100.0, 100.0, 60.0),
        boxed(-370.0, 300.0, 100.0, 60.0),
    ];
    let alone = guides(row).moved(boxed(-237.0, 107.0, 77.0, 33.0));
    assert_eq!(alone.by.x, 0.0);
}

#[test]
fn a_pulled_side_moves_only_along_itself() {
    let title = boxed(-300.0, 200.0, 200.0, 50.0);
    let guides = guides(vec![title]);
    let hand = MaskVector::new(-104.0, 246.0);
    assert_eq!(
        guides.point(hand, [true, true]).by,
        MaskVector::new(4.0, 4.0)
    );
    assert_eq!(
        guides.point(hand, [true, false]).by,
        MaskVector::new(4.0, 0.0)
    );
    let middle = guides.point(MaskVector::new(-198.0, 0.0), [true, false]);
    assert_eq!(middle.by.x, -2.0, "к середине соседа");
}
