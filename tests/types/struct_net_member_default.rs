//! §7.2.2/§6.7.1: the declared member defaults of a struct type are
//! ignored when the type declares a net without a user-defined
//! nettype; an undriven struct net reads the net default (z for a
//! wire), while a variable of the same type takes the defaults. A
//! driven struct net still takes its driver's value.

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).unwrap();
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn struct_net_member_default() {
    let out = run_sv(
        r#"
module t;
  typedef struct { logic [3:0] a = 4'h5; logic [3:0] b; } ty;
  wire ty w;
  ty v;
  wire ty d;
  assign d = '{a: 4'h9, b: 4'h3};
  initial begin
    #1;
    $display("w.a=%b w.b=%b v.a=%b v.b=%b d.a=%b d.b=%b",
             w.a, w.b, v.a, v.b, d.a, d.b);
    $finish;
  end
endmodule
"#,
    );
    assert!(
        out.contains("w.a=zzzz w.b=zzzz v.a=0101 v.b=xxxx d.a=1001 d.b=0011"),
        "{out}"
    );
}
