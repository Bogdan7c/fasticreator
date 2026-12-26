//! Показ без окна: кадр проходит весь путь до очереди показа, и его судьба названа честно.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

fn show(gpu: &Gpu, output: &mut WindowOutput) -> Presented {
    let frame = output.acquire().unwrap().expect("картинка окна свободна");
    let mut recorder = gpu.recorder().unwrap();
    recorder.clear(frame.texture(), [0.0, 0.5, 0.0, 1.0]);
    output.present(recorder, frame, || {}).unwrap()
}

#[test]
fn an_accepted_frame_is_not_yet_a_shown_one() {
    let (gpu, mut output) =
        Gpu::with_headless_output(Size::new(64, 48), Validation::Strict).unwrap();
    let mut tickets = Vec::new();
    // Кадров больше, чем картинок в очереди: сигналы и картинки идут по кругу.
    for _ in 0..8 {
        let Presented::Accepted(ticket) = show(&gpu, &mut output) else {
            panic!("вывод не менялся");
        };
        let fate = output.fate(ticket).unwrap();
        assert_ne!(fate, FrameFate::Dropped);
        tickets.push(ticket);
    }
    tickets.dedup();
    assert_eq!(tickets.len(), 8, "у каждого кадра свой номер");
    // После новой настройки о прежних кадрах спросить некого.
    output.resize(Size::new(80, 60)).unwrap();
    assert_eq!(output.fate(tickets[7]).unwrap(), FrameFate::Unknown);
    let Presented::Accepted(ticket) = show(&gpu, &mut output) else {
        panic!("новая настройка годится");
    };
    assert_ne!(ticket, tickets[7]);
    gpu.wait_idle(WAIT).unwrap();
    drop(output);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
