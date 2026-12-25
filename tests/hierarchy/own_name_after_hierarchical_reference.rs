//! IEEE 1800-2017 §23.6, §23.9: a simple name in a process belongs to the
//! scope that holds the process, whatever hierarchical names the statement
//! uses beside it. `ar[0].a = a` read `ar[0].a` when the interface has a
//! member named like the module's own variable, so the block wrote the wrong
//! element without a message.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// Run `body` in the top module and in a submodule, with `decls` beside it,
/// and compare what `show` (the arguments of a `$display`) prints at 14.
fn check(decls: &str, body: &str, show: &str, want: &str) {
    for (top, name) in [
        ("", "top"),
        ("module top; user u(); endmodule", "user"),
        ("module top; logic a = 1; user u(); endmodule", "user"),
    ] {
        // Left out where unused: a second top module hides the fault.
        let leaf = if body.contains("leaf") {
            "module leaf(input p, input q, output o); assign o = p & q; endmodule"
        } else {
            ""
        };
        let src = format!(
            r#"`timescale 1ns/1ns
interface ifc;
  logic a = 1, q = 0;
  logic [7:0] n = 9;
  function automatic logic [7:0] same(logic [7:0] k); return k; endfunction
  function automatic logic [7:0] own(logic k); return n; endfunction
endinterface
{leaf}
{top}
module {name};
  ifc ar[2]();
  logic [7:0] n = 3;
  {decls}
  {body}
  initial begin #14 $display("T|{show}"); $finish; end
endmodule
"#
        );
        assert_eq!(t_lines(&src), [want], "{src}");
    }
}

/// The own variable changes at 12, either way, and what `ar[0].a` and
/// `ar[1].a` must be then.
const WAYS: [(&str, &str); 2] =
    [("logic a = 0; initial #12 a = 1;", "1 0"), ("logic a = 1; initial #12 a = 0;", "0 1")];
const SHOW: &str = "%b %b\", ar[0].a, ar[1].a, \"";

#[test]
fn a_block_writes_two_interface_elements_from_its_own_variable() {
    for block in [
        "always @* begin ar[0].a = a; ar[1].a = !a; end",
        "always_comb begin ar[0].a = a; ar[1].a = !a; end",
        "always_latch begin ar[0].a = a; ar[1].a = !a; end",
        "always @(a) begin ar[0].a = a; ar[1].a = !a; end",
        "always @* begin if (a) ar[0].a = a; else ar[0].a = a; ar[1].a = a ^ 1'b1; end",
        "always_comb for (int k = 0; k < 2; k++) if (k == 0) ar[0].a = a; else ar[1].a = !a;",
        "if (1) begin : g always @* begin ar[0].a = a; ar[1].a = !a; end end",
        "always @* begin automatic logic t = ar[0].q; ar[0].a = a | t; ar[1].a = !a; end",
        "assign ar[0].a = a; assign ar[1].a = !a;",
        "initial #13 begin ar[0].a = a; ar[1].a = !a; end",
        "always @(edge a) begin ar[0].a <= a; ar[1].a <= !a; end",
    ] {
        for (decls, want) in WAYS {
            check(decls, block, SHOW, want);
        }
    }
}

#[test]
fn the_own_variable_is_an_aggregate() {
    for (decls, x, y) in [
        ("logic a[2] = '{1, 0}; initial begin #12 a[0] = 0; a[1] = 1; end", "a[0]", "a[1]"),
        (
            "struct packed {logic x; logic y;} a = 2; initial begin #12 a.x = 0; a.y = 1; end",
            "a.x",
            "a.y",
        ),
        (
            "struct {logic x; logic y;} a = '{1, 0}; initial begin #12 a.x = 0; a.y = 1; end",
            "a.x",
            "a.y",
        ),
        ("logic [1:0] a = 1; initial #12 a = 2;", "a[0]", "a[1]"),
    ] {
        for (open, close) in [
            ("always @* begin", "end"),
            ("always_comb begin", "end"),
            ("initial #13 begin", "end"),
            ("task t;", "endtask initial #13 t;"),
        ] {
            let body = format!("{open} ar[0].a = {x}; ar[1].a = {y}; {close}");
            check(decls, &body, SHOW, "0 1");
        }
    }
}

#[test]
fn a_read_beside_a_hierarchical_read() {
    let decls = "struct packed {logic x; logic y;} a = 2; logic r, s; \
                 initial begin #12 a.x = 0; a.y = 1; end";
    for block in [
        "always @* begin r = ar[0].q | a.x; s = ar[1].q | a.y; end",
        "initial #13 begin r = ar[0].q | a.x; s = a.y | ar[1].q; end",
    ] {
        check(decls, block, "%b %b\", r, s, \"", "0 1");
    }
}

/// §13.4: the arguments belong to the caller, the body to the callee.
#[test]
fn arguments_of_a_function_in_another_instance() {
    let decls = "logic [7:0] y; logic k = 0; initial #12 k = 1;";
    for (open, close) in [
        ("always @* if (k)", ""),
        ("always_comb if (k)", ""),
        ("always @(posedge k)", ""),
        ("assign", ""),
        ("initial begin #13", "end"),
    ] {
        for (call, want) in [
            ("ar[1].same(n)", "3"),
            ("ar[1].own(k)", "9"),
            ("ar[1].own(k) + n", "12"),
            ("ar[0].same(n) + ar[1].own(k)", "12"),
        ] {
            check(decls, &format!("{open} y = {call}; {close}"), "%0d\", y, \"", want);
        }
    }
}

#[test]
fn ports_connected_to_the_own_variable() {
    let body = "wire o; leaf u1(.p(a), .q(ar[0].same(a) == 1), .o(o));";
    for ((decls, _), want) in WAYS.into_iter().zip(["1 1 1", "0 0 0"]) {
        check(decls, body, "%b %b %b\", u1.p, u1.q, o, \"", want);
    }
}

/// §13.4, §23.9: a formal or a local hides the variable of its name, also
/// when neither has a cell of its own.
#[test]
fn a_formal_or_a_local_hides_the_own_variable() {
    let src = r#"
typedef struct { int v; } S;
function automatic int second(input S a[2]); return a[1].v; endfunction
function automatic int local_of(input int k); S a; a.v = k; return a.v; endfunction
module child;
  S a[2]; int y, z;
  always_comb y = second(a);
  always_comb z = local_of(a[1].v + 1);
endmodule
module top;
  S a[2], b[2]; int y, z, named;
  always_comb y = second(a);
  always_comb named = second(.a(a));
  always_comb z = local_of(b[1].v);
  child c();
  initial begin
    #1 a[1].v = 7; b[1].v = 5; c.a[1].v = 9;
    #1 $display("T|%0d %0d %0d %0d %0d", y, named, z, c.y, c.z);
    $finish;
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["7 7 5 9 10"]);
}
