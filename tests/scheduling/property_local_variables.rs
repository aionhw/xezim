//! IEEE 1800-2023 §16.10, §16.12.12: a property's local variable keeps the
//! value a match item gave it until the attempt ends, and `$past` in that
//! match item reads the previous clock's value (§16.9.3).

use std::process::Command;

/// The clocks at which `property` fails. `q` is 1 and becomes 2, 3, 4 and 2
/// again; the property sees the changes at clocks 9, 13, 17 and 21.
fn failures(tag: &str, property: &str) -> Vec<u32> {
    let src = format!(
        r#"module top;
  logic clk = 0, rst_n = 0, c = 0; logic [3:0] q = 1; int cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1; c <= rst_n;
    case (cyc)
      2: rst_n <= 1;
      8: q <= 2;
      12: q <= 3;
      16: q <= 4;
      20: q <= 2;
      26: $finish;
    endcase
  end
  property p; logic [3:0] s; {property}; endproperty
  assert property (@(posedge clk) disable iff (!rst_n) p)
    else $display("F|%0d", $sampled(cyc));
endmodule
"#
    );
    let dir = std::env::temp_dir().join(format!("xezim_prop_local_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(text.contains("$finish called"), "{tag}: {text}");
    text.lines()
        .filter_map(|l| l.strip_prefix("F|")?.parse().ok())
        .collect()
}

/// `q` had no other sampled-value call with `$past`, so its first change found
/// no earlier value and stored the new one.
#[test]
fn past_in_a_match_item_reads_the_previous_clock() {
    for (tag, property) in [
        ("boolean", "($changed(q) & c, s = $past(q)) |-> q != s"),
        ("equal", "($changed(q) & c, s = $past(q)) |-> s == $past(q)"),
        ("later", "($changed(q) & c, s = $past(q)) |-> ##2 q != s"),
    ] {
        assert_eq!(failures(tag, property), [0u32; 0], "{tag}");
    }
}

/// A state that comes back breaks the rule that each one is left for good,
/// whichever way that is written.
#[test]
fn until_keeps_the_local_variable() {
    for (tag, rest) in [
        ("until", "(q != s) until !c"),
        ("repeat", "(q != s) [*1:$] ##1 !c"),
        ("always", "always (q != s)"),
    ] {
        let property = format!("($changed(q) & c, s = $past(q)) |-> {rest}");
        assert_eq!(failures(tag, &property), [21], "{tag}");
    }
    let held = "($changed(q) & c, s = q) |=> (q == s) until !c";
    assert_eq!(failures("held", held), [13, 17, 21]);
}
