//! IEEE 1800-2017 §18.4.2, §18.5: `randc` variables are solved together with
//! the rest of the constraint set; the cycle only limits which values may
//! repeat. Three `randc` variables tied by `c == b; b < d;` made
//! `randomize()` return 0, because each was drawn from its cycle on its own
//! and the set checked afterwards. Every call now succeeds and meets the
//! constraints, and two tied `randc` variables still visit their three legal
//! values once each before any repeats.
use xezim::simulate;

#[test]
fn tied_randc_variables_solve_jointly() {
    let out: Vec<String> = simulate(
        r#"class K; randc bit [7:0] b, c, d; constraint k { c == b; b < d; d < 30; c > 25; } endclass
class J; randc bit [7:0] b, c; rand bit [7:0] d; constraint k { c == b; b < d; d < 30; c > 25; } endclass
module t;
  initial begin
    K k = new; J j = new;
    int fails = 0, bad = 0, rep = 0;
    bit seen[int];
    for (int i = 0; i < 6; i++) begin
      if (!k.randomize()) fails++;
      if (!(k.c == k.b && k.b < k.d && k.d < 30 && k.c > 25)) bad++;
    end
    for (int i = 0; i < 3; i++) begin
      if (!j.randomize()) fails++;
      if (!(j.c == j.b && j.b < j.d && j.d < 30 && j.c > 25)) bad++;
      if (seen.exists(j.b)) rep++;
      seen[j.b] = 1;
    end
    $display("R %0d %0d %0d %0d", fails, bad, rep, seen.num());
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("R "))
    .collect();
    assert_eq!(out, ["R 0 0 0 3"]);
}

#[test]
fn a_short_coupled_cycle_preserves_independent_values() {
    let sim = simulate(r#"
class K;
  randc bit [2:0] a, b;
  randc bit [3:0] c;
  constraint rule1 { a == b; b < 3; }
endclass
module top;
  initial begin
    K k = new;
    bit seen[int];
    for (int i=0; i<16; i++) begin
      if (!k.randomize() || k.a != k.b || k.b >= 3) $display("bad");
      seen[k.c] = 1;
    end
    $display("distinct %0d", seen.num());
  end
endmodule
"#, 1000).expect("simulate");
    let lines: Vec<_> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert_eq!(lines, ["distinct 16"]);
}

/// §18.4.2 (#2814): exhausting a legal subset must permit a new cycle
/// even when unused bit patterns cannot satisfy the ordering constraint.
#[test]
fn ordered_randc_array_elements() {
    let sim = simulate(
        r#"
module top;
  class C;
    randc bit [2:0] a[3];
    constraint k { foreach (a[i]) if (i > 0) a[i] > a[i-1]; }
  endclass
  C c = new;
  int bad;
  initial begin
    repeat (12) if (!c.randomize() || !(c.a[0] < c.a[1] && c.a[1] < c.a[2])) bad++;
    $display("bad=%0d", bad);
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    assert_eq!(sim.output.last().unwrap().message, "bad=0");
}

#[test]
// §18.4.2 (#2814) checks a separate cycle per element.
fn bounded_randc_array_cycles_per_element() {
    let sim = simulate(
        r#"
module top;
  class C;
    randc bit [2:0] a[3];
    constraint k { foreach (a[i]) a[i] inside {[2:5]}; }
  endclass
  C c = new;
  bit [7:0] seen[3];
  int bad;
  initial begin
    repeat (3) begin
      foreach (seen[i]) seen[i] = 0;
      repeat (4) begin
        if (!c.randomize()) bad++;
        foreach (seen[i]) seen[i][c.a[i]] = 1;
      end
      foreach (seen[i]) if (seen[i] != 8'h3c) bad++;
    end
    $display("bad=%0d", bad);
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    assert_eq!(sim.output.last().unwrap().message, "bad=0");
}
