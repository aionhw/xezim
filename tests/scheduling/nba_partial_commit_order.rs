//! §4.6 b), §10.4.2: nonblocking updates to one variable commit in the order
//! they were scheduled. A whole-variable update after a partial one wins; a
//! partial update after a whole one lands on top of it; and a partial update
//! with no whole one is applied to the value the variable holds in the NBA
//! region, so a blocking write to its other bits in the meantime survives
//! (#1050). Expected values are the reference simulator's.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("rejected: {e}"));
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// A partial update followed by a blocking write to the variable's other
/// bits, in one process and across two; a whole update after a partial one
/// of an unknown variable.
#[test]
fn a_partial_update_keeps_a_later_blocking_write_to_other_bits() {
    assert_eq!(
        lines(
            r#"module t;
  typedef struct packed { logic vld; logic [7:0] addr; } p_t;
  p_t q, qb; logic [7:0] w, vb, x;
  event e;
  initial begin
    q = '0; qb = '0; vb = 0; w = 0;
    #1;
    q.vld <= 1'b1;
    q.addr = 8'h55;
    {w[7], w[0]} <= 2'b11;
    w[3:1] = 3'b111;
    x[3:0] <= 4'h5;
    x <= x + 1;
    #1 $display("I q.vld=%b q.addr=%h w=%h x=%h", q.vld, q.addr, w, x);
    #1 vb[7:6] <= 2'b11; qb.vld <= 1'b1; -> e;
    #1 $display("X vb=%h qb.vld=%b qb.addr=%h", vb, qb.vld, qb.addr);
    $finish;
  end
  initial begin @e; vb[1] = 1'b1; qb.addr = 8'h77; end
endmodule
"#
        ),
        [
            r#"I q.vld=1 q.addr=55 w=8f x=xx"#,
            r#"X vb=c2 qb.vld=1 qb.addr=77"#,
        ]
    );
}

/// The partial-then-whole order on a module variable, its reverse and a
/// triple, a variable indexed part-select, a concatenation, an interface
/// variable, a submodule variable, a package variable, an unpacked-array
/// element, a class property, a static property, a task, a virtual interface
/// and an intra-assignment delay.
#[test]
fn partial_and_whole_updates_commit_in_schedule_order_in_every_scope() {
    assert_eq!(
        lines(
            r#"// partial/whole NBA ordering across contexts and lvalue kinds
package pk; typedef struct packed { logic vld; logic [6:0] d; } p_t; p_t pv; endpackage
interface ifc; import pk::*; p_t b; modport mp(output b); endinterface
module sub; import pk::*; p_t s; endmodule
module t;
  import pk::*;
  p_t m, m2, m3, m4, arr[2]; logic [15:0] v, v2; int sel = 1;
  ifc i(); sub u();
  logic clk = 0;
  class C; p_t p; logic [63:0] w; static p_t sp; endclass
  C c;
  task tk; m4.vld <= 1'b0; m4 <= 8'hFF; endtask
  task automatic drive(virtual ifc vi); vi.b.vld <= 1'b0; vi.b <= 8'hC3; endtask
  initial begin
    c = new;
    m = 0; m2 = 0; m3 = 0; v = 0; v2 = 0; i.b = 0; u.s = 0; pv = 0; arr[0] = 0; arr[1] = 0; m4 = 0;
    c.p = 0; C::sp = 0;
    #1;
    m.vld <= 1'b0; m <= 8'hFF;
    m2 <= 8'hFF; m2.vld <= 1'b0;
    m3.d[3:0] <= 4'h0; m3 <= 8'hFF; m3.d[1] <= 1'b0;
    v[sel*4 +: 4] <= 4'h0; v <= 16'hFFFF;
    {v2[15:12], v2[3:0]} <= 8'h00; v2 <= 16'hFFFF;
    i.b.vld <= 1'b0; i.b <= 8'hFF;
    u.s.vld <= 1'b0; u.s <= 8'hFF;
    pk::pv.vld <= 1'b0; pk::pv <= 8'hFF;
    arr[1].vld <= 1'b0; arr[1] <= 8'hFF;
    c.p.vld <= 1'b0; c.p <= 8'hFF;
    C::sp.vld <= 1'b0; C::sp <= 8'hFF;
    tk();
    #1;
    $display("m=%h m2=%h m3=%h v=%h v2=%h i.b=%h u.s=%h pv=%h arr1=%h c.p=%h sp=%h m4=%h", m, m2, m3, v, v2, i.b, u.s, pk::pv, arr[1], c.p, C::sp, m4);
    drive(i);
    #1 $display("vif i.b=%h", i.b);
    // partial NBA with #0 / #1 intra delay then whole
    m.vld <= #1 1'b0; m <= 8'h11;
    #2 $display("delay m=%h", m);
    // whole then partial then later blocking
    m <= 8'h0F; m.vld <= 1'b1; m.d[0] = 1'b0;
    #1 $display("wpb m=%h", m);
    $finish;
  end
endmodule
"#
        ),
        [
            r#"m=ff m2=7f m3=fd v=ffff v2=ffff i.b=ff u.s=ff pv=ff arr1=ff c.p=ff sp=ff m4=ff"#,
            r#"vif i.b=c3"#,
            r#"delay m=11"#,
            r#"wpb m=8f"#,
        ]
    );
}

