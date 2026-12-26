//! IEEE 1800-2023 §21.2.1.7: `%p` prints an enumeration by name and a string
//! in quotes, whatever expression gives the value.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Properties, struct members, elements, statics and method results.
#[test]
fn class_properties() {
    let got = lines(
        r#"
module top;
  typedef enum {RED, GRN} c_t;
  typedef struct {int a; string s; c_t c;} s_t;
  class C;
    c_t c = GRN; s_t st = '{1, "txt", GRN}; string a[2] = '{"p0", "p1"}; string aa[string];
    static string ss = "ss"; static c_t sc = GRN;
    function string f(); return "meth"; endfunction
    function c_t g(); return GRN; endfunction
    function void show(); $display("T|%p %p %p %p", c, st.s, st.c, a[1]); endfunction
  endclass
  class D; C c = new; endclass
  C c = new; D d = new;
  initial begin
    c.aa["k"] = "v";
    $display("T|%p %p %p", c.c, c.st.s, c.st.c);
    $display("T|%p %p %p %p", c.a[1], c.aa["k"], C::ss, C::sc);
    $display("T|%p %p", c.f(), c.g()); c.show();
    $display("T|%p %p", d.c.c, d.c.st.s);
    $display("T|%0p %p", c.c, c.st.a);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            r#"GRN "txt" GRN"#,
            r#""p1" "v" "ss" GRN"#,
            r#""meth" GRN"#,
            r#"GRN "txt" GRN "p1""#,
            r#"GRN "txt""#,
            "GRN 1",
        ]
    );
}

/// Results of string methods, a conditional, `$sformatf` and a virtual
/// interface.
#[test]
fn string_expressions() {
    let got = lines(
        r#"
interface ifc; string s = "if"; typedef enum {OFF, ON} m_t; m_t m = ON; endinterface
module top;
  typedef enum {RED, GRN} c_t; c_t e = GRN; string s = "ab"; ifc i0(); virtual ifc v = i0;
  initial begin
    $display("T|%p %p %p %p", e.name(), s.toupper(), 1 ? "a" : s, $sformatf("z"));
    $display("T|%p %p", v.s, v.m);
    $display("T|%s", $sformatf("%p", e));
  end
endmodule
"#,
    );
    assert_eq!(got, [r#""GRN" "AB" "a" "z""#, r#""if" ON"#, "GRN",]);
}
