//! §21.2.1.7: string-valued expressions retain their type for %p (#2800).

#[test]
fn format_string_results() {
    let src = r#"
module top;
  typedef enum {RED, GRN} c_t; c_t e = GRN; string s = "ab";
  initial $display("%p %p %p %p", e.name(), s.toupper(), 1 ? "a" : s, $sformatf("z"));
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["\"GRN\" \"AB\" \"a\" \"z\""]);
}

#[test]
fn virtual_interface_strings_and_numeric_controls() {
    let src = r#"
interface bus;string s="abc";endinterface
module top;
  bus b(); virtual bus v;
  initial begin
    v=b;
    $display("%p %p %p %p %p",v.s,v.s.toupper(),v.s.substr(1,2), v.s.len(), 1 ? "a" : "b");
  end
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["\"abc\" \"ABC\" \"bc\" 3 97"]);
}
