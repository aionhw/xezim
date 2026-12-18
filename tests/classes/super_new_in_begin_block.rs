//! IEEE 1800-2017 §8.15: `super.new(...)` "shall be the first statement
//! executed in the constructor". A constructor body wrapped in `begin ... end`
//! (named or not) runs that block's first statement first, so a `super.new()`
//! at the head of the block is the first statement executed (Slang 12.2 and
//! Icarus accept it). xezim rejected it as nested. A `super.new()` after
//! another statement, inside a fork, or after an empty block is still
//! rejected, as Slang rejects it.

use xezim::simulate;

const OK_BODIES: &[&str] = &[
    "begin super.new(5); $display(\"B j=%0d\", j); end",
    "begin : blk super.new(5); $display(\"B j=%0d\", j); end",
    "begin begin int k; super.new(5); end $display(\"B j=%0d\", j); end",
];

const BAD_BODIES: &[&str] = &[
    "int z; z = 1; begin super.new(5); end",
    "begin $display(\"x\"); super.new(5); end",
    "begin end super.new(5);",
    "fork super.new(5); join_none",
];

fn src(body: &str) -> String {
    format!(
        r#"
class A;
  int j;
  function new(int v = 0);
    j = v;
    $display("A.new");
  endfunction
endclass
class B extends A;
  function new();
    {body}
  endfunction
endclass
module top;
  initial begin
    B b;
    b = new;
  end
endmodule
"#
    )
}

#[test]
fn super_new_first_in_begin_block_runs() {
    for body in OK_BODIES {
        let sim = simulate(&src(body), 100).unwrap_or_else(|e| panic!("`{body}` rejected: {e}"));
        let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
        assert_eq!(msgs, ["A.new", "B j=5"], "body `{body}`");
    }
}

#[test]
fn super_new_after_a_statement_in_a_block_is_rejected() {
    for body in BAD_BODIES {
        match simulate(&src(body), 100) {
            Err(e) => assert!(e.contains("first statement"), "body `{body}`: {e}"),
            Ok(_) => panic!("body `{body}` must be rejected"),
        }
    }
}
