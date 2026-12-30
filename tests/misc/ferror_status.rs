//! IEEE 1800-2023 §21.3.7: file error status and clearing its output argument.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct RunDir(PathBuf);

impl RunDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "xezim_ferror_{}_{}",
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

const SOURCE: &str = r#"
module top;
  int fd, mcd, rc, ec, again, c, n;
  string msg, line;
  reg [639:0] packed_msg;

  initial begin
    // §21.3.1, §21.3.7: a failed open returns zero and reports an error.
    fd = $fopen("@DIR@/missing/nope", "r");
    ec = $ferror(fd, msg);
    again = $ferror(0, packed_msg);
    $display("open-error %0d %0d %0d", fd == 0, ec != 0 && msg != "", again == ec && packed_msg != 0);

    // §21.3.2: the new file has one line. §21.3.7 clears both target types.
    fd = $fopen("@DIR@/input", "w");
    $fdisplay(fd, "A");
    $fclose(fd);
    fd = $fopen("@DIR@/input", "r");
    msg = "stale";
    packed_msg = "stale";
    ec = $ferror(fd, msg);
    again = $ferror(fd, packed_msg);
    $display("open-ok %0d %0d %0d", fd != 0, ec == 0 && msg == "", again == 0 && packed_msg === '0);

    $fwrite(fd, "invalid write");
    ec = $ferror(fd, msg);
    again = $ferror(fd, packed_msg);
    $display("write-error %0d %0d", ec != 0 && msg != "", again == ec && packed_msg != 0);
    // §21.3.4.1: a successful character read returns the byte and clears the error.
    c = $fgetc(fd);
    again = $ferror(fd, msg);
    $display("read-ok %0d %0d", c == "A", again == 0 && msg == "");
    $fwrite(fd, "invalid write");
    rc = $fseek(fd, 0, 0);
    again = $ferror(fd, msg);
    $display("seek-ok %0d %0d", rc == 0, again == 0 && msg == "");
    $fdisplay(fd, "invalid write");
    rc = $ftell(fd);
    again = $ferror(fd, msg);
    $display("tell-ok %0d %0d", rc == 0, again == 0 && msg == "");

    // §21.3.4.2, §21.3.8: an ordinary line read and true EOF still work.
    n = $fgets(line, fd);
    rc = $fgetc(fd);
    ec = $ferror(fd, msg);
    $display("end-of-file %0d %0d %0d", n == 2 && line == "A\n", rc == -1 && $feof(fd), ec == 0 && msg == "");
    $fclose(fd);
    ec = $ferror(fd, msg);
    $display("closed %0d", ec != 0 && msg != "");

    // §21.3.4.1–4, §21.3.8: I/O errors are distinct from end of file.
    fd = $fopen("@DIR@/output", "w");
    c = $fgetc(fd);
    rc = $feof(fd);
    ec = $ferror(fd, msg);
    $display("get-char-error %0d %0d %0d", c == -1, rc == 0, ec != 0 && msg != "");
    $fflush(fd);
    ec = $ferror(fd, msg);
    $display("flush-ok %0d", ec == 0 && msg == "");
    n = $fgets(line, fd);
    ec = $ferror(fd, msg);
    $display("get-line-error %0d %0d %0d", n == 0, !$feof(fd), ec != 0 && msg != "");
    $fflush(fd);
    $fgets(line, fd);
    ec = $ferror(fd, msg);
    $display("get-line-task-error %0d %0d", !$feof(fd), ec != 0 && msg != "");
    n = $fread(c, fd);
    ec = $ferror(fd, msg);
    $display("binary-error %0d %0d %0d", n == 0, !$feof(fd), ec != 0 && msg != "");
    n = $fscanf(fd, "%d", c);
    ec = $ferror(fd, msg);
    $display("scan-error %0d %0d %0d", n == -1, !$feof(fd), ec != 0 && msg != "");
    $fclose(fd);

    // §21.3.1, §21.3.7: MCDs and FDs use distinct descriptor spaces.
    mcd = $fopen("@DIR@/mcd");
    ec = $ferror(mcd, msg);
    again = $ferror(1, packed_msg);
    $display("mcd %0d %0d %0d", mcd != 0, ec != 0 && msg != "", again != 0 && packed_msg != 0);
    $fclose(mcd);
    msg = "stale";
    ec = $ferror(32'h8000_0001, msg);
    $display("stdout %0d", ec == 0 && msg == "");

    // §11.3.5: a skipped call leaves the output argument untouched.
    fd = $fopen("@DIR@/input", "r");
    msg = "stale";
    $ferror(fd, msg);
    $display("task %0d", msg == "");
    msg = "stale";
    if (0 && ($ferror(fd, msg) != 0)) $display("bad branch");
    $display("short-circuit %0d", msg == "stale");
    $fclose(fd);
    $finish;
  end
endmodule
"#;

#[test]
fn reports_and_clears_file_io_errors() {
    let dir = RunDir::new();
    let path = dir
        .0
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let source = SOURCE.replace("@DIR@", &path);
    let sim = xezim::simulate(&source, 1000).unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "open-error 1 1 1",
            "open-ok 1 1 1",
            "write-error 1 1",
            "read-ok 1 1",
            "seek-ok 1 1",
            "tell-ok 1 1",
            "end-of-file 1 1 1",
            "closed 1",
            "get-char-error 1 1 1",
            "flush-ok 1",
            "get-line-error 1 1 1",
            "get-line-task-error 1 1",
            "binary-error 1 1 1",
            "scan-error 1 1 1",
            "mcd 1 1 1",
            "stdout 1",
            "task 1",
            "short-circuit 1",
        ]
    );
}

