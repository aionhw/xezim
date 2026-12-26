//! IEEE 1800-2023 §8.10: a static method needs no object, so it runs when its
//! receiver is null, whatever expression gives the receiver.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// An array element, a queue element, a function result and a property.
#[test]
fn null_elements_and_results() {
    let got = lines(
        r#"
module top;
  class S;
    static int n = 0;
    static function S get(); return null; endfunction
    static function int cnt(); n++; return n; endfunction
    static task bump(int k); n += k; endtask
  endclass
  class H; S s; S a[2]; endclass
  S sa[2], q[$], m[string]; H h = new;
  initial begin
    q.push_back(null); m["k"] = null;
    $display("T|%0d", sa[1].cnt());
    $display("T|%0d", S::get().cnt());
    $display("T|%0d %0d", q[0].cnt(), m["k"].cnt());
    $display("T|%0d %0d", h.s.cnt(), h.a[1].cnt());
    sa[0].bump(10); h.a[0].bump(100);
    $display("T|%0d", S::n);
  end
endmodule
"#,
    );
    assert_eq!(got, ["1", "2", "3 4", "5 6", "116",]);
}
