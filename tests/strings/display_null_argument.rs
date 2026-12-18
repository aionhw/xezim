//! §21.2.1: a null argument in a display or write task (two adjacent
//! commas, or a comma next to a parenthesis) that no format specifier
//! consumes displays a single space. xezim evaluated the empty expression
//! as 0, so `$display("a", , "b")` printed `a0b`.

#[test]
fn null_display_argument_prints_a_space() {
    let src = r#"
module top;
  initial begin
    $display("T|a", , "b");
    $display("T|", ,);
    $display("T|lead", , 4'd5);
    $display("T|%0d", 5, , 6);
    $write("T|x", , "y", "\n");
    $displayh("T|", , 8'hab);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 10).expect("simulate null display argument");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        got,
        ["T|a b", "T|  ", "T|lead  5", "T|5           6", "T|x y\n", "T| ab"]
    );
}