/// A partial update after a whole one: a member bit, an ascending member's
/// part- and bit-select, a packed-array member, an indexed part-select, a
/// concatenation, an unpacked-array element's member, ascending vectors and
/// a two-dimensional packed array; then partial updates followed by blocking
/// writes, and partial-whole-partial sequences.
#[test]
fn a_partial_update_after_a_whole_one_lands_on_its_bits() {
    assert_eq!(
        lines(
            r#"// whole-then-partial and partial-then-whole over many lvalue shapes
module t;
  typedef struct packed { logic vld; logic [0:7] asc; logic [7:0] d; logic [1:0][3:0] nib; } s_t;
  s_t a, b, c, e, f, g, h, k, arr[2], arr2[2];
  logic [15:0] v, w2; logic [0:15] va;
  logic [3:0][3:0] mda;
  int i = 2;
  initial begin
    a = '0; b = '0; c = '0; e = '0; f = '0; g = '0; h = '0; k = '0; arr[0] = '0; arr[1] = '0; arr2[0] = '0; arr2[1] = '0;
    v = 0; w2 = 0; va = 0; mda = 0;
    #1;
    // whole then partial: the partial must land on top of the whole
    a <= '1; a.d[3] <= 1'b0;
    b <= '1; b.asc[0:3] <= 4'h0;
    c <= '1; c.asc[i] <= 1'b0;
    e <= '1; e.nib[1] <= 4'h0;
    f <= '1; f.d[i+:2] <= 2'b00;
    g <= '1; {g.vld, g.d[0]} <= 2'b00;
    arr[1] <= '1; arr[1].d[7:4] <= 4'h0;
    v <= 16'hFFFF; v[i*4 +: 4] <= 4'h0;
    va <= 16'hFFFF; va[0:3] <= 4'h0; va[i +: 2] <= 2'b00;
    mda <= '1; mda[2][1:0] <= 2'b00; mda[1] <= 4'h0;
    #1;
    $display("a=%h b=%h c=%h e=%h f=%h g=%h arr1=%h v=%h va=%h mda=%h", a, b, c, e, f, g, arr[1], v, va, mda);
    // partial then blocking write to other bits, same step
    h.vld <= 1'b1; h.d = 8'h5A;
    k.asc[1] <= 1'b1; k.asc[7] = 1'b1;
    arr2[0].d[0] <= 1'b1; arr2[0].vld = 1'b1;
    w2[15:12] <= 4'hF; w2[0] = 1'b1;
    #1;
    $display("h=%h k=%h arr2_0=%h w2=%h", h, k, arr2[0], w2);
    // partial, whole, partial; and partial twice to one member
    a.d <= 8'h11; a <= '0; a.vld <= 1'b1; a.d[0] <= 1'b1;
    b.d <= 8'h22; b.d[7:4] <= 4'h3;
    #1;
    $display("a=%h b=%h", a, b);
    $finish;
  end
endmodule
"#
        ),
        [
            r#"a=1fff7ff b=10fffff c=1dfffff e=1ffff0f f=1fff3ff g=0fffeff arr1=1ff0fff v=f0ff va=0fff mda=fc0f"#,
            r#"h=1005a00 k=0410000 arr2_0=1000100 w2=f001"#,
            r#"a=1000100 b=10f32ff"#,
        ]
    );
}

