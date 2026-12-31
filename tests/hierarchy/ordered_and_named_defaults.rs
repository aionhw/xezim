//! IEEE 1800-2023 §23.3.2

#[test]
fn ordered_and_named_defaults() {
    let source = r#"
module m1(input rst = 1'b0); endmodule
module m2(input clk, input rst = 1'b1); endmodule
module m3(input rst = 1'b0); endmodule
module m4(input rst = 1'b1); endmodule
module top;
  m1 u1 (.rst());
  m2 u2 (1'b1, );
  m3 u3 (.*, .rst());
  m4 u4 ();
  initial begin #1;
    $display("%b %b %b %b", u1.rst, u2.rst, u3.rst, u4.rst);
    $finish; end
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["z 1 z 1"]);
}

/// §23.3.2.4: prefer a matching signal, then the instance's input default.
/// Explicit connections take precedence on either side of the wildcard.
#[test]
fn wildcard_defaults_and_overrides() {
    let src = r#"
module child #(parameter bit D = 1)(input wire a = D, b = 0, c = 1);
endmodule
module top;
  wire c = 0;
  child defaults(.*);
  child #(.D(0)) changed(.*);
  child before_star(.a(), .b(1'b1), .*);
  child after_star(.*, .a(), .b(1'b1));
  initial begin
    #1;
    $display("%b%b%b %b%b%b %b%b%b %b%b%b",
      defaults.a, defaults.b, defaults.c, changed.a, changed.b, changed.c,
      before_star.a, before_star.b, before_star.c,
      after_star.a, after_star.b, after_star.c);
  end
endmodule
"#;
    let result = xezim::simulate(src, 200).expect("wildcard input defaults");
    assert_eq!(result.output[0].message, "100 000 z10 z10");
}

/// §23.3.2.3–4: a default cannot satisfy an explicit shorthand connection,
/// an unrelated required input, or an output with a declaration initializer.
#[test]
fn wildcard_defaults_do_not_hide_missing_connections() {
    for (ports, connections, expected) in [
        ("input rst = 1", ".rst", "implicit port connection '.rst'"),
        (
            "input rst = 1, input clk",
            ".*",
            "no matching signal for port 'clk'",
        ),
        (
            "input rst = 1, output logic q = 0",
            ".*",
            "no matching signal for port 'q'",
        ),
    ] {
        let src = format!(
            "module child({ports}); endmodule module top; child u({connections}); endmodule"
        );
        let err = xezim::simulate(&src, 100).err().expect("missing signal");
        assert!(err.contains(expected), "{src}: {err}");
        assert!(!err.contains("no matching signal for port 'rst'"), "{err}");
    }
}

/// §23.3.2.4: resolve the wildcard in the immediate parent. A signal in
/// the root alone must not prevent a nested instance from using its default.
#[test]
fn wildcard_default_uses_immediate_parent_scope() {
    let src = r#"
module leaf(input rst = 1'b1); endmodule
module wrapper(input rst);
  leaf connected(.*);
endmodule
module isolated;
  leaf fallback(.*);
endmodule
module top;
  wire rst = 0;
  wrapper w(.rst(rst));
  isolated i();
  initial #1 $display("%b %b", w.connected.rst, i.fallback.rst);
endmodule
"#;
    let result = xezim::simulate(src, 200).expect("nested wildcard");
    assert_eq!(result.output[0].message, "0 1");
}
