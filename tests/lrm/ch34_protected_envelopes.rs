//! IEEE 1800-2023 clause 34: protected envelopes.

use crate::harness::{Order, check};

// §34.2: `pragma protect begin/end delimits plaintext source.
// §4.7: the two time-zero displays can run in either order.
#[test]
fn c34_protect_region_preserved() {
    check(
        "34_protect_region_dropped",
        include_str!("sv/34_protect_region_dropped.sv"),
        "c34_prot",
        Order::Multiset,
        &["T|34|before", "T|34|inside protect region", "T|34|after"],
        &[],
    );
}
