//! IEEE 1800-2017 §23.9, §13.4: a local of the CALLER is out of scope in a
//! method it calls. `data = dat` in a method of a class with a property
//! `data[]` wrote the calling task's automatic local `data[]` instead of
//! the property, so the property stayed empty.

use xezim::simulate;

#[test]
fn method_assignment_reaches_its_own_property() {
    let src = r#"
class seq_c;
  int data[];
  int q[$];
  function void set(int dat[]);
    data = dat;
    q = dat;
  endfunction
  function int sum();
    int s = 0;
    foreach (data[i]) s += data[i];
    return s;
  endfunction
endclass
module top;
  task automatic t();
    seq_c s = new();
    int data[];
    int q[$];
    data = '{1, 2, 3};
    s.set(data);
    $display("T|prop %0d %0d sum %0d", s.data.size(), s.q.size(), s.sum());
    $display("T|local %0d %0d", data.size(), q.size());
  endtask
  initial t();
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["prop 3 3 sum 6", "local 3 0"]);
}
