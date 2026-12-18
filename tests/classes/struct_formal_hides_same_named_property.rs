//! IEEE 1800-2017 §13.3, §8.6, §23.9: inside a method, an unpacked-struct
//! formal hides a class property of the same name. `s.n = 8` in a method
//! with a formal `s` wrote the property `this.s` and left the caller's
//! actual unchanged, while an `int` formal was right.

use xezim::simulate;

#[test]
fn struct_formal_member_write_hits_the_formal() {
    let src = r#"
typedef struct { int n; int m; } s_t;
class c;
  s_t s;
  int k;
  task set_io(inout s_t s);
    s.n = 8;
    $display("T|io %0d %0d", s.n, this.s.n);
  endtask
  task set_out(output s_t s);
    s.n = 5; s.m = 6;
  endtask
  function int get_in(input s_t s);
    s.m = 3;
    return s.n + s.m + this.s.m;
  endfunction
  task set_k(inout int k);
    k = 8;
  endtask
endclass
module top;
  initial begin
    c o = new(); s_t b; s_t d; int a;
    b.n = 0; b.m = 0;
    o.set_io(b);
    $display("T|caller %0d prop %0d", b.n, o.s.n);
    o.set_out(d);
    $display("T|out %0d %0d prop %0d %0d", d.n, d.m, o.s.n, o.s.m);
    b.n = 4;
    $display("T|in %0d prop %0d", o.get_in(b), o.s.m);
    a = 0; o.set_k(a);
    $display("T|int %0d %0d", a, o.k);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "io 8 0",
            "caller 8 prop 0",
            "out 5 6 prop 0 0",
            "in 7 prop 0",
            "int 8 0"
        ]
    );
}
