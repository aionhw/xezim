//! IEEE 1800-2023 clauses 36-38: VPI.

use crate::harness::{Order, check_lib};

// §38.34: vpi_put_value with vpiTransportDelay / vpiInertialDelay
#[test]
fn c38_35_put_value_delay() {
    check_lib(
        "38.35_put_value_delay",
        include_str!("sv/38.35_put_value_delay.sv"),
        include_str!("sv/38.35_put_value_delay.c"),
        "--vpi-lib",
        "t38",
        Order::Exact,
        &[
            "T|a|t=1 a=1 b=2 (expect old values)",
            "T|b|t=6 a=99 b=55 (expect 99 55)",
        ],
        &[],
    );
}

/// §9.4.2, §38.34: a zero-delay vpiInertialDelay deposit made from
/// cbReadWriteSynch (cocotb's default writes) matures in the Active region with
/// no process running. It is not the flop's own write, so
/// `always_ff @(posedge clk or negedge rst_n)` wakes on it: reset clears `q`
/// and the next clock edge after release sets it.
#[test]
fn c38_34_put_inertial_from_read_write_wakes_flop() {
    check_lib(
        "38.34_put_inertial_readwrite",
        include_str!("sv/38.34_put_inertial_readwrite.sv"),
        include_str!("sv/38.34_put_inertial_readwrite.c"),
        "--vpi-lib",
        "t38rw",
        Order::Exact,
        &["T|38.34|in reset q=0", "T|38.34|after release q=1"],
        &[],
    );
}

// §36, §37, §38.15, §38.34, §38.35, §38.36, ...: VPI handles, vpi_put_value, callbacks
#[test]
fn c38_vpi_put_value_and_callbacks() {
    check_lib(
        "c36",
        include_str!("sv/c36.sv"),
        include_str!("sv/c36.c"),
        "--vpi-lib",
        "c36",
        Order::Exact,
        &[
            "T|36|after put c=7 a=1 t=1",
            "T|36|a before delay 1 t=5",
            "T|36|a after delay 99 t=6",
            "T|36|ap fail action t=25",
        ],
        &[],
    );
}
