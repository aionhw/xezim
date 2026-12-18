//! IEEE 1800-2023 §7.10.5, §13.4.1: a function returning a bounded queue
//! truncates an overflow at the bound, and a shorter return keeps its own
//! length, whether it falls through with the function-name variable or
//! returns a concatenation.

#[test]
fn short_bounded_queue_returns_keep_their_length() {
    let src = r#"
module top;
  typedef int q_t[$:3];
  function automatic q_t fall(); fall.push_back(7); endfunction
  function automatic q_t none(); endfunction
  function automatic q_t one(); return {7}; endfunction
  function automatic q_t empty(); return {}; endfunction
  function automatic q_t over(); return {1, 2, 3, 4, 5}; endfunction
  initial begin
    q_t r;
    r = fall();
    $display("T| fall size=%0d v0=%0d", r.size(), r[0]);
    r = none();
    $display("T| none size=%0d", r.size());
    r = one();
    $display("T| one size=%0d v0=%0d direct=%0d", r.size(), r[0], one().size());
    r = empty();
    $display("T| empty size=%0d", r.size());
    r = over();
    $display("T| over size=%0d v3=%0d", r.size(), r[3]);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "T| fall size=1 v0=7",
            "T| none size=0",
            "T| one size=1 v0=7 direct=1",
            "T| empty size=0",
            "T| over size=4 v3=4",
        ]
    );
}
