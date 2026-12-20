//! Same-length logical corruption in a private live writer, never production injection.
use super::*;
#[path = "../../../tests/support/delegation.rs"]
mod fixture;
use fixture::*;
#[derive(Clone, Copy)]
enum Tamper {
    Phase,
    Epoch,
    Receipt,
}
fn tamper(effect: bool, field: Tamper) {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    let receipt = f.receipt(&manifest, &decision);
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100)
        .unwrap();
    if matches!(field, Tamper::Receipt) {
        if effect {
            f.c.complete_delegated_effect(
                &f.cowner,
                &f.authority,
                &manifest,
                &decision.id,
                &receipt,
            )
            .unwrap();
        } else {
            f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt)
                .unwrap();
        }
    }
    let (store, key) = if effect {
        (&f.c, effect_key(&manifest).unwrap())
    } else {
        (&f.b, dispatch_key(&manifest))
    };
    let tx = store.db.begin_write().unwrap();
    {
        let mut table = open_coord(&tx).unwrap();
        let old = table.get(key.as_str()).unwrap().unwrap().value().to_vec();
        let mut row: serde_json::Value = serde_json::from_slice(&old).unwrap();
        match field {
            Tamper::Phase => row["phase"] = serde_json::json!(0),
            Tamper::Epoch => row["epoch"] = serde_json::json!(store.epoch + 1),
            Tamper::Receipt => {
                row["receipt"]["publication"] =
                    serde_json::json!(digest(b"different same-width receipt"))
            }
        }
        let changed = serde_json::to_vec(&row).unwrap();
        assert_eq!(changed.len(), old.len());
        table.insert(key.as_str(), changed.as_slice()).unwrap();
    }
    tx.commit().unwrap();
    if effect {
        assert!(matches!(
            f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            f.c.delegated_effect_origin(&f.cowner, &f.authority, &manifest),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            f.c.complete_delegated_effect(
                &f.cowner,
                &f.authority,
                &manifest,
                &decision.id,
                &receipt
            ),
            Err(Error::Corrupt)
        ));
        f.c.revoke_executor(&f.cowner, &manifest.id).unwrap();
    } else {
        assert!(matches!(
            f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            f.b.delegation_status(&f.a, &manifest.id),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt),
            Err(Error::Corrupt)
        ));
        f.b.revoke_manifest(&f.bowner, &manifest.id).unwrap();
    }
}
#[test]
fn dispatch_phase_cannot_be_rolled_back_for_a_second_claim() {
    tamper(false, Tamper::Phase)
}
#[test]
fn effect_phase_cannot_be_rolled_back_for_a_second_claim() {
    tamper(true, Tamper::Phase)
}
#[test]
fn dispatch_epoch_is_part_of_the_persisted_fence() {
    tamper(false, Tamper::Epoch)
}
#[test]
fn effect_epoch_is_part_of_the_persisted_fence() {
    tamper(true, Tamper::Epoch)
}
#[test]
fn dispatch_receipt_cannot_be_replaced_in_one_row() {
    tamper(false, Tamper::Receipt)
}
#[test]
fn effect_receipt_cannot_be_replaced_in_one_row() {
    tamper(true, Tamper::Receipt)
}
