//! IEEE 1800-2023 §§18.5.14.2, 19.5.1.1–2.
fn lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 1000)
        .unwrap()
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|s| s.starts_with("T "))
        .collect()
}

#[test]
fn disable_soft_drops_only_earlier_preferences_for_the_target() {
    let out = lines(
        r#"
class Base;
  rand bit [7:0] x, y;
  constraint defaults { soft x == 42; soft y == 17; }
endclass
class Derived extends Base;
  constraint replace_x { disable soft x; soft x == 33; }
endclass
module top;
  Derived c;
  initial begin
    c = new;
    if (!c.randomize()) $fatal;
    $display("T %0d %0d", c.x, c.y);
    repeat (12) begin
      if (!c.randomize() with { disable soft x; }) $fatal;
      if (c.x != 33 && c.x != 42 && c.y == 17) $display("T released");
      if (c.y != 17) $display("T wrong");
    end
    if (!c.randomize()) $fatal;
    $display("T %0d %0d", c.x, c.y);
  end
endmodule"#,
    );
    assert_eq!(out.first().map(String::as_str), Some("T 33 17"));
    assert_eq!(out.last().map(String::as_str), Some("T 33 17"));
    assert!(out.iter().any(|s| s == "T released"), "{out:?}");
    assert!(!out.iter().any(|s| s == "T wrong"));
}

#[test]
fn set_bins_freeze_each_instances_values_and_honor_iff() {
    let out = lines(
        r#"
module top;
  bit [2:0] v;
  bit en;
  int vals[2] = '{1,2};
  covergroup cg;
    option.per_instance = 1;
    cp: coverpoint v { bins picked[] = vals iff (en); }
  endgroup
  cg a,b;
  initial begin
    a = new;
    vals[0] = 3;
    b = new;
    v = 1; a.sample();
    $display("T %0d", int'(a.get_inst_coverage()));
    en = 1; a.sample(); b.sample();
    $display("T %0d %0d", int'(a.get_inst_coverage()),int'(b.get_inst_coverage()));
    v = 2; a.sample(); b.sample();
    $display("T %0d %0d", int'(a.get_inst_coverage()),int'(b.get_inst_coverage()));
  end
endmodule"#,
    );
    assert_eq!(out, ["T 0", "T 50 0", "T 100 50"]);
}

#[test]
fn own_coverpoint_with_uses_the_declared_domain() {
    let out = lines(
        r#"
module top;
  bit [2:0] v;
  covergroup cg;
    cp: coverpoint v { bins picked[] = cp with (item > 5); }
  endgroup
  cg c;
  initial begin
    c = new;
    v = 5; c.sample();
    v = 6; c.sample();
    $display("T %0d", int'(c.get_inst_coverage()));
    v = 7; c.sample();
    $display("T %0d", int'(c.get_inst_coverage()));
  end
endmodule"#,
    );
    assert_eq!(out, ["T 50", "T 100"]);
}
