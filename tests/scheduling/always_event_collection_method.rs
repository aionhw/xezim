//! IEEE 1800-2023 §9.4.2 — an implicit event is detected on any change
//! in the value of the event expression; built-in methods for an
//! aggregate type are allowed in event control expressions, and changing
//! the size of a dynamically sized array referenced by a method shall
//! cause the event expression to be reevaluated. `always @(q.size())`
//! used to arm on an empty sensitivity and never refire.

use xezim::simulate;

#[test]
fn always_event_collection_method() {
    let src = r#"
module t;
  int q[$];
  int d[];
  int m[3];
  int k = 0;
  int g = 0;
  int s = 0;
  int n = 0;
  int f = 0;
  always @(q.size()) k++;
  always @(q.size() > 1) g++;
  always @(q.sum()) s++;
  always @(d.size()) n++;
  always @(m.sum()) f++;
  initial begin
    #1 k = 0; g = 0; s = 0; n = 0; f = 0;
    #2 q.push_back(5);
    #2 $display("PUSH k=%0d g=%0d s=%0d", k, g, s);
    q.push_back(7);
    #2 $display("PUSH2 k=%0d g=%0d s=%0d", k, g, s);
    q[0] = 6;
    #2 $display("ELEM k=%0d s=%0d", k, s);
    d = new[3];
    #2 $display("DNEW n=%0d", n);
    m[1] = 4;
    #2 $display("FIXED f=%0d", f);
    q.delete();
    #2 $display("DEL k=%0d s=%0d", k, s);
    $finish;
  end
endmodule
"#;
    let out: Vec<String> = simulate(src, 100)
        .expect("sim")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect();
    for want in [
        "PUSH k=1 g=0 s=1",
        "PUSH2 k=2 g=1 s=2",
        // Element write changes sum() but not size(): §9.4.2 fires only
        // when the expression value changes.
        "ELEM k=2 s=3",
        "DNEW n=1",
        "FIXED f=1",
        "DEL k=3 s=4",
    ] {
        assert!(out.iter().any(|m| m == want), "missing {want:?}; got {out:?}");
    }
}
