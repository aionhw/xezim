//! IEEE 1800-2023 §18.5.9: `solve a before len` must keep the 50/50 marginal
//! distribution for `a` when the consequent constrains `len` via `%` or `/`
//! (whose auxiliary quotient/remainder variables depend on `len`) (#1762).

#[test]
fn solve_before_preserves_marginal_with_modulo_and_div() {
    let src = r#"module top;
  class no_solve_mod;
    rand bit a;
    rand bit [3:0] len;
    constraint c { a -> (len % 2 == 0); }
  endclass

  class solve_mod;
    rand bit a;
    rand bit [3:0] len;
    constraint c { a -> (len % 2 == 0); }
    constraint ord { solve a before len; }
  endclass

  class solve_div;
    rand bit a;
    rand bit [3:0] len;
    constraint c { a -> (len / 4 == 1); }
    constraint ord { solve a before len; }
  endclass

  initial begin
    int n_no = 0, n_mod = 0, n_div = 0;
    no_solve_mod x0 = new;
    solve_mod x1 = new;
    solve_div x2 = new;
    for (int i = 0; i < 500; i++) begin
      if (!x0.randomize()) $fatal(1, "x0 fail");
      if (x0.a) begin
        if (x0.len % 2 != 0) $fatal(1, "x0 violation");
        n_no++;
      end
      if (!x1.randomize()) $fatal(1, "x1 fail");
      if (x1.a) begin
        if (x1.len % 2 != 0) $fatal(1, "x1 violation");
        n_mod++;
      end
      if (!x2.randomize()) $fatal(1, "x2 fail");
      if (x2.a) begin
        if (x2.len / 4 != 1) $fatal(1, "x2 violation");
        n_div++;
      end
    end
    $display("COUNTS %0d %0d %0d", n_no, n_mod, n_div);
    $finish;
  end
endmodule
"#;
    let sim1 = xezim::simulate(src, 1000).expect("sim1");
    let sim2 = xezim::simulate(src, 1000).expect("sim2");
    let l1: Vec<&str> = sim1.output.iter().map(|o| o.message.as_str()).collect();
    let l2: Vec<&str> = sim2.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(l1, l2, "deterministic with +seed=1");
    assert!(!sim1.saw_fatal, "unexpected fatal: {l1:?}");
    let line = l1
        .iter()
        .find(|l| l.starts_with("COUNTS "))
        .expect("COUNTS line");
    let nums: Vec<i32> = line
        .split_whitespace()
        .skip(1)
        .map(|s| s.parse().unwrap())
        .collect();
    let (n_no, n_mod, n_div) = (nums[0], nums[1], nums[2]);
    // Without solve-before: 8/24 = 0.333 (~167/500).
    assert!(
        (120..210).contains(&n_no),
        "expected unordered ~167/500, got {n_no}"
    );
    // With solve a before len: 0.50 (~250/500).
    assert!(
        (210..=290).contains(&n_mod),
        "expected solve-before modulo ~250/500, got {n_mod}"
    );
    assert!(
        (210..=290).contains(&n_div),
        "expected solve-before div ~250/500, got {n_div}"
    );
}
