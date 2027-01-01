//! Открыли другой проект, а поток служб об этом ещё не слышал: ни одно чтение служб не отвечает о прежнем. Как наполнить память своей службы,
//! знает её файл проверок; здесь держат поток, меняют проект и следят, чтобы не забыли ни одного объявленного чтения.
use super::*;
use std::collections::BTreeSet;

/// Эти отвечают о машине, а не о проекте, и смена проекта их не касается.
const OF_THE_MACHINE: [&str; 3] = ["cache.formats", "effect.trials", "models.list"];

/// Отвечает только о том, что показывает окно, а показанный мир есть только у настоящего: проверено в `app/physics_desk_tests.rs`.
const CHECKED_IN_THE_WINDOW: [&str; 1] = ["physics.kept"];

/// Что уже проверено.
#[derive(Default)]
pub(super) struct Switching(BTreeSet<&'static str>);

impl Switching {
    /// Читает, открывает тот же монтаж новым проектом, пока поток служб стоит посреди круга, и читает снова. Тот же — чтобы всё запомненное о прежнем подошло
    /// и новому: те же номера и файлы. Отдаёт ответы после смены.
    pub(super) fn switched<const N: usize>(
        &mut self,
        bench: &Bench,
        reads: [(&'static str, Value); N],
    ) -> [Value; N] {
        let gate = Gate::default();
        *bench.stock.stalls.lock().unwrap() = Some(gate.clone());
        bench.engine.attention().stir();
        gate.wait_for_work();
        let answer = |query: &str, input: &Value| {
            let told = bench.reads(bench.owner, query, input.clone());
            told.unwrap_or_else(|refusal| json!({ "refused": reason(&refusal) }))
        };
        let former = reads.each_ref().map(|(query, input)| answer(query, input));
        bench.host.open(Opened::new(bench.document())).unwrap();
        let after = reads.each_ref().map(|(query, input)| answer(query, input));
        *bench.stock.stalls.lock().unwrap() = None;
        gate.open();
        for (((query, _), former), after) in reads.iter().zip(former).zip(&after) {
            assert_ne!(
                &former, after,
                "{query}: отвечает о прежнем проекте или о нём ничего и не было"
            );
            self.0.insert(query);
        }
        after
    }
}

#[test]
fn no_reading_answers_about_the_former_project() {
    let mut switching = Switching::default();
    frames::forgets_the_former_project(&mut switching);
    importing::forgets_the_former_project(&mut switching);
    masks::forgets_the_former_project(&mut switching);
    objects::forgets_the_former_project(&mut switching);
    pages::forgets_the_former_project(&mut switching);
    speech::forgets_the_former_project(&mut switching);
    steady::forgets_the_former_project(&mut switching);
    voices::forgets_the_former_project(&mut switching);

    let bench = Bench::new();
    let declared = bench.engine.works.port.readings.iter();
    let declared: BTreeSet<String> = declared
        .map(|(capability, _)| capability.id.clone())
        .collect();
    let checked = switching.0.into_iter().chain(OF_THE_MACHINE);
    let checked = checked.chain(CHECKED_IN_THE_WINDOW);
    let checked: BTreeSet<String> = checked.map(str::to_owned).collect();
    assert_eq!(
        checked, declared,
        "новое чтение службы добавляют и в эту проверку"
    );
}
