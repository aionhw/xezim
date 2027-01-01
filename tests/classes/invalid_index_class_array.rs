//! §7.4.6, Table 7-1: reading an unpacked array element with an invalid
//! index returns the value specified for the element type — `null` for a
//! class handle or chandle element, `'X` for a 4-state integral element,
//! `'0` for a 2-state one. A module-scope fixed array of class handles
//! read `x` at an out-of-range index instead of `null`, so
//! `ca[9] == null` was `x` rather than true.
use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn invalid_index_read_of_class_array_element_is_null() {
    let msgs = messages(
        r#"
module top;
  class C; endclass
  typedef C handle_t;
  C ca[4];
  handle_t ha[2];
  chandle ch[2];
  logic la[2];
  bit ba[2];
  int i;
  logic [3:0] xidx;
  initial begin
    ca[0] = new;
    i = 9;
    xidx = 4'bx;
    $display("%0d %0d %0d %0d", ca[9] == null, ca[-1] == null,
             ca[i] == null, ca[xidx] == null);
    $display("%0d %0d %0d %0d", ha[9] == null, ch[9] == null,
             ca[0] == null, ca[1] == null);
    $display("%b %b", la[9], ba[9]);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["1 1 1 1", "1 1 0 1", "x 0"]);
}