/// §10.4.2: a quiet partial NBA can be elided only against the pending value
/// when another write has already been queued for this destination.
#[test]
fn wide_overlapping_slices_merge_across_word_boundaries() {
    assert_eq!(
        lines(include_str!("wide_partial_nba.sv")),
        [
            "NBA 00000000000000 z x",
            "NBA 00000101001010 z x",
            "NBA 00000101001010 z x",
            "NBA 01011110001010 z x",
            "NBA 00000000001010 z x",
            "NBA 0001xz0z1xx000 z x",
            "NBA 00000000000000 z x",
            "NBA 00000000000000 z x",
        ]
    );
}

/// The same order when compiled code schedules some of the updates and the
/// interpreter the others. A store through a run-time slice of an ascending
/// vector, or through a run-time slice of a structure's ascending member, is
/// interpreted; it used to commit after every compiled store of the block.
/// `j` and `k` hold a compiled store on each side of an interpreted one, and
/// `n` stores the value it already has. The values match the reference simulator.
#[test]
fn compiled_and_interpreted_updates_commit_in_schedule_order() {
    let src = r#"
module t;
  typedef struct packed { logic [7:0] x; logic [0:7] y; } s_t;
  logic clk = 0, en = 1;
  int i = 14;
  logic [3:0] v = 4'h2;
  logic [0:31] a = 0, b = 0, c = 0, d = 0, e = 0, f = 0, g = 0, h = 0, j = 0, k = 0, n = 32'h5;
  logic [31:0] w = 0;
  logic [0:71] z = 0;
  s_t s = 0, u = 0;
  logic [0:15] m [4];
  always @(posedge clk) begin a[i +: 4] <= v; a <= 32'h5; end
  always @(posedge clk) begin b <= 32'h5; b[i +: 4] <= v; end
  always @(posedge clk) begin c[i +: 4] <= v; c[i] <= 1; end
  always @(posedge clk) begin d[i -: 4] <= v; if (en) d <= 32'h5; end
  always @(posedge clk) begin e[12:15] <= v; e <= 32'h5; end
  always @(posedge clk) begin f[i +: 4] <= v; f[12:15] <= 4'hf; end
  always @(posedge clk) begin g[i +: 4] <= v; g[16] <= 0; g[i] <= 1; end
  always @(posedge clk) begin h[i] <= 1; h[i +: 4] <= v; end
  always @(posedge clk) begin j[0:3] <= 4'hf; j[i +: 4] <= v; j[4:7] <= 4'ha; j[2 +: 4] <= 0; end
  always @(posedge clk) begin k <= '1; k[i +: 4] <= v; k[0:15] <= 16'h1234; end
  always @(posedge clk) begin n[i +: 4] <= v; n <= 32'h5; end
  always @(posedge clk) begin w[i +: 4] <= v; w[i] <= 1; w[17:16] <= 2'b11; end
  always @(posedge clk) begin z[i +: 4] <= v; z[i] <= 1; z[64:71] <= 8'h5a; end
  always @(posedge clk) begin s.y[i - 10 +: 2] <= 1; s.y <= 8'h3; end
  always @(posedge clk) begin u.y[i - 10 +: 2] <= 1; u <= 16'h3; end
  always @(posedge clk) begin
    m[1][i - 10 +: 2] <= 1; m[1][4] <= 1;
    m[2][i - 10 +: 2] <= 1; m[2] <= 16'h5;
  end
  initial begin
    foreach (m[q]) m[q] = 0;
    #1 clk = 1;
    #1 $display("%h %h %h %h %h %h", a, b, c, d, e, f);
    $display("%h %h %h %h %h %h %h", g, h, j, k, n, w, z);
    $display("%h %h %h %h", s, u, m[1], m[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "00000005 00008005 00028000 00000005 00000005 000f8000",
            "00020000 00008000 c2008000 1234bfff 00000005 0003c000 00028000000000005a",
            "0003 0003 0c00 0005",
        ]
    );
}
