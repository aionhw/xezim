//! IEEE 1800-2023 Annex D: `$getpattern`, `$log`, `$nolog` and `$key`.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn getpattern_drives_the_scalars_with_the_memory_element() {
    let src = r#"
module top;
  logic [1:4] in_mem [1:3];
  integer index;
  wire i1, i2, i3, i4;
  assign {i1, i2, i3, i4} = $getpattern(in_mem[index]);
  initial begin
    in_mem[1] = 4'b1000; in_mem[2] = 4'b01x1; in_mem[3] = 4'b0110;
    for (index = 1; index <= 3; index = index + 1)
      #5 $display("%b%b%b%b", i1, i2, i3, i4);
  end
endmodule"#;
    assert_eq!(lines(src), ["1000", "01x1", "0110"]);
}

#[test]
fn log_copies_the_output_while_it_is_on() {
    let dir = std::env::temp_dir();
    let file = |n: &str| {
        let name = format!("xezim_session_{}_{n}", std::process::id());
        dir.join(name).to_str().unwrap().to_string()
    };
    let (a, b, key) = (file("a.log"), file("b.log"), file("k.key"));
    let src = r#"
module top;
  initial begin
    $display("before");
    $log("A");
    $display("one"); $write("t"); $write("wo\n");
    $nolog; $display("off"); $log;
    $display("three");
    $log("B"); $display("four");
    $key("K"); $nokey;
  end
endmodule"#
        .replace("\"A\"", &format!("\"{a}\""))
        .replace("\"B\"", &format!("\"{b}\""))
        .replace("\"K\"", &format!("\"{key}\""));
    let _ = lines(&src);
    let read = |p: &str| {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"));
        let _ = std::fs::remove_file(p);
        text
    };
    assert_eq!(read(&a), "one\ntwo\nthree\n");
    assert_eq!(read(&b), "four\n");
    assert_eq!(read(&key), "");
}
