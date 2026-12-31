//! IEEE 1800-2023 §6.22.5, §6.24.3: class handles are type incompatible
//! with all other types, so a bit-stream cast of a CLASS HANDLE to an
//! integral type (`p = bit[31:0]'(h)`) is a compile-time rejection in
//! strict mode. Xcelium and Verilator reject it; Questa accepts it as a
//! vendor extension (yielding the handle's integer value) — xezim follows
//! the standard unless the user opts in with `--relax-class-handle-cast`.
//!
//! This file is the strict complement of `bitstream_cast_dynamic_members`,
//! which runs that same Questa-extension case under the relax switch. Here
//! the relax switch is OFF (the default), so the illegal cast must be
//! rejected. The `bitstream_cast_dynamic_members` test explicitly restores
//! the flag to false after setting it, so this test is order-independent
//! and always sees the strict default.

use xezim::simulate;

/// Serializes the two class-handle-cast tests that drive the process-global
/// `--relax-class-handle-cast` flag, so a concurrent sibling cannot flip the
/// flag mid-simulate (`bitstream_cast_dynamic_members::cast_from_dynamic_member_struct_class_assoc`
/// holds this same lock). Rust runs tests in a binary in parallel, and the
/// relax flag is a process-global consulted deep inside `simulate`, so the
/// two otherwise-racing tests must take turns.
pub(crate) static RELAX_CAST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The exact `cast_from_dynamic_member_struct_class_assoc` source, which
/// contains `p = bit[31:0]'(h);` where `h` is a class handle.
const SRC: &str = r#"
module top;
  typedef struct {bit a[$]; shortint b;} s_t;
  typedef struct {byte a[$]; shortint b;} s2_t;
  typedef struct {bit [15:0] f; byte d[];} d_t;
  typedef struct {int q[$];} w_t;
  typedef bit q_t[$];
  class C;
    int x;
    function new(int a); x = a; endfunction
  endclass
  s_t s; s2_t s2; d_t d; w_t w; q_t q; C h; int aa[int];
  bit [31:0] p; bit [63:0] wide;
  initial begin
    s = '{'{1, 0, 1, 1}, 67};
    q = q_t'(s);
    $display("T|%0d %0d%0d%0d%0d %0d", q.size(), q[0], q[1], q[2], q[3],
             {q[12], q[13], q[14], q[15], q[16], q[17], q[18], q[19]});
    s = '{'{1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1}, 67};
    p = int'(s);
    $display("T|%h %0d", p, $bits(s));
    s2 = '{'{1, 2}, 67};
    d = d_t'(s2);
    $display("T|%h %0d %h %0d", d.f, d.d.size(), d.d[0], d.d[1]);
    w.q = '{32'h1, 32'h2};
    wide = bit[63:0]'(w);
    $display("T|%h", wide);
    h = new(32'hcafe_f00d);
    p = bit[31:0]'(h);
    $display("T|%h", p);
    aa = '{2: 6, 1: 5};
    wide = bit[63:0]'(aa);
    $display("T|%h", wide);
  end
endmodule
"#;

/// Without `--relax-class-handle-cast`, casting a class handle to an
/// integral type is rejected (IEEE 1800-2023 §6.22.5/§6.24.3).
#[test]
fn class_handle_cast_rejected_without_relax() {
    let _g = RELAX_CAST_LOCK.lock().unwrap();
    // Be explicit so a leaked flag cannot change this.
    xezim::compiler::simulator::set_relax_class_handle_cast(false);
    let err = match simulate(SRC, 100_000) {
        Ok(_) => panic!("class-handle→integral cast must be rejected in strict mode"),
        Err(e) => e,
    };
    assert!(
        err.contains("cannot cast a class handle"),
        "unexpected error text: {}",
        err
    );
}