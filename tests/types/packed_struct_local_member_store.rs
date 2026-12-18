//! IEEE 1800-2017 §7.2.1, §6.20.3, §13.4: a write to a member of a
//! packed-struct local keeps every bit of the member. In a compiled always
//! or always_comb process, and in a function of a module instance whose
//! local is declared with the module's type parameter (`T ret;`), the
//! right-hand side was cut to 32 bits, so a 64-bit member kept only its low
//! half.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn block_local_member_writes_keep_their_width() {
    let got = lines(
        r#"
module top;
  typedef struct packed { logic [39:0] data; logic last; } l40;
  typedef struct packed { logic last; logic [63:0] data; } l64;
  l40 a; l64 b, c; logic go;
  always_comb begin
    l40 r;
    r = '0;
    r.data = 40'hff_1234_5678;
    a = r;
  end
  always @(go) begin
    l64 r;
    r = '0;
    r.data = 64'h1122334455667788;
    b = r;
  end
  initial begin
    l64 r;
    r = '0;
    r.data = 64'h8877665544332211;
    c = r;
  end
  initial begin
    go = 0;
    #1 go = 1;
    #1 $display("T|a=%h b=%h c=%h", a.data, b.data, c.data);
  end
endmodule
"#,
    );
    assert_eq!(got, ["T|a=ff12345678 b=1122334455667788 c=8877665544332211"]);
}

#[test]
fn type_parameter_local_in_an_instance_function() {
    let got = lines(
        r#"
module child #(parameter type T = logic) (input T i);
  function automatic T copy(T x);
    T ret;
    ret = '0;
    ret.data = x.data;
    return ret;
  endfunction
  T a, c, d, e;
  initial begin
    #1;
    a = copy(i);
  end
  assign c = copy(i);
  always_comb d = copy(i);
  always @(i) e = copy(i);
  initial #2 $display("T|initial=%h assign=%h comb=%h at=%h", a.data, c.data, d.data, e.data);
endmodule
module top;
  typedef struct packed { logic [63:0] data; logic last; } resp_t;
  resp_t i;
  assign i = '{data: 64'h1122334455667788, last: 1'b1};
  child #(.T(resp_t)) u (.i(i));
endmodule
"#,
    );
    assert_eq!(
        got,
        ["T|initial=1122334455667788 assign=1122334455667788 comb=1122334455667788 at=1122334455667788"]
    );
}
