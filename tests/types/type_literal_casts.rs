//! IEEE 1800-2023 §6.24.1

#[test]
fn type_literal_casts() {
    let source = r#"
module casts;
 int x;
 localparam int y=type(int)'(3.7);
 real r=3.7;
 initial begin
 x=type(int)'(r);
 $display("x=%0d y=%0d direct=%0d short=%0d real=%f",x,y,type(int)'(3.7),type(shortint)'(32'hffff),type(real)'(2));
 end
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["x=4 y=4 direct=4 short=-1 real=2.000000"]);
}
