// internal_get_staking_pool_requiring_unstake defaults to {sp_inx: 0, extra: 0} when no pool
// actually needs unstaking: that is indistinguishable, in its return value, from "pool 0 needs
// exactly 0". distribute_unstaking used to leave `unstake_from_orders` at its optimistic
// default (the full epoch_unstake_orders) whenever that `if gspru.extra > 0` block never ran,
// so it force-unstaked the whole epoch_unstake_orders amount from pool 0 regardless -- even
// though no pool was actually unbalanced -- which unnecessarily busy-locks pool 0 and (once its
// callback lands) resets its unstk_req_epoch_height, restarting the unlock wait for every
// already-pending delayed-unstake claim against that pool.
use metapool::*;
use near_sdk::json_types::ValidAccountId;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, MockedBlockchain};
use std::convert::TryFrom;

const NEAR: u128 = 1_000_000_000_000_000_000_000_000;

fn vid(s: &str) -> ValidAccountId {
    ValidAccountId::try_from(s).unwrap()
}

fn env() {
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid("someone.near"))
        .epoch_height(100)
        .account_balance(1_000_000 * NEAR)
        .build());
}

fn setup_balanced_pools() -> MetaPool {
    env();
    let mut mp = MetaPool::new(
        "owner.near".into(),
        "treasury.near".into(),
        "operator.near".into(),
        "meta-token.near".into(),
    );
    // Two pools, both exactly at their target weight (should_have == staked): nothing to
    // unstake from either. unstk_req_epoch_height left at a past epoch, as if their wait
    // already finished and a pending claim is ready to withdraw this epoch.
    mp.staking_pools.push(StakingPoolInfo::new("sp0.near".into(), 5000));
    mp.staking_pools.push(StakingPoolInfo::new("sp1.near".into(), 5000));
    mp.staking_pools[0].staked = 500 * NEAR;
    mp.staking_pools[1].staked = 500 * NEAR;
    mp.staking_pools[0].unstk_req_epoch_height = 50; // old: its wait is already over
    mp.total_for_staking = 1_000 * NEAR;
    mp.total_actually_staked = 1_000 * NEAR;
    // A nonzero order to unstake is still pending (e.g. users requested delayed-unstake this
    // epoch), well above the dust/gas threshold distribute_unstaking checks.
    mp.epoch_unstake_orders = 50 * NEAR;
    mp
}

#[test]
fn no_pool_needing_unstake_does_not_force_pool_0() {
    let mut mp = setup_balanced_pools();

    let did_unstake = mp.distribute_unstaking();

    assert!(
        !did_unstake,
        "no pool needed unstaking; distribute_unstaking should have been a no-op"
    );
    assert!(
        !mp.staking_pools[0].busy_lock,
        "pool 0 must not be forced into an unstake when it was not the unbalanced pool"
    );
    assert!(
        !mp.contract_busy,
        "the contract must not be left busy over an unstake that should never have started"
    );
    assert_eq!(
        mp.total_actually_staked,
        1_000 * NEAR,
        "nothing was actually unbalanced, so total_actually_staked must be untouched"
    );
    assert_eq!(
        mp.epoch_unstake_orders,
        50 * NEAR,
        "the pending order must still be there to retry once a pool genuinely needs unstaking"
    );
    assert_eq!(
        mp.staking_pools[0].unstk_req_epoch_height, 50,
        "pool 0's unlock wait must not be restarted by an unstake that never should have run"
    );
}
