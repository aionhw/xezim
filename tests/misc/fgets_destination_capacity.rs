//! IEEE 1800-2017 §21.3.4.2: `$fgets(str, fd)` reads until `str` is
//! filled, a newline is transferred, or EOF. An integral destination
//! holds width/8 characters (a partial most-significant byte does not
//! count); the unread remainder stays in the stream. A `string`
//! destination still reads the whole line.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct RunDir(PathBuf);

impl RunDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "xezim_fgets_{}_{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{}: {e}", dir.display()),
            }
        }
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fgets_stops_at_integral_destination_capacity() {
    let dir = RunDir::new();
    let src = r#"
module top;
  int fd, code;
  logic [15:0] s16;
  reg [31:0] s32;
  logic [12:0] s13;
  string s;
  initial begin
    fd = $fopen("@DIR@/d.txt", "w");
    $fwrite(fd, "abc\ndefghij\n");
    $fclose(fd);
    fd = $fopen("@DIR@/d.txt", "r");
    code = $fgets(s16, fd);
    $display("s16 code=%0d str=%h", code, s16);
    code = $fgets(s16, fd);
    $display("resume code=%0d str=%h", code, s16);
    code = $fgets(s32, fd);
    $display("s32 code=%0d str=%h", code, s32);
    code = $fgets(s13, fd);
    $display("s13 code=%0d str=%h", code, s13);
    code = $fgets(s, fd);
    $display("string code=%0d str=[%0s]", code, s);
    $fclose(fd);
    $finish;
  end
endmodule
"#
    .replace("@DIR@", &dir.0.display().to_string());
    let out: Vec<String> = xezim::simulate(&src, 10000)
        .expect("sim")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect();
    // 'ab' fills 16 bits; the next call resumes at 'c\n'.
    assert!(out.iter().any(|m| m == "s16 code=2 str=6162"), "{out:?}");
    assert!(out.iter().any(|m| m == "resume code=2 str=630a"), "{out:?}");
    // 'defg' fills 32 bits.
    assert!(out.iter().any(|m| m == "s32 code=4 str=64656667"), "{out:?}");
    // 13 bits hold one character ('h').
    assert!(out.iter().any(|m| m == "s13 code=1 str=0068"), "{out:?}");
    // The string destination reads the rest of the line ('ij\n').
    assert!(out.iter().any(|m| m.starts_with("string code=3 str=[ij")), "{out:?}");
}
