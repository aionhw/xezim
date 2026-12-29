//! Results of functions that return members of an interface or a virtual
//! interface (§13.4.1, §25.9).

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// `return i.d` through a virtual interface, an instance and a modport gives
/// the value, not the handle.
#[test]
fn a_member_is_returned_as_its_value() {
    let got = lines(
        r#"
interface ifc; logic [7:0] d; int n; modport mp(input d); endinterface
module top;
  ifc i1(); virtual ifc v = i1; virtual ifc.mp m = i1;
  class C; virtual ifc h;
    function logic [7:0] get(); return h.d; endfunction
    function int num(); return this.h.n; endfunction
    static function int through(virtual ifc p); return p.n; endfunction
  endclass
  C c = new;
  function logic [7:0] of_inst(); return i1.d; endfunction
  function logic [7:0] of_vif(); return v.d; endfunction
  function logic [7:0] of_modport(); return m.d; endfunction
  function automatic int of_formal(virtual ifc p); return p.n; endfunction
  function int sum(); return i1.n + 1; endfunction
  initial begin
    i1.d = 8'h5a; i1.n = 77; c.h = i1;
    $display("T|%h %h %h", of_inst(), of_vif(), of_modport());
    $display("T|%h %0d %0d %0d", c.get(), c.num(), C::through(i1), of_formal(v));
    $display("T|%0d %0d", sum(), of_formal(i1));
  end
endmodule
"#,
    );
    assert_eq!(got, ["5a 5a 5a", "5a 77 77 77", "78 77",]);
}

/// A function whose result is a virtual interface still returns the
/// interface.
#[test]
fn an_interface_is_returned_as_a_handle() {
    let got = lines(
        r#"
interface ifc; int n; endinterface
module top;
  ifc a[2]();
  typedef virtual ifc v_t;
  class C; static v_t s; v_t q[$]; static function v_t get(); return s; endfunction function v_t at(int i); return q[i]; endfunction endclass
  C c = new; v_t v;
  function automatic v_t pick(bit k); if (k) return a[1]; return a[0]; endfunction
  function automatic v_t none(); return null; endfunction
  initial begin
    a[0].n = 10; a[1].n = 11; C::s = a[1]; c.q.push_back(a[0]); c.q.push_back(a[1]);
    v = C::get(); $display("T|%0d", v.n); v = pick(0); $display("T|%0d", v.n);
    v = pick(1); $display("T|%0d", v.n); v = c.at(0); $display("T|%0d", v.n);
    v = none(); $display("T|%0d", v == null);
  end
endmodule
"#,
    );
    assert_eq!(got, ["11", "10", "11", "10", "1",]);
}
