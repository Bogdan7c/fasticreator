//! Чтение полного состояния мира. В рабочем коде его нет: состояние живёт в видеопамяти.
use gpu::{Gpu, Slice};
use physics::{News, Reel, Snapshot, Solver, State, Step};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

/// Состояния всех тел из снимка.
pub fn states_of(gpu: &Gpu, kept: &Snapshot, bodies: usize) -> Vec<State> {
    let bytes = (bodies * size_of::<State>()) as u64;
    let from = Slice {
        buffer: kept.states(),
        offset: 0,
    };
    let mut work = gpu.computation().unwrap();
    let copy = work.download(from, bytes).unwrap();
    let submission = work.submit().unwrap();
    let bytes = copy.read(gpu, submission, PATIENCE).unwrap();
    bytemuck::allocation::pod_collect_to_vec(bytes)
}

/// Что записано на ленте: по списку тел на каждый из первых `steps` шагов.
#[allow(dead_code, reason = "нужно не каждому файлу тестов")]
pub fn records_of(gpu: &Gpu, reel: &Reel, steps: usize) -> Vec<Vec<[f32; 4]>> {
    let bytes = (steps * reel.bodies() * Reel::RECORD) as u64;
    let from = Slice {
        buffer: reel.records(),
        offset: 0,
    };
    let mut work = gpu.computation().unwrap();
    let copy = work.download(from, bytes).unwrap();
    let submission = work.submit().unwrap();
    let bytes = copy.read(gpu, submission, PATIENCE).unwrap();
    let records: Vec<[f32; 4]> = bytemuck::allocation::pod_collect_to_vec(bytes);
    records.chunks(reel.bodies()).map(<[_]>::to_vec).collect()
}

/// Полное состояние после каждого шага, а вместе с ним — что услышал бы процессор.
#[allow(dead_code, reason = "нужно не каждому файлу тестов")]
pub fn played(
    gpu: &Gpu,
    solver: &mut Solver,
    bodies: usize,
    steps: &[Step],
) -> (Vec<Vec<State>>, Vec<News>) {
    let reel = Reel::new(gpu, bodies, steps.len().max(1), 0).unwrap();
    let (mut kept, mut news) = (Vec::new(), Vec::new());
    for (number, step) in steps.iter().enumerate() {
        let batch = solver
            .run(std::slice::from_ref(step), &reel, number)
            .unwrap();
        news.extend(batch.wait(gpu).unwrap());
        kept.push(solver.keep().unwrap());
    }
    let states = kept.iter().map(|kept| states_of(gpu, kept, bodies));
    (states.collect(), news)
}

/// Проходит шаги порциями, как рабочий расчёт: ждёт только ударов.
#[allow(dead_code, reason = "нужно не каждому файлу тестов")]
pub fn passed(gpu: &Gpu, solver: &mut Solver, bodies: usize, steps: &[Step]) -> Vec<News> {
    const AT_ONCE: usize = 30;
    let reel = Reel::new(gpu, bodies, steps.len(), 0).unwrap();
    let portions = steps.chunks(AT_ONCE).enumerate();
    let news = portions.flat_map(|(number, portion)| {
        let batch = solver.run(portion, &reel, number * AT_ONCE).unwrap();
        batch.wait(gpu).unwrap()
    });
    news.collect()
}
