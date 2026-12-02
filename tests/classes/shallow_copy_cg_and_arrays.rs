//! §8.12: shallow copy (`p2 = new p1`) nulls embedded covergroup handles
//! (LRM item 2) and copies N-D fixed arrays and fixed arrays of queues
//! independently.

use xezim::simulate;

#[test]
fn shallow_copy_nulls_embedded_covergroup() {
    let sim = simulate(
        r#"
class C;
  int x;
  covergroup cg;
    coverpoint x;
  endgroup
  function new(int v = 1);
    x = v;
    cg = new();
  endfunction
endclass
module t;
  initial begin
    C p1 = new(5);
    C p2;
    p2 = new p1;
    $display("p1_null=%0d p2_null=%0d x=%0d",
             p1.cg == null, p2.cg == null, p2.x);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["p1_null=0 p2_null=1 x=5"]);
}

#[test]
fn shallow_copy_copies_nd_arrays_and_array_of_queues() {
    let sim = simulate(
        r#"
class C;
  int a[2][3];
  int q[2][$];
endclass
module t;
  initial begin
    C p1 = new();
    C p2;
    p1.a[1][2] = 42;
    p1.q[0].push_back(10);
    p1.q[1].push_back(20);
    p2 = new p1;
    p2.a[1][2] = 99;
    p2.q[0].push_back(30);
    $display("p1_a=%0d p2_a=%0d p1_q0=%0d p2_q0=%0d p2_q1=%0d",
             p1.a[1][2], p2.a[1][2], p1.q[0].size(), p2.q[0].size(), p2.q[1][0]);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["p1_a=42 p2_a=99 p1_q0=1 p2_q0=2 p2_q1=20"]);
}

#[test]
fn shallow_copy_inside_compiled_method() {
    let sim = simulate(
        r#"
class C;
  rand int x;
  covergroup cg;
    coverpoint x;
  endgroup
  constraint c1 { x > 0; }
  function new(int v = 1);
    x = v;
    cg = new();
  endfunction
  function C dup_and_bump();
    C p2;
    p2 = new this;
    p2.x = p2.x + 1;
    return p2;
  endfunction
endclass
module t;
  initial begin
    C p1 = new(10);
    C p2;
    p1.x.rand_mode(0);
    p1.c1.constraint_mode(0);
    p2 = p1.dup_and_bump();
    $display("x=%0d rm=%0d cm=%0d cg_null=%0d orig=%0d",
             p2.x, p2.x.rand_mode(), p2.c1.constraint_mode(), p2.cg == null, p1.x);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["x=11 rm=0 cm=0 cg_null=1 orig=10"]);
}
