//! IEEE 1800-2017 §7.2.1, §23.3.3: a port connected to a member of a packed
//! structure, or to a select, is the parent's data. A declaration of the
//! child with the name of the parent's variable took its place, and the port
//! read or drove the child's own variable.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `child` declares `own`, named `a` like the parent's variable of type
/// `decl`, and connects its ports to `actual`.
fn check(decl: &str, actual: &str, own: &str) {
    // A function that reads a port connected to a select is not covered here.
    let call = if actual.ends_with(']') { "q" } else { "f()" };
    // A module that nothing instantiates is a second top module, and then the
    // names of `top` differ from the child's anyway.
    let inner = if own.starts_with("inner") {
        "module inner; logic y = 0; endmodule"
    } else {
        ""
    };
    let src = format!(
        r#"`timescale 1ns/1ns
{inner}
module child(input logic q, output logic r);
  {own}
  logic w, x, y, z = 0, f1 = 0; int n = 0;
  function logic f(); return q; endfunction
  assign w = q; assign x = q & 1'b1; always @* y = q; always @(posedge q) z = 1;
  initial begin @(posedge q) n++; wait (!q) n += 4; end
  always @(q) f1 = {call};
  assign r = 1'bz;
endmodule
module driver(output logic r); {own} initial #1 r = 1; endmodule
module top;
  {decl}
  child u(.q({actual}), .r());
  if (1) begin : g
    {decl}
    driver d(.r({actual}));
  end
  initial begin
    #1 {actual} = 0; #4 {actual} = 1;
    #1 $display("T|%b%b%b%b%b %b", u.w, u.x, u.y, u.z, u.f1, g.{actual});
    {actual} = 0;
    #1 $display("T|%b%b%b%b %0d", u.w, u.x, u.y, u.f1, u.n); $finish;
  end
endmodule
"#
    );
    assert_eq!(t_lines(&src), ["11111 1", "0000 5"], "{src}");
}

const OWN: [&str; 8] = [
    "logic a = 0;",
    "logic [3:0] a = 0;",
    "struct packed {logic x; logic y;} a = 0;",
    "struct {logic x; logic y;} a = '{0, 0};",
    "logic a[2] = '{0, 0};",
    "wire a = 0;",
    "inner a();",
    "parameter a = 0;",
];

#[test]
fn port_connected_to_a_packed_member() {
    for own in OWN {
        check("struct packed {logic x; logic y;} a;", "a.y", own);
    }
}

#[test]
fn port_connected_to_a_nested_or_union_member() {
    for own in OWN {
        check(
            "struct packed {struct packed {logic y; logic x;} y; logic x;} a;",
            "a.y.y",
            own,
        );
        check(
            "union packed {logic [1:0] x; struct packed {logic y; logic z;} y;} a;",
            "a.y.y",
            own,
        );
    }
}

#[test]
fn port_connected_to_a_select() {
    for own in OWN {
        check("logic [3:0] a;", "a[1]", own);
        check("logic a[2];", "a[1]", own);
        check("struct packed {logic [1:0] y; logic x;} a;", "a.y[1]", own);
    }
}
