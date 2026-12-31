//! IEEE 1800-2023 §6.24.3, §11.4.14.1, §11.4.14.3: a bit-stream cast
//! whose source or destination contains a dynamically sized member —
//! a queue, dynamic array or associative array member of an unpacked
//! struct, a class handle, an associative array — packs and unpacks
//! member by member. The first dynamically sized member of the
//! destination is sized from the bits the fixed members leave and
//! every later one is emptied. `$bits` of such a struct (§20.6.2) is
//! the size of what it holds now.

use crate::sim_output::tagged_payloads as lines;

/// Casting bits into a struct with a dynamic member sizes that member
/// greedily, wherever it sits; a second dynamic member stays empty.
#[test]
fn cast_into_dynamic_member_struct() {
    let got = lines(
        r#"
module top;
  typedef struct {shortint f; byte d[];} d_t;
  typedef struct {byte d[]; bit [7:0] f;} e_t;
  typedef struct {byte d1[]; byte d2[];} two_t;
  typedef struct {byte a[$]; bit b;} q_t;
  typedef struct {byte len; byte pay[];} p_t;
  typedef byte ch_t[$];
  d_t d; e_t e; two_t two; q_t q; p_t p; ch_t ch;
  initial begin
    d = d_t'(64'h1122334455667788);
    $display("T|%h %0d %h %h", d.f, d.d.size(), d.d[0], d.d[5]);
    e = e_t'(24'habcdef);
    $display("T|%h %0d %h %h", e.f, e.d.size(), e.d[0], e.d[1]);
    two = two_t'(40'h0102030405);
    $display("T|%0d %0d %h %h", two.d1.size(), two.d2.size(), two.d1[0], two.d1[4]);
    q = q_t'(33'h1_01020304);
    $display("T|%0d %0d %h %h", q.a.size(), q.b, q.a[0], q.a[1]);
    ch = '{8'd1, 8'd2, 8'd3, 8'd4};
    p = p_t'(ch);
    $display("T|%0d %0d %h %h", p.len, p.pay.size(), p.pay[0], p.pay[2]);
    {>>{d}} = 48'h99aabbccddee;
    $display("T|%h %0d %h %h", d.f, d.d.size(), d.d[0], d.d[3]);
    d = {>>{32'h01020304}};
    $display("T|%h %0d %h %h", d.f, d.d.size(), d.d[0], d.d[1]);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "1122 6 33 88",
            "ef 2 ab cd",
            "5 0 01 05",
            "4 0 80 81",
            "1 3 02 04",
            "99aa 4 bb ee",
            "0102 2 03 04",
        ]
    );
}

/// Casting out of a struct with a queue member, a class handle and an
/// associative array packs the members and entries in order.
#[test]
fn cast_from_dynamic_member_struct_class_assoc() {
    // The bare `p = bit[31:0]'(h)` line casts a CLASS HANDLE to an integral.
    // IEEE 1800-2023 §6.22.5 treats class handles as type incompatible with
    // all other types, so strict xezim rejects it (matching Xcelium and
    // Verilator); Questa accepts it as an extension and yields the handle's
    // value. This test exercises the Questa-style extension under
    // `--relax-class-handle-cast` and resets so the rest of the suite sees
    // the strict default (see also
    // `bitstream_cast_dynamic_members_strict::class_handle_cast_rejected`).
    let _g = crate::bitstream_cast_dynamic_members_strict::RELAX_CAST_LOCK.lock().unwrap();
    xezim::compiler::simulator::set_relax_class_handle_cast(true);
    let got = lines(
        r#"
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
"#,
    );
    xezim::compiler::simulator::set_relax_class_handle_cast(false);
    drop(_g);
    assert_eq!(got, [
            "20 1011 67",
            "ffff0043 32",
            "0102 2 00 67",
            "0000000100000002",
            "cafef00d",
            "0000000500000006",
        ]
    );
}

/// A nested struct and a class member stream their contents, and
/// `$bits` follows the current contents.
#[test]
fn nested_and_class_members() {
    let got = lines(
        r#"
module top;
  typedef struct {byte a; byte b;} inner_t;
  typedef struct {inner_t inner; byte d[$];} outer_t;
  class C; int x; byte q[$]; endclass
  typedef struct {C h; byte b;} wrap_t;
  outer_t o; wrap_t w; bit [55:0] wide;
  initial begin
    o = outer_t'(40'h1122334455);
    $display("T|%h %h %0d %h %h %0d", o.inner.a, o.inner.b, o.d.size(),
             o.d[0], o.d[2], $bits(o));
    wide = 40'(o);
    $display("T|%h", wide);
    w.h = new;
    w.h.x = 32'h12345678;
    w.h.q = '{8'h9a, 8'hbc};
    w.b = 8'hde;
    wide = 56'(w);
    $display("T|%h %0d", wide, $bits(w));
  end
endmodule
"#,
    );
    assert_eq!(got, ["11 22 3 33 55 40", "00001122334455", "123456789abcde 56"]);
}
