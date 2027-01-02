//! §6.20.3, §8.25: a class variable declared in a module keeps a `chandle`
//! or `event` type argument. `C #(chandle) y;` was built as the default
//! specialization.
use super::check_output::check;

#[test]
fn chandle_and_event_arguments_are_kept() {
    check(
        r#"module t;
  class C #(type T = int, int V = 1);
    static int n;
    T m;
    function string name(); return $typename(T); endfunction
    function int value(); return V; endfunction
  endclass
  C #(chandle) a;
  C #(event, 2) b;
  C #(.V(3), .T(chandle)) c, c2;
  C d;
  initial begin
    a = new; b = new; c = new; d = new;
    a.n = 1; b.n = 2; c.n = 3; d.n = 4;
    $display("%s %s %s %s", a.name(), b.name(), c.name(), d.name());
    $display("%0d %0d %0d", a.value(), b.value(), c.value());
    $display("%0d %0d %0d", C #(chandle)::n, C #(event, 2)::n, C #(chandle, 3)::n);
    c2 = c;
    $display("%0d %0d", a.m == null, c2 == c);
  end
endmodule"#,
        &["chandle event chandle int", "1 2 3", "1 2 3", "1 1"],
    );
}
