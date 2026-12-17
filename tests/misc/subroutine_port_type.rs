//! §13.3: a subroutine port's type name must be declared. The reference
//! simulator rejects the undeclared type and runs the legal module with the
//! same output.

use xezim::simulate;

#[test]
fn undeclared_port_type() {
    let src = r#"
module m;
  task t1;
    input make_me_crash i;
    begin
    end
  endtask
endmodule
"#;
    assert!(simulate(src, 10).is_err());
}

#[test]
fn declared_port_types() {
    let src = r#"
package p;
  typedef logic [3:0] nib_t;
endpackage
module m;
  import p::*;
  typedef logic [7:0] byte_t;
  task t1;
    input byte_t i;
    input nib_t n;
    $display("T|%0d %0d", i, n);
  endtask
  task t2(input integer i);
    $display("T|%0d", i);
  endtask
  initial begin
    t1(8'd200, 4'd9);
    t2(-3);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("declared port types are legal");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["200 9", "-3"], "{:?}", sim.output);
}

/// §8.24: the formals of an out-of-block method (`function holder::show(ref
/// T x)`) are in the scope of its class, so a type parameter or typedef of
/// the class, or of a base class, is a declared type there. Written at
/// `$unit`, such a method was rejected with "port 'x' of 'show' has
/// undeclared type 'T'"; inside a package it ran. A type no scope declares
/// is still rejected.
#[test]
fn out_of_block_method_port_typed_by_class_type() {
    let src = r#"
class item; int v = 7; endclass
class base #(type B = int);
  typedef B base_t;
endclass
class holder #(type T = item, type U = int) extends base #(U);
  typedef T elem_t;
  extern function void show(ref T x);
  extern function int sum(input U a, input elem_t e);
  extern task tshow(input T x, output U o);
  extern function int inh(base_t b);
endclass
function void holder::show(ref T x);
  $display("T|show %0d", x.v);
endfunction
function int holder::sum(input U a, input elem_t e);
  return a + e.v;
endfunction
task holder::tshow(input T x, output U o);
  o = x.v * 2;
endtask
function int holder::inh(base_t b);
  return b + 1;
endfunction
module m;
  class local_c #(type L = int);
    extern function int twice(L a);
  endclass
  function int local_c::twice(L a);
    return a * 2;
  endfunction
  initial begin
    holder #(item, int) h = new;
    item i = new;
    local_c #(int) lc = new;
    int o;
    h.show(i);
    h.tshow(i, o);
    $display("T|sum %0d tshow %0d inh %0d twice %0d", h.sum(3, i), o, h.inh(41), lc.twice(21));
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("class-scoped formal types are declared");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(
        lines,
        ["show 7", "sum 10 tshow 14 inh 42 twice 42"],
        "{:?}",
        sim.output
    );

    let undeclared = r#"
class holder #(type T = int);
  extern function void bad(nosuch_t x);
endclass
function void holder::bad(nosuch_t x);
endfunction
module m;
  initial begin
    holder #() h = new;
  end
endmodule
"#;
    assert!(simulate(undeclared, 10).is_err());
}
