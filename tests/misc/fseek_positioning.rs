//! IEEE 1800-2023 §21.3.5: `$fseek` takes a signed offset from the
//! beginning (0), the current position (1) or EOF (2), and returns 0
//! or -1 on error; `$ftell` returns the position or EOF (-1) on
//! error. A closed or never-opened descriptor is an error for both,
//! reported by `$ferror` (§21.3.7).

use xezim::simulate;

#[test]
fn fseek_signed_offsets_and_error_returns() {
    let tmp = std::env::temp_dir().join(format!("xezim_fseek_{}.bin", std::process::id()));
    let path = tmp.to_string_lossy().replace('\\', "/");
    let src = format!(
        r#"
module top;
  int fd, code, c, pos, e;
  string msg;
  initial begin
    fd = $fopen("{path}", "wb");
    $fwrite(fd, "abcdef");
    $fclose(fd);
    fd = $fopen("{path}", "rb");
    c = $fgetc(fd); c = $fgetc(fd); c = $fgetc(fd); c = $fgetc(fd);
    pos = $ftell(fd);
    code = $fseek(fd, -2, 1);
    $display("T|cur pos=%0d code=%0d pos2=%0d c=%0d", pos, code, $ftell(fd), $fgetc(fd));
    code = $fseek(fd, -1, 2);
    c = $fgetc(fd);
    $display("T|end code=%0d c=%0d", code, c);
    code = $fseek(fd, 0, 0);
    $display("T|set code=%0d c=%0d", code, $fgetc(fd));
    code = $fseek(fd, -1, 0);
    e = $ferror(fd, msg);
    $display("T|before code=%0d e=%0d msg=%0d", code, e != 0, msg.len() > 0);
    $fclose(fd);
    pos = $ftell(fd);
    e = $ferror(fd, msg);
    $display("T|closed pos=%0d e=%0d msg=%0d", pos, e != 0, msg.len() > 0);
    code = $fseek(0, 0, 0);
    e = $ferror(0, msg);
    $display("T|bad code=%0d e=%0d msg=%0d", code, e != 0, msg.len() > 0);
  end
endmodule
"#
    );
    let sim = simulate(&src, 10).expect("sim");
    let _ = std::fs::remove_file(&tmp);
    let out = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "T|cur pos=4 code=0 pos2=2 c=99",
        "T|end code=0 c=102",
        "T|set code=0 c=97",
        "T|before code=-1 e=1 msg=1",
        "T|closed pos=-1 e=1 msg=1",
        "T|bad code=-1 e=1 msg=1",
    ] {
        assert!(out.contains(want), "missing {want}:\n{out}");
    }
}
