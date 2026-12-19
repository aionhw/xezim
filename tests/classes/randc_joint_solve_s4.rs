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