/// §21.3.7, §13.4: direct and helper `$ferror` calls from a compiled edge block.
#[test]
fn compiled_edge_block_clears_ferror_output() {
    let sim = xezim::simulate(
        r#"
module top;
  localparam int STDOUT_FD = 32'h8000_0001;
  reg [639:0] msg;
  int fd, ec;
  function automatic int check(input int desc);
    return $ferror(desc, msg);
  endfunction
  bit trigger;
  initial begin
    #1 trigger = 1;
    #1 $finish;
  end
  always @(posedge trigger) begin
    fd = STDOUT_FD;
    for (int i = 0; i < 3; i++) begin
      msg = "stale";
      ec = $ferror(fd, msg);
      $display("COMPILED loop %0d %0d", ec, msg === '0);
      msg = "stale";
      ec = check(fd);
      $display("COMPILED function %0d %0d", ec, msg === '0);
    end
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "COMPILED loop 0 1",
            "COMPILED function 0 1",
            "COMPILED loop 0 1",
            "COMPILED function 0 1",
            "COMPILED loop 0 1",
            "COMPILED function 0 1",
        ]
    );
}

/// §21.3.7: `str` gets the C library's description of the error, as
/// `strerror` spells it, and the code is the `errno` value.
#[cfg(unix)]
#[test]
fn ferror_reports_the_c_library_description() {
    let dir = RunDir::new();
    let path = dir
        .0
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let source = r#"
module top;
  int fd, ec;
  string msg;
  reg [639:0] packed_msg;
  initial begin
    fd = $fopen("@DIR@/missing/nope", "r");
    ec = $ferror(fd, msg);
    $display("open %0d [%s]", ec, msg);
    ec = $ferror(0, packed_msg);
    $display("open packed %0d [%0s]", ec, packed_msg);
    fd = $fopen("@DIR@/output", "w");
    ec = $fgetc(fd);
    ec = $ferror(fd, msg);
    $display("read write-only %0d [%s]", ec, msg);
    $fclose(fd);
    fd = $fopen("@DIR@/output", "r");
    $fwrite(fd, "x");
    ec = $ferror(fd, msg);
    $display("write read-only %0d [%s]", ec, msg);
    $fclose(fd);
    fd = $fopen("@DIR@", "r");
    ec = $fgetc(fd);
    ec = $ferror(fd, msg);
    $display("read directory %0d [%s]", ec, msg);
    $fclose(fd);
  end
endmodule
"#
    .replace("@DIR@", &path);
    let sim = xezim::simulate(&source, 1000).unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "open 2 [No such file or directory]",
            "open packed 2 [No such file or directory]",
            "read write-only 9 [Bad file descriptor]",
            "write read-only 9 [Bad file descriptor]",
            "read directory 21 [Is a directory]",
        ]
    );
}

/// §21.3.4.1: `$ungetc` returns 0 on success and EOF (-1) on failure;
/// unlike C `ungetc`, it does not return the pushed-back character.
#[test]
fn ungetc_returns_zero_on_success_and_eof_on_failure() {
    let dir = RunDir::new();
    let path = dir
        .0
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let source = r#"
module top;
  int fd, c, code;
  initial begin
    fd = $fopen("@DIR@/input", "w");
    $fwrite(fd, "A");
    $fclose(fd);
    fd = $fopen("@DIR@/input", "r");
    c = $fgetc(fd);
    code = $ungetc(c, fd);
    $display("ungetc %0d %0d %0d", c, code, $fgetc(fd));
    $display("ungetc-eof-char %0d", $ungetc(-1, fd));
    $fclose(fd);
    $display("ungetc-closed %0d", $ungetc(65, fd));
    $finish;
  end
endmodule
"#
    .replace("@DIR@", &path);
    let sim = xezim::simulate(&source, 1000).unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(
        lines,
        ["ungetc 65 0 65", "ungetc-eof-char -1", "ungetc-closed -1"]
    );
}
