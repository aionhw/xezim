//! §8.7/A.2.4: `class_new` is not an expression, so it cannot be the
//! receiver of a member select. `(new txn).set_addr(7)` used to parse and
//! evaluate to a null handle; the legal forms (assignment, declaration
//! initializer, shallow copy) keep working.

use xezim::simulate;

#[test]
fn class_new_receiver_rejected() {
    for src in [
        // shallow-copy spelling with a class name
        "class txn; int a; function txn set_a(int x); a = x; return this; endfunction endclass\n\
         module top; initial begin txn t; t = (new txn).set_a(7); end endmodule\n",
        // plain constructor as receiver
        "class txn; int a; function txn set_a(int x); a = x; return this; endfunction endclass\n\
         module top; initial begin txn t; t = (new()).set_a(7); end endmodule\n",
        // typed constructor as receiver
        "class txn; int a; function txn set_a(int x); a = x; return this; endfunction endclass\n\
         module top; initial begin txn t; t = (txn::new()).set_a(7); end endmodule\n",
        // package-scoped typed constructor as receiver
        "package pkg; class txn; int a; function txn set_a(int x); a = x; return this; endfunction endclass endpackage\n\
         module top; initial begin pkg::txn t; t = (pkg::txn::new()).set_a(7); end endmodule\n",
        // parameterized typed constructor as receiver
        "class txn #(type T = int); int a; function txn#(T) set_a(int x); a = x; return this; endfunction endclass\n\
         module top; initial begin txn#(int) t; t = (txn#(int)::new()).set_a(7); end endmodule\n",
    ] {
        match simulate(src, 100) {
            Err(e) => assert!(
                e.contains("not an expression"),
                "expected class_new rejection, got: {e}"
            ),
            Ok(_) => panic!("class_new receiver must be rejected: {src}"),
        }
    }
}

#[test]
fn legal_new_forms_still_work() {
    let sim = simulate(
        r#"
class txn;
  int a;
  function new(int x = 0); a = x; endfunction
  function txn set_a(int x); a = x; return this; endfunction
endclass
module top;
  initial begin
    txn t = new(3);
    txn u;
    txn v;
    u = new t;
    v = txn::new(4);
    u = new v;
    void'(t.set_a(5));
    $display("A=%0d B=%0d C=%0d", t.a, u.a, v.a);
  end
endmodule
"#,
        100,
    )
    .expect("simulate failed");
    let o = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(o.contains("A=5 B=4 C=4"), "output:\n{o}");
}

/// §5.6.1: an escaped keyword names an ordinary variable.
#[test]
fn escaped_new_is_a_legal_receiver() {
    let sim = simulate(
        r#"
class C;
  int x=42;
endclass
module top;
 C \new ;
 initial begin \new = new; $display("T|%0d",(\new ).x); end
endmodule
"#,
        100,
    )
    .expect("escaped identifier");
    assert!(sim.output.iter().any(|line| line.message == "T|42"));
}
