//! IEEE 1800-2017 §21.2.1.7: `%p` of a `string` prints it quoted. A string
//! property selected through a handle (`o.s`) printed as the integer of its
//! bytes (`6382179` for "abc"): the operand's string kind was looked up by a
//! type name that the keyword `string` does not carry.

#[test]
fn percent_p_of_a_string_property_prints_quoted() {
    let src = r#"
typedef string name_t;
class c;
  string s = "abc";
  name_t n = "de";
  int i = 5;
endclass
class d #(type T = int);
  T v;
endclass
module top;
  c g;
  d #(string) h;
  initial begin
    c o;
    o = new();
    g = new();
    h = new();
    h.v = "xy";
    $display("T|%p %p %p %p %p", o.s, g.s, g.n, g.i, h.v);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate %p of string properties");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, [r#"T|"abc" "abc" "de" 5 "xy""#]);
}
