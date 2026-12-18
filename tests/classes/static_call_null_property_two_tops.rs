//! IEEE 1800-2017 §8.10, §8.23: a static method called through a class
//! variable needs no object, so a null property `own` runs the static of
//! its declared class. With a second top-level module the call ran the
//! ENCLOSING class's same-named static (`seq::get_type`), and a static
//! the enclosing class lacks returned an empty value.

use xezim::simulate;

#[test]
fn static_call_through_a_null_property_with_two_tops() {
    let src = r#"
module tb;
  class item;
    static function string get_type(); return "item"; endfunction
    static function string other(); return "item-other"; endfunction
  endclass
  class seq;
    static function string get_type(); return "seq"; endfunction
    item own;
    function string f(); return own.get_type(); endfunction
    function string g(); return own.other(); endfunction
  endclass
  initial begin
    seq s = new;
    $display("T|%s %s", s.f(), s.g());
  end
endmodule
module other_top;
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["item item-other"]);
}
