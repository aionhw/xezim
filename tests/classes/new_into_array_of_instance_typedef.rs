//! IEEE 1800-2017 §8.7, §7.4, §6.18, §23.10: `arr[i] = new(...)` constructs
//! the element when the array is declared in a module instance with a
//! typedef of that instance (`typedef P#(W) lp; lp d[2];`) or with a type
//! parameter of the module (`T t[2];`), as it does for a scalar of the same
//! type. The element stayed null.

#[test]
fn new_into_elements_of_instance_types() {
    let src = r#"
class P #(int N = 1);
  int k;
  function new(int k); this.k = k; endfunction
endclass
class C;
  int k;
  function new(int k); this.k = k; endfunction
endclass
module m #(parameter int W = 3, parameter type T = int) ();
  typedef P#(W) lp;
  typedef P#(3) lc;
  lp d[2];
  lc f[2];
  T  t[2];
  lp s;
  initial begin
    d[0] = new(1);
    f[0] = new(2);
    t[0] = new(3);
    s = new(4);
    d[1] = s;
    $display("T|%m d[0]=%0d N=%0d f[0]=%0d t[0]=%0d d[1]=%0d", d[0].k, d[0].N, f[0].k, t[0].k, d[1].k);
  end
endmodule
module top;
  typedef P#(7) lp;
  lp d[2];
  m #(.W(5), .T(C)) u ();
  initial begin
    d[0] = new(9);
    $display("T|top d[0]=%0d N=%0d", d[0].k, d[0].N);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate new into instance-typed arrays");
    let mut got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            "T|top d[0]=9 N=7",
            "T|top.u d[0]=1 N=5 f[0]=2 t[0]=3 d[1]=4",
        ]
    );
}
