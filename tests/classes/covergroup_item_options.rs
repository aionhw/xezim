//! IEEE 1800-2023 §19.7: the options of a coverpoint or a cross read back as
//! `<instance>.<item>.option.<name>`.
//!
//! The read resolved `g.cp` as a covergroup handle, found none and fell
//! through to 0, although the coverage itself already used the value set in
//! the item's body. Tracks #1925.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn coverpoint_weight_reads_back() {
    let out = output(
        r#"
module t;
  bit [1:0] v;
  covergroup cg;
    cp: coverpoint v { option.weight = 3; }
  endgroup
  cg g = new;
  initial begin
    $display("%0d", g.cp.option.weight);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["3"], "{out:?}");
}

#[test]
fn item_options_defaults_constructor_argument_and_inheritance() {
    let out = output(
        r#"
module t;
  bit [1:0] v;
  bit [1:0] u;
  covergroup cg(int w);
    option.at_least = 4;
    a: coverpoint v { option.weight = w; option.goal = 80; }
    b: coverpoint u;
    ab: cross a, b { option.weight = 2; }
  endgroup
  cg g = new(5);
  initial begin
    $display("%0d %0d", g.a.option.weight, g.a.option.goal);
    $display("%0d %0d", g.b.option.weight, g.b.option.goal);
    $display("%0d %0d", g.a.option.at_least, g.ab.option.weight);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["5 80", "1 100", "4 2"], "{out:?}");
}

#[test]
fn item_option_overrides_the_covergroup_option() {
    let out = output(
        r#"
module t;
  bit [1:0] v;
  covergroup cg;
    option.goal = 70;
    cp: coverpoint v { option.goal = 30; }
  endgroup
  cg g = new;
  initial begin
    $display("%0d %0d", g.option.goal, g.cp.option.goal);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["70 30"], "{out:?}");
}

#[test]
fn covergroup_weight_goal_and_comment_are_not_defaults_for_an_item() {
    // Table 19-2: set at the covergroup level they do not reach its
    // coverpoints, which keep weight 1, goal 100 and an empty comment; the
    // other options (here at_least) do.
    let out = output(
        r#"
module t;
  bit [1:0] v;
  covergroup cg;
    option.weight = 9;
    option.goal = 70;
    option.comment = "group";
    option.at_least = 4;
    cp: coverpoint v;
  endgroup
  cg g = new;
  initial begin
    $display("%0d %0d [%s] %0d", g.cp.option.weight, g.cp.option.goal, g.cp.option.comment, g.cp.option.at_least);
    $display("%0d %0d [%s]", g.option.weight, g.option.goal, g.option.comment);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["1 100 [] 4", "9 70 [group]"], "{out:?}");
}
