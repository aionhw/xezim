//! §9.4.3, §4.4.2: a store to a class property from a compiled class method
//! promotes a parked `wait` on that property in the same Active region, as the
//! interpreter's write does. It used to only note the name for the next full
//! drain, so with an edge-woken writer the waiter resumed after the NBA region
//! (aionhw/xezim#2444: once `uvm_sequencer::item_done` was compiled, the
//! sequence in `finish_item` resumed after another driver's
//! `uvm_wait_for_nba_region`, and that driver's `try_next_item` got null).
//! Covers the fast setter accessor and the general `StoreClassMember` store.

use std::process::Command;

#[test]
fn compiled_property_store_wakes_waiter_before_nba() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/compiled_prop_store_wakes_waiter.sv"
    );
    for compile in ["0", "1"] {
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "--simulate", "--error-exit", fixture])
            .env("XEZIM_COMPILE_METHODS", compile)
            .env("XEZIM_METHOD_TIER", "0")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.status.success() && text.contains("PASS") && !text.contains("FAIL"),
            "XEZIM_COMPILE_METHODS={compile}: {text}"
        );
    }
}
