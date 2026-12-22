// distribute_rewards(sp_inx) captures a staking pool's *position* in the staking_pools Vec
// when it starts an async query to that pool, and its callback (on_get_sp_total_balance) later
// indexes back into self.staking_pools[sp_inx] using that captured position -- not the pool's
// account_id. remove_staking_pool only checked the pool being removed for busy_lock, then
// called Vec::remove, which shifts every later pool's index down by one. If any OTHER pool
// anywhere in the list had a callback in flight (its own busy_lock == true) when a removal
// happened, that callback's captured index could end up pointing at a different pool once the
// removal returned -- and the callback would then apply the real queried pool's reward delta
// to that unrelated pool's accounting, inflating total_for_staking (and the stNEAR share
// price) with no NEAR behind it. distribute_rewards is permissionless, so anyone can put a
// pool into the in-flight state; only the removal itself needs the operator/owner role.
use metapool::*;
use near_sdk::json_types::ValidAccountId;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, MockedBlockchain};
use std::convert::TryFrom;

const NEAR: u128 = 1_000_000_000_000_000_000_000_000;

fn vid(s: &str) -> ValidAccountId {
    ValidAccountId::try_from(s).unwrap()
}

fn setup_as(predecessor: &str) -> MetaPool {
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid(predecessor))
        .account_balance(1_000_000 * NEAR)
        .build());
    MetaPool::new(
        "owner.near".into(),
        "treasury.near".into(),
        "operator.near".into(),
        "meta-token.near".into(),
    )
}

fn pool(account_id: &str, staked: u128, unstaked: u128, busy: bool) -> StakingPoolInfo {
    let mut sp = StakingPoolInfo::default();
    sp.account_id = account_id.to_string();
    sp.staked = staked;
    sp.unstaked = unstaked;
    sp.busy_lock = busy;
    sp
}

#[test]
#[should_panic(expected = "operation in flight")]
fn operator_cannot_remove_a_pool_while_an_unrelated_pool_has_a_callback_in_flight() {
    let mut mp = setup_as("operator.near");
    // pool 0 is empty and otherwise removable...
    mp.staking_pools.push(pool("empty-pool.pool.near", 0, 0, false));
    // ...but pool 1 has a distribute_rewards callback in flight right now
    mp.staking_pools.push(pool("busy-pool.pool.near", 500 * NEAR, 0, true));

    mp.remove_staking_pool(0);
}

#[test]
fn operator_can_remove_a_pool_when_nothing_else_is_busy() {
    let mut mp = setup_as("operator.near");
    mp.staking_pools.push(pool("empty-pool.pool.near", 0, 0, false));
    mp.staking_pools.push(pool("other-pool.pool.near", 500 * NEAR, 0, false));

    mp.remove_staking_pool(0);

    assert_eq!(mp.staking_pools.len(), 1);
    assert_eq!(mp.staking_pools[0].account_id, "other-pool.pool.near");
}

#[test]
fn callback_ignores_a_result_for_an_index_that_no_longer_matches_the_queried_pool() {
    // simulates what remove_staking_pool's old, unguarded behavior would have allowed: pool 1
    // ("victim-pool") got shifted down to index 0 after some other pool ahead of it was
    // removed, while a distribute_rewards callback originally queued for index 1 against
    // "victim-pool" is still in flight. The callback must recognize the mismatch and refuse
    // to touch victim-pool's accounting.
    let mut mp = setup_as("meta-pool.near"); // #[private]: predecessor must equal current_account_id
    let victim_staked_before = 500 * NEAR;
    mp.staking_pools
        .push(pool("victim-pool.pool.near", victim_staked_before, 0, true));
    let total_for_staking_before = mp.total_for_staking;
    let total_actually_staked_before = mp.total_actually_staked;

    // the callback believes it is still querying "some-other-pool.pool.near" at index 0, but
    // that is no longer what sits there
    mp.on_get_sp_total_balance(
        0,
        "some-other-pool.pool.near".to_string(),
        near_sdk::json_types::U128(999_999 * NEAR), // an arbitrary, unrelated balance
    );

    assert_eq!(
        mp.staking_pools[0].staked, victim_staked_before,
        "victim pool's own accounting must be untouched by a result meant for a different pool"
    );
    assert!(
        mp.staking_pools[0].busy_lock,
        "victim pool's busy_lock must be left as-is (still set), not cleared by a mismatched result"
    );
    assert_eq!(
        mp.total_for_staking, total_for_staking_before,
        "no phantom rewards may be credited to the global share-price total"
    );
    assert_eq!(mp.total_actually_staked, total_actually_staked_before);
}

#[test]
fn callback_applies_the_result_normally_when_the_account_id_matches() {
    let mut mp = setup_as("meta-pool.near");
    mp.staking_pools
        .push(pool("real-pool.pool.near", 500 * NEAR, 0, true));
    let total_for_staking_before = mp.total_for_staking;

    mp.on_get_sp_total_balance(
        0,
        "real-pool.pool.near".to_string(),
        near_sdk::json_types::U128(520 * NEAR), // 20 NEAR of real rewards
    );

    assert!(!mp.staking_pools[0].busy_lock, "a matching result still clears the lock");
    assert_eq!(mp.staking_pools[0].staked, 520 * NEAR);
    assert_eq!(mp.total_for_staking, total_for_staking_before + 20 * NEAR);
}
