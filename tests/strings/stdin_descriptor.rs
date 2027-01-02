//! IEEE 1800-2023 §21.3.1 / §21.3.4 / §21.3.8: pre-opened `STDIN` descriptor
//! (`32'h8000_0000`) supports formatted, line, character, and binary reads,
//! pushback, EOF/error queries, and interactive pipe exchanges without waiting
//! for the writer to close.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "xezim_stdin_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, source).expect("write sv source");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn inner_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("child already exited")
    }

    fn wait_with_deadline(&mut self, deadline: Instant, label: &str) -> ExitStatus {
        let child = self.child.as_mut().expect("child already exited");
        loop {
            match child.try_wait().expect("poll child status") {
                Some(status) => {
                    self.child = None;
                    return status;
                }
                None => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        self.child = None;
                        panic!("timed out waiting for xezim to exit ({label})");
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn stdin_descriptor_reads_all_input_tasks_and_preserves_state() {
    let sv = r#"
module top;
  localparam int STDIN = 32'h8000_0000;
  string tok, line, err_msg;
  int n, code, ch, err;
  bit [15:0] word;
  bit [7:0] mem [0:1];
  int hex_val;

  task automatic check(bit ok, string what);
    if (ok) $display("PASS %s", what);
    else $display("FAIL %s", what);
  endtask

  initial begin
    // §21.3.1: STDIN starts open with no EOF or error, and MCD stdout (1)
    // must not collide with or consume bytes from STDIN.
    err = $ferror(STDIN, err_msg);
    check($feof(STDIN) == 0 && err == 0, "initial feof and ferror clear");
    check($fgetc(32'h0000_0001) == -1, "MCD stdout does not read STDIN");

    // §21.3.4.3: $fscanf function and task forms.
    code = $fscanf(STDIN, "%s %d", tok, n);
    check(code == 2 && tok == "alpha" && n == 42, "fscanf fn reads token and int");
    $fscanf(STDIN, "%h", hex_val);
    check(hex_val == 32'h0000_00be, "fscanf task reads hex");

    // Consume trailing newline via statement-form $fgetc, then test
    // $fgetc / $ungetc (function and task forms).
    $fgetc(STDIN);
    ch = $fgetc(STDIN);
    check(ch == "X", "statement fgetc consumed newline and next fgetc reads X");
    code = $ungetc(ch, STDIN);
    check(code == 0 && $fgetc(STDIN) == "X", "ungetc fn pushes byte back");
    $ungetc("Y", STDIN);
    check($fgetc(STDIN) == "Y", "ungetc task pushes byte back");

    // §21.3.4.2: $fgets function and task forms.
    code = $fgets(line, STDIN);
    check(code == 5 && line == "rest\n", "fgets fn reads remainder of line");
    $fgets(line, STDIN);
    check(line == "second\n", "fgets task reads next line");

    // Keep pre-opened STDIN usable after $fclose (matching close_channels).
    $fclose(STDIN);

    // §21.3.5 / §21.3.7: seeking/telling STDIN reports an error (-1), and
    // each call is verified after clearing the previous error via $fflush.
    check($ftell(STDIN) == -1 && $ferror(STDIN, err_msg) != 0, "ftell on STDIN errors");
    $fflush(STDIN);
    check($ferror(STDIN, err_msg) == 0, "fflush clears STDIN ferror");
    check($fseek(STDIN, 0, 0) == -1 && $ferror(STDIN, err_msg) != 0, "fseek on STDIN errors");
    $fflush(STDIN);
    check($rewind(STDIN) == -1 && $ferror(STDIN, err_msg) != 0, "rewind on STDIN errors");
    $fflush(STDIN);
    check($fseek(STDIN, 0, 99) == -1 && $ferror(STDIN, err_msg) != 0, "invalid fseek whence errors");
    $fflush(STDIN);

    // Writing to read-only STDIN fails and records ferror.
    $fwrite(STDIN, "ignored");
    check($ferror(STDIN, err_msg) != 0, "fwrite to STDIN sets ferror");

    // §21.3.4.4: $fread into integral var and memory array after $fclose.
    code = $fread(word, STDIN);
    check(code == 2 && word == 16'h4142 && $ferror(STDIN, err_msg) == 0,
          "fread integral reads after fclose and clears ferror");
    code = $fread(mem, STDIN);
    check(code == 2 && mem[0] == 8'h43 && mem[1] == 8'h44, "fread memory reads two bytes");

    // EOF behavior (including task-form $fgets) and recovery via $ungetc.
    $fgets(line, STDIN);
    check(line == "" && $feof(STDIN) != 0, "task fgets sets EOF at end of STDIN");
    check($fgetc(STDIN) == -1 && $feof(STDIN) != 0, "fgetc hits EOF");
    check($fscanf(STDIN, "%s", tok) == -1, "fscanf returns -1 at EOF");
    check($fgets(line, STDIN) == 0, "fgets returns 0 at EOF");
    check($fread(word, STDIN) == 0, "fread returns 0 at EOF");
    check($ungetc("Z", STDIN) == 0 && $feof(STDIN) == 0, "ungetc clears EOF on STDIN");
    check($fgetc(STDIN) == "Z", "fgetc reads byte pushed after EOF");
    check($fgetc(STDIN) == -1 && $feof(STDIN) != 0, "fgetc returns to EOF");
    $finish;
  end
endmodule
"#;

    let dir = TempDir::new("all_ops");
    let path = dir.write("top.sv", sv);
    let mut guard = ChildGuard::new(
        Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["-s", "top"])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn xezim"),
    );

    {
        let mut stdin = guard.inner_mut().stdin.take().expect("stdin pipe");
        stdin
            .write_all(b"alpha 42 be\nXrest\nsecond\nABCD")
            .expect("write stdin payload");
    }

    let stdout_pipe = guard.inner_mut().stdout.take().expect("stdout pipe");
    let stdout_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        let mut reader = BufReader::new(stdout_pipe);
        std::io::Read::read_to_string(&mut reader, &mut buf).expect("read stdout");
        buf
    });

    let status = guard.wait_with_deadline(Instant::now() + Duration::from_secs(15), "all_ops");
    let stdout = stdout_handle.join().expect("join stdout reader");

    assert!(
        status.success(),
        "xezim exited with {:?}\nstdout:\n{}",
        status,
        stdout
    );
    let fails: Vec<&str> = stdout.lines().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "failures: {fails:#?}\nstdout:\n{stdout}");
    let pass_count = stdout.lines().filter(|l| l.starts_with("PASS")).count();
    assert_eq!(pass_count, 25, "unexpected PASS count\nstdout:\n{stdout}");
}

#[test]
fn stdin_descriptor_interactive_bidirectional_pipe_no_deadlock() {
    let sv = r#"
module top;
  localparam int STDIN = 32'h8000_0000;
  string cmd, line;
  int id, n;

  initial begin
    n = $fscanf(STDIN, "%s %d", cmd, id);
    $display("ACK %0d %s %0d", n, cmd, id);
    $fflush();

    n = $fscanf(STDIN, "%s %d", cmd, id);
    $display("ACK %0d %s %0d", n, cmd, id);
    $fflush();

    // Consume the newline left by the previous %d, then read one line with $fgets.
    void'($fgetc(STDIN));
    n = $fgets(line, STDIN);
    $display("LINE %0d %s", n, line);
    $fflush();

    // Wait for EOF when the parent closes the pipe.
    n = $fscanf(STDIN, "%s", cmd);
    $display("END %0d %0d", n, $feof(STDIN));
    $fflush();
    $finish;
  end
endmodule
"#;

    let dir = TempDir::new("interactive");
    let path: PathBuf = dir.write("top.sv", sv);
    assert!(Path::new(&path).exists());

    let mut guard = ChildGuard::new(
        Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["-s", "top"])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn xezim"),
    );

    let mut stdin = guard.inner_mut().stdin.take().expect("stdin pipe");
    let stdout = guard.inner_mut().stdout.take().expect("stdout pipe");
    let (tx, rx) = mpsc::channel::<String>();
    let reader_thread = std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(20);
    let read_line_with_deadline = |label: &str| -> String {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out waiting for {label} (possible STDIN read-ahead deadlock)"
            );
            match rx.recv_timeout(remaining) {
                Ok(line) => {
                    if line.starts_with("ACK ")
                        || line.starts_with("LINE ")
                        || line.starts_with("END ")
                    {
                        return line;
                    }
                }
                Err(e) => {
                    panic!(
                        "timed out waiting for {label} (possible STDIN read-ahead deadlock): {e}"
                    );
                }
            }
        }
    };

    // Round 1: write one line while keeping STDIN open, expect immediate reply.
    writeln!(stdin, "REQ 1").expect("write round 1");
    stdin.flush().expect("flush round 1");
    assert_eq!(read_line_with_deadline("round 1"), "ACK 2 REQ 1");

    // Round 2: write second line while keeping STDIN open, expect immediate reply.
    writeln!(stdin, "REQ 2").expect("write round 2");
    stdin.flush().expect("flush round 2");
    assert_eq!(read_line_with_deadline("round 2"), "ACK 2 REQ 2");

    // Round 3: $fgets over the same open pipe.
    writeln!(stdin, "third payload").expect("write round 3");
    stdin.flush().expect("flush round 3");
    assert_eq!(
        read_line_with_deadline("round 3"),
        "LINE 14 third payload"
    );

    // Close STDIN to deliver EOF and verify clean exit.
    drop(stdin);
    assert_eq!(read_line_with_deadline("EOF"), "END -1 1");

    let status = guard.wait_with_deadline(deadline, "interactive");
    let _ = reader_thread.join();
    assert!(status.success(), "xezim exited with {:?}", status);
}
