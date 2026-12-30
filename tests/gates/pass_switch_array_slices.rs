//! IEEE 1800-2023 §28.8

#[test]
fn pass_switch_array_slices() {
    let source = r#"
module t;
wire [3:0] a,b;
logic ena=1,enb=0;
tran g[1:0](a[3:2],b[1:0]);
assign a=ena?4'b1000:4'bzzzz;
assign b=enb?4'b0001:4'bzzzz;
initial begin
#1 $display("%b %b",a,b);
ena=0;enb=1;
#1 $display("%b %b",a,b);
enb=0;
#1 $display("%b %b",a,b);
end
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["1000 zz10", "01zz 0001", "zzzz zzzz"]);
}

#[test]
fn reject_scalar_pass_switch_part_select() {
    for select in ["1:0", "0 +: 2", "1 -: 2"] {
        let src = format!("module t; wire [3:0] a,b; tran g(a[{select}], b[0]); endmodule");
        let err = xezim::simulate(&src, 100).err().expect("invalid switch");
        assert!(err.to_string().contains("part-select"), "{err}");
    }
}
