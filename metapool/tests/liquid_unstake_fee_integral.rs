// internal_get_discount_basis_points() gives the marginal fee rate at a single pool level. The
// previous liquid_unstake applied that rate -- computed at the *post*-trade (most depleted, thus
// worst) pool level -- to the *entire* traded amount. That means splitting one large
// liquid_unstake into several smaller ones let every piece but the last see a less-depleted
// (cheaper) pool, so the *total* fee paid for the same total NEAR removed shrank the more finely
// the trade was split -- extracting more value from the NSLP/treasury/operator/developers than
// the fee schedule intends.
//
// This exercises MetaPool::internal_get_swap_fee_amount directly (the unit under test), since it
// needs no cross-contract setup and is exactly where the fix lives.
use metapool::*;
use near_sdk::json_types::ValidAccountId;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, MockedBlockchain};
use std::convert::TryFrom;

const NEAR: u128 = 1_000_000_000_000_000_000_000_000;

fn vid(s: &str) -> ValidAccountId {
    ValidAccountId::try_from(s).unwrap()
}

fn setup() -> MetaPool {
    testing_env!(VMContextBuilder::new()
        .current_account_id(vid("meta-pool.near"))
        .predecessor_account_id(vid("meta-pool.near"))
        .signer_account_id(vid("meta-pool.near"))
        .account_balance(1_000_000 * NEAR)
        .build());
    let mut mp = MetaPool::new(
        "owner.near".into(),
        "treasury.near".into(),
        "operator.near".into(),
        "meta-token.near".into(),
    );
    mp.nslp_liquidity_target = 1_000 * NEAR;
    mp.nslp_max_discount_basis_points = 180; // 1.8%
    mp.nslp_min_discount_basis_points = 25; // 0.25%
    mp
}

#[test]
fn splitting_a_trade_no_longer_reduces_the_total_fee_paid() {
    let mp = setup();
    // pool starts well inside the linear ramp, and the trade crosses target on the way down
    let available = 1_400 * NEAR;
    let total_out = 800 * NEAR; // ends at near_after = 600 NEAR, inside [0, target]

    let fee_lump = mp.internal_get_swap_fee_amount(available, total_out);

    // the same total removed, split into 8 equal back-to-back pieces
    let pieces = 8u128;
    let piece = total_out / pieces;
    let mut running_available = available;
    let mut fee_split_total: u128 = 0;
    for _ in 0..pieces {
        let fee_piece = mp.internal_get_swap_fee_amount(running_available, piece);
        fee_split_total += fee_piece;
        running_available -= piece; // the NEAR actually leaves the pool, same as a real sequence of calls
    }

    // Each piece's midpoint-rule bp is computed with an integer floor division, which can
    // round the kept rate up by just under 1 basis point per piece landing in the linear
    // region. That is bounded, residual integer-truncation slack -- at most about one basis
    // point of the *traded amount* overall (independent of how many pieces it is split into) --
    // not the gross, trade-size-proportional, up-to-(max_bp - min_bp) gap the old point-rate
    // formula left open. This is the same order of rounding the codebase already accepts
    // elsewhere (e.g. apply_pct/proportional's own floor division).
    let rounding_slack = total_out / 10_000 + pieces;
    assert!(
        fee_split_total + rounding_slack >= fee_lump,
        "splitting into {} pieces must cost essentially the same total fee as one trade, not \
         less: lump={} split_total={}",
        pieces,
        fee_lump,
        fee_split_total
    );
    // and obviously must not cost dramatically more either (would signal a different bug)
    assert!(
        fee_split_total <= fee_lump + rounding_slack,
        "split total ({}) should not exceed the lump fee ({}) by more than rounding",
        fee_split_total,
        fee_lump
    );
}

#[test]
fn old_point_rate_formula_would_have_let_splitting_pay_meaningfully_less() {
    // Sanity check on the exploit this closes: reproduce the OLD (buggy) formula inline and
    // show it really did let a split sale pay substantially less than a lump sale, so the
    // fix above is closing a real, not hypothetical, gap.
    let mp = setup();
    let available = 1_400 * NEAR;
    let total_out = 800 * NEAR;

    fn old_formula(mp: &MetaPool, available_near: u128, nears_requested: u128) -> u128 {
        if available_near <= nears_requested {
            return (mp.nslp_max_discount_basis_points as u128 * nears_requested) / 10_000;
        }
        let near_after = available_near - nears_requested;
        let bp = if near_after >= mp.nslp_liquidity_target {
            mp.nslp_min_discount_basis_points as u128
        } else {
            let range = (mp.nslp_max_discount_basis_points - mp.nslp_min_discount_basis_points) as u128;
            let proportional_bp = range * near_after / mp.nslp_liquidity_target;
            mp.nslp_max_discount_basis_points as u128 - proportional_bp
        };
        (bp * nears_requested) / 10_000
    }

    let fee_lump = old_formula(&mp, available, total_out);

    let pieces = 8u128;
    let piece = total_out / pieces;
    let mut running_available = available;
    let mut fee_split_total: u128 = 0;
    for _ in 0..pieces {
        fee_split_total += old_formula(&mp, running_available, piece);
        running_available -= piece;
    }

    assert!(
        fee_split_total < fee_lump,
        "expected the unfixed point-rate formula to let splitting pay less \
         (lump={}, split_total={})",
        fee_lump,
        fee_split_total
    );
}

#[test]
fn a_trade_fully_inside_one_region_matches_the_old_point_rate_exactly() {
    // When a trade is small enough that near_after and available both land in the same flat
    // region (fully above target, or the pool is fully drained), the point rate and the
    // integral agree exactly -- there is no curve to integrate across.
    let mp = setup();

    // both ends comfortably above target: flat min rate the whole way
    let available = 5_000 * NEAR;
    let nears_out = 100 * NEAR; // near_after = 4_900 NEAR, still >= target (1_000 NEAR)
    let fee = mp.internal_get_swap_fee_amount(available, nears_out);
    let expected = (mp.nslp_min_discount_basis_points as u128 * nears_out) / 10_000;
    assert_eq!(fee, expected);

    // pool fully drained in one shot: flat max rate, same as before
    let available2 = 50 * NEAR;
    let nears_out2 = 60 * NEAR;
    let fee2 = mp.internal_get_swap_fee_amount(available2, nears_out2);
    let expected2 = (mp.nslp_max_discount_basis_points as u128 * nears_out2) / 10_000;
    assert_eq!(fee2, expected2);
}
