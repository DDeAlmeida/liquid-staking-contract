// Partial NSLP liquidity removal when the pool holds (almost) no NEAR.
// The NEAR leg is computed by difference from two floored valuations and can exceed the pool
// balance by a few yocto; it used to panic with "attempt to subtract with overflow".
use metapool::*;
use near_sdk::json_types::{U128, ValidAccountId};
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, MockedBlockchain};
use std::convert::TryFrom;
const NEAR: u128 = 1_000_000_000_000_000_000_000_000;
fn vid(s: &str) -> ValidAccountId { ValidAccountId::try_from(s).unwrap() }
fn setup(avail: u128) -> MetaPool {
    testing_env!(VMContextBuilder::new().current_account_id(vid("meta-pool.near")).predecessor_account_id(vid("lp.near")).signer_account_id(vid("lp.near")).epoch_height(100).account_balance(1_000_000 * NEAR).build());
    let mut mp = MetaPool::new("owner.near".into(), "treasury.near".into(), "operator.near".into(), "meta-token.near".into());
    mp.total_for_staking = 6_433_012_000_000_000_000_000_000_993_908;
    mp.total_stake_shares = 3_530_829_000_000_000_000_000_000_414_002;
    let mut nslp = Account::default();
    nslp.available = avail;
    nslp.stake_shares = 85_320_000_000_000_000_000_000_050_631;
    nslp.nslp_shares = 9_495_000_000_000_000_000_000_861_168;
    mp.total_available = avail;
    mp.contract_account_balance = 1_000 * NEAR;
    mp.accounts.insert(&"..NSLP..".to_string(), &nslp);
    let mut user = Account::default();
    user.nslp_shares = 3_621_607_631_426_414_724_676_292_652;
    mp.accounts.insert(&"lp.near".to_string(), &user);
    mp
}
const AMOUNT: u128 = 29_645_921_564_633_726_240_799_082_023;
#[test]
fn exit_with_no_near_in_the_pool_pays_stnear_only() {
    let mut mp = setup(0);
    let r = mp.nslp_remove_liquidity(U128(AMOUNT));
    assert_eq!(r.near.0, 0);
    assert_eq!(r.st_near.0, 16_271_488_315_603_038_668_212_398_488);
    let nslp = mp.accounts.get(&"..NSLP..".to_string()).unwrap();
    assert_eq!(nslp.available, 0);
    assert_eq!(mp.total_available, 0);
}
#[test]
fn exit_with_enough_near_in_the_pool_is_unchanged() {
    let mut mp = setup(17);
    let r = mp.nslp_remove_liquidity(U128(AMOUNT));
    assert_eq!(r.near.0, 17);
    assert_eq!(r.st_near.0, 16_271_488_315_603_038_668_212_398_488);
    assert_eq!(mp.accounts.get(&"..NSLP..".to_string()).unwrap().available, 0);
}
