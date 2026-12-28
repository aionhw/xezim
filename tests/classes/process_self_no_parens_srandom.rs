//! IEEE 1800-2017 §13.5.5 makes the empty parentheses of a no-argument
//! class method optional, so `process::self.srandom(seed)` is
//! `process::self()` (§9.7) with `srandom` (§18.13.3) chained on it: it
//! reseeds the current process, and the following `$urandom` /
//! `$urandom_range` sequence (§18.14.2) is reproducible from the seed.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 10000)
        .expect("sim")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn process_self_without_parens_reseeds_urandom() {
    let out = run(r#"
module top;
  int b1, b2, c1, c2;
  initial begin
    process::self.srandom(7);
    b1 = $urandom;
    b2 = $urandom;
    process::self.srandom(7);
    c1 = $urandom;
    c2 = $urandom;
    $display("urandom %0d", b1 == c1 && b2 == c2);
    process::self.srandom(9);
    b1 = $urandom_range(1000);
    process::self.srandom(9);
    c1 = $urandom_range(1000);
    $display("range %0d", b1 == c1);
    $finish;
  end
endmodule
"#);
    assert!(out.iter().any(|m| m == "urandom 1"), "output: {:?}", out);
    assert!(out.iter().any(|m| m == "range 1"), "output: {:?}", out);
}

#[test]
fn process_self_without_parens_get_randstate_and_status() {
    let out = run(r#"
module top;
  string s;
  int st;
  initial begin
    s = process::self.get_randstate();
    st = process::self.status();
    $display("state %0d status %0d", s.len() > 0, st);
    $finish;
  end
endmodule
"#);
    // RUNNING is 1 (§9.7).
    assert!(out.iter().any(|m| m == "state 1 status 1"), "output: {:?}", out);
}
