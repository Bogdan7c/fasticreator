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
