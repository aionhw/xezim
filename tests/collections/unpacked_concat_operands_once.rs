//! IEEE 1800-2023 §10.10 (#2107): an unpacked array concatenation assigned
//! to a queue. Each operand is evaluated once, also in a design with
//! associative arrays, where looking an operand up as one evaluated its
//! side-effecting index (`m[i++]`) or receiver call (`get().ql`) a second
//! time. §10.10.3: braces around a queue operand (`{0, {q, 9}}`) splice its
//! elements instead of losing them; any other braced item is one element.

fn lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// Verilator 5.046 prints the same lines but for two. It makes both `bump()`
/// calls before reading either `.v`, where each operand here is read before
/// the next is evaluated. It appends `{pc, insn}` as two elements, where it
/// is one vector concatenation here (see the next test).
#[test]
fn operands_with_side_effects_are_evaluated_once() {
    let out = lines(
        r#"
module top;
  class Box; int ql[$]; int data; endclass
  class C; int v; endclass
  Box bx;
  C obj;
  int gets, i;
  byte m[int];
  byte qb[$];
  logic [15:0] q16[$];
  int qc[$];
  logic [63:0] rows[2][$];
  bit [31:0] pc = 32'h10, insn = 32'h20;
  function automatic int f(); gets++; return 7; endfunction
  function automatic Box get(); gets++; return bx; endfunction
  function automatic C bump(); obj.v++; return obj; endfunction
  initial begin
    bx = new; bx.ql = {7, 8}; bx.data = 5; obj = new;
    m[0] = 8'h11; m[1] = 8'h22;
    i = 0; qb = {m[i++]};
    $display("T|{m[i++]} i=%0d %0d:%h", i, qb.size(), qb[0]);
    i = 0; qb = {m[i++], 8'h55};
    $display("T|{m[i++], 8'h55} i=%0d %0d:%h %h", i, qb.size(), qb[0], qb[1]);
    i = 0; qb = {qb, m[i++]};
    $display("T|{qb, m[i++]} i=%0d %0d:%h %h %h", i, qb.size(), qb[0], qb[1], qb[2]);
    i = 0; q16 = {{m[i++], 8'h00}};
    $display("T|{{m[i++], 8'h00}} i=%0d %0d:%h", i, q16.size(), q16[0]);
    gets = 0; qc = {get().ql};
    $display("T|{get().ql} gets=%0d %0d:%0d %0d", gets, qc.size(), qc[0], qc[1]);
    gets = 0; qc = {get().ql, 9};
    $display("T|{get().ql, 9} gets=%0d %0d:%0d %0d %0d", gets, qc.size(), qc[0], qc[1], qc[2]);
    gets = 0; qc = {get().data};
    $display("T|{get().data} gets=%0d %0d:%0d", gets, qc.size(), qc[0]);
    qc = {bump().v, bump().v};
    $display("T|{bump().v, bump().v} v=%0d %0d:%0d %0d", obj.v, qc.size(), qc[0], qc[1]);
    gets = 0; qc = {5, 6}; qc = {qc, f()};
    $display("T|{qc, f()} gets=%0d %0d:%0d %0d %0d", gets, qc.size(), qc[0], qc[1], qc[2]);
    rows[0] = {rows[0], {pc, insn}};
    insn = 32'h24;
    rows[0] = {rows[0], {pc, insn}};
    $display("T|rows[0] %0d:%h %h %0d", rows[0].size(), rows[0][0], rows[0][1], rows[1].size());
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|{m[i++]} i=1 1:11",
            "T|{m[i++], 8'h55} i=1 2:11 55",
            "T|{qb, m[i++]} i=1 3:11 55 11",
            "T|{{m[i++], 8'h00}} i=1 1:1100",
            "T|{get().ql} gets=1 2:7 8",
            "T|{get().ql, 9} gets=1 3:7 8 9",
            "T|{get().data} gets=1 1:5",
            "T|{bump().v, bump().v} v=2 2:1 2",
            "T|{qc, f()} gets=1 3:5 6 7",
            "T|rows[0] 2:0000001000000020 0000001000000024 0",
        ]
    );
}

/// §10.10.3 gives braces around a queue operand no meaning: they cannot
/// form a vector concatenation, which takes no unpacked operand. Verilator
/// 5.046 splices the queue's elements in every form here but
/// `{rows, {pc, insn}}`, where it appends `pc` and `insn` as two elements.
/// That braced item is a vector concatenation: one 64-bit element.
#[test]
fn braces_around_a_queue_operand_splice_it() {
    let out = lines(
        r#"
module top;
  int q[$], q3[$], q4[$], q5[$], q6[$];
  int calls;
  bit [31:0] pc = 32'h10, insn = 32'h20;
  bit [63:0] rows[$];
  int a[$] = {1, 2};
  int b[$] = {0, {a, 9}};
  class K;
    static int sa[$] = {1, 2};
    int kb[$] = {0, {sa, 9}};
  endclass
  K k;
  typedef int iq_t[$];
  function automatic iq_t qret(); calls++; return {5, 6}; endfunction
  initial begin
    k = new;
    q = {5, 6};
    q3 = {0, {q, 9}};
    $display("T|{0, {q, 9}} %0d:%0d %0d %0d %0d", q3.size(), q3[0], q3[1], q3[2], q3[3]);
    q4 = {{q}, {q, 1}};
    $display("T|{{q}, {q, 1}} %0d:%0d %0d %0d %0d %0d", q4.size(), q4[0], q4[1], q4[2], q4[3], q4[4]);
    q5 = {0, {q[1:1], 9}};
    $display("T|{0, {q[1:1], 9}} %0d:%0d %0d %0d", q5.size(), q5[0], q5[1], q5[2]);
    calls = 0; q6 = {0, {qret(), 9}};
    $display("T|{0, {qret(), 9}} calls=%0d %0d:%0d %0d %0d %0d", calls, q6.size(), q6[0], q6[1], q6[2], q6[3]);
    rows = {64'h1};
    rows = {rows, {pc, insn}};
    $display("T|{rows, {pc, insn}} %0d:%h %h", rows.size(), rows[0], rows[1]);
    $display("T|init b %0d:%0d %0d %0d %0d", b.size(), b[0], b[1], b[2], b[3]);
    $display("T|init kb %0d:%0d %0d %0d %0d", k.kb.size(), k.kb[0], k.kb[1], k.kb[2], k.kb[3]);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|{0, {q, 9}} 4:0 5 6 9",
            "T|{{q}, {q, 1}} 5:5 6 5 6 1",
            "T|{0, {q[1:1], 9}} 3:0 6 9",
            "T|{0, {qret(), 9}} calls=1 4:0 5 6 9",
            "T|{rows, {pc, insn}} 2:0000000000000001 0000001000000020",
            "T|init b 4:0 1 2 9",
            "T|init kb 4:0 1 2 9",
        ]
    );
}
