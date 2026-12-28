//! §13.5.2, §25.9: a queue or dynamic array reached through a virtual
//! interface and passed by `ref` must bind the interface instance's storage.
//! A class property with the same name must not shadow that collection when
//! the formal receives it.

use xezim::simulate;

const SRC: &str = r#"
interface ifc;
  int q[$];
  int d[] = '{1, 2, 3};
endinterface

class other;
  int q[$] = '{1, 2, 3};
  int d[] = '{1, 2, 3};
endclass

class c;
  virtual ifc v;
  function void push(ref int x[$]);
    x.push_back(9);
  endfunction
  function void fill(ref int x[]);
    x = {x, 32'd9};
  endfunction
  function void go();
    push(v.q);
    fill(v.d);
  endfunction
endclass

module top;
  ifc i();
  other a = new;
  c o = new;

  function automatic void push(ref int x[$]);
    x.push_back(9);
  endfunction

  function automatic void fill(ref int x[]);
    x = {x, 32'd9};
  endfunction

  function automatic void formal(virtual ifc w);
    push(w.q);
    fill(w.d);
  endfunction

  initial begin
    o.v = i;
    o.go();
    $display("property: interface q %0d d %0d, other object q %0d d %0d",
      i.q.size(), i.d.size(), a.q.size(), a.d.size());
    i.q = '{};
    i.d = '{};
    formal(i);
    $display("formal: interface q %0d d %0d", i.q.size(), i.d.size());
    $finish;
  end
endmodule
"#;

#[test]
fn virtual_interface_collection_ref_binds_interface_instance() {
    let sim = simulate(SRC, 100).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert!(
        msgs.contains(&"property: interface q 1 d 4, other object q 3 d 3"),
        "{msgs:?}"
    );
    assert!(
        msgs.contains(&"formal: interface q 1 d 1"),
        "{msgs:?}"
    );
}
