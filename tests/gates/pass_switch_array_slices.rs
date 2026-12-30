//! IEEE 1800-2023 §28.8

#[test]
fn pass_switch_array_slices() {
    let source = r#"
module t825;
wire [3:0] a,b;
tran g[1:0](a[1:0],b[1:0]);
assign a = 4'h5;
initial #1 $display("switch %b", b[1:0]);
endmodule
"#;
    let result = xezim::simulate(source, 200).expect("simulate");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(lines, ["switch 01"]);
}

#[test]
fn reject_scalar_pass_switch_part_select() {
    for select in ["1:0", "0 +: 2", "1 -: 2"] {
        let src = format!("module t; wire [3:0] a,b; tran g(a[{select}], b[0]); endmodule");
        let err = xezim::simulate(&src, 100).err().expect("invalid switch");
        assert!(err.to_string().contains("part-select"), "{err}");
    }
}
