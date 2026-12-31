//! Входы служб: названо ли всё прочитанное.
use super::*;

/// У каждой настоящей службы, какая бы ни прибавилась.
#[test]
fn every_service_names_all_it_reads() {
    for service in all() {
        service.prove_its_inputs();
    }
}

/// Проверка обязана ловить: подстава читает имя дорожки, а входом его не называет.
#[test]
#[should_panic(expected = "/project/tracks/0/name")]
fn a_forgotten_input_is_found() {
    proof::prove(&stands::Forgetful);
}

/// Ключ дела держится на том, что названо входом. Ревизия в нём значила бы новый заказ после каждой правки, и неудачного тоже.
#[test]
fn a_key_does_not_change_for_nothing() {
    prove_stocking(false);
}

#[test]
#[should_panic(expected = "ключ меняется от того, что входом не названо")]
fn a_key_with_a_revision_is_found() {
    prove_stocking(true);
}

fn prove_stocking(is_fickle: bool) {
    let stock = Arc::<Stock>::default();
    stock.is_open.store(true, Ordering::SeqCst);
    stock.is_fickle.store(is_fickle, Ordering::SeqCst);
    let proof::Trial::On(stage) = proof::Stage::of(self_ordered::film_of(2), json!({})) else {
        unreachable!("это монтаж");
    };
    proof::prove_keys(&Stocking(stock), &stage);
}
