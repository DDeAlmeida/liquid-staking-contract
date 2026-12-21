// storage_deposit() keeps STORAGE_COST_YOCTOS of the caller's attached deposit in the
// contract's real NEAR balance (to be refunded later by storage_unregister), but never added
// that amount to contract_account_balance -- the internal-accounting figure that
// extra_balance_accumulated()/transfer_extra_balance_accumulated() use to detect and sweep
// "extra" protocol-fee income to the operator. So every registered account's storage reserve
// looked like free operator income, and once swept, storage_unregister's later refund had
// nothing backing it.
//
// Note on the mock: near-sdk's env::account_balance() returns context.account_balance +
// context.attached_deposit (the attached deposit has already landed in the real account by the
// time the call executes), so `.account_balance(..)` below is always the pre-deposit balance.
use metapool::*;
use near_sdk::json_types::ValidAccountId;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, MockedBlockchain};
use std::convert::TryFrom;

const NEAR: u128 = 1_000_000_000_000_000_000_000_000;
const STORAGE_COST_YOCTOS: u128 = NEAR / 100_000 * 125;

fn vid(s: &str) -> ValidAccountId {
    ValidAccountId::try_from(s).unwrap()
}

fn setup(account_balance: u128) -> MetaPool {
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid("meta-pool.near"))
        .signer_account_id(vid("meta-pool.near"))
        .account_balance(account_balance)
        .build());
    let mut mp = MetaPool::new(
        "owner.near".into(),
        "treasury.near".into(),
        "operator.near".into(),
        "meta-token.near".into(),
    );
    // MetaPool::new() always books contract_account_balance at 0, regardless of the account's
    // real NEAR balance at deploy time -- that mismatch is a deploy-time artifact unrelated to
    // this bug. Align it here so the invariant under test (real balance == contract_account_
    // balance whenever nothing is genuinely "extra") holds from a clean starting point.
    mp.contract_account_balance = account_balance;
    mp
}

/// account_balance here is the balance *before* this call's deposit lands.
fn as_predecessor(account_balance: u128, predecessor: &str, attached: u128) {
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid(predecessor))
        .signer_account_id(vid(predecessor))
        .account_balance(account_balance)
        .attached_deposit(attached)
        .build());
}

#[test]
fn registering_a_new_account_does_not_create_phantom_extra_balance() {
    // the contract starts with exactly its own booked balance, nothing uncounted yet
    let mut mp = setup(1_000 * NEAR);
    assert_eq!(mp.extra_balance_accumulated().0, 0);

    // a new user registers: the attached STORAGE_COST_YOCTOS lands in the account's real
    // balance (env::account_balance() == 1_000*NEAR + STORAGE_COST_YOCTOS during this call)
    as_predecessor(1_000 * NEAR, "alice.near", STORAGE_COST_YOCTOS);
    mp.storage_deposit(None, None);

    assert_eq!(
        mp.extra_balance_accumulated().0,
        0,
        "a freshly registered account's storage reserve must not look like swept-able extra \
         balance -- it is owed back to the user on storage_unregister, not operator income"
    );
}

#[test]
fn unregistering_still_has_the_real_balance_to_refund_after_a_sweep() {
    let mut mp = setup(1_000 * NEAR);

    as_predecessor(1_000 * NEAR, "alice.near", STORAGE_COST_YOCTOS);
    mp.storage_deposit(None, None);
    assert_eq!(
        mp.contract_account_balance,
        1_000 * NEAR + STORAGE_COST_YOCTOS,
        "contract_account_balance must grow by exactly the storage reserve that just landed"
    );

    // operator sweeps whatever currently looks like extra balance; with the fix there is
    // nothing uncounted, so the real balance after the sweep still has alice's reserve intact
    let new_balance = 1_000 * NEAR + STORAGE_COST_YOCTOS;
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid("operator.near"))
        .signer_account_id(vid("operator.near"))
        .account_balance(new_balance)
        .build());
    mp.transfer_extra_balance_accumulated();

    // alice unregisters (her account must be closeable: zero stNEAR/LP balance, which a fresh
    // account already is) and must get her STORAGE_COST_YOCTOS back without the contract's
    // accounting going negative or out of sync
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid("alice.near"))
        .signer_account_id(vid("alice.near"))
        .account_balance(new_balance)
        .attached_deposit(1)
        .build());
    let ok = mp.storage_unregister(None);
    assert!(ok);
    assert_eq!(
        mp.contract_account_balance, 1_000 * NEAR,
        "after the refund, accounting must be back to exactly where it started -- no balance \
         was ever actually free to sweep"
    );
}
