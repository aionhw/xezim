//! §20.6.2: `$bits` of a dynamically sized variable is the size of its
//! current value. A compiled statement sized a string by its storage
//! (1024 bits), directly and as a replication count; strings, queues and
//! dynamic arrays now stay in the interpreter, which reads the size.

fn run(src: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_bits_run_time_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run design");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

/// A string, a dynamic array and a queue that change size between reads, in
/// a sum and as a replication count.
#[test]
fn bits_of_dynamically_sized_variables_follow_their_size() {
    let text = run(DESIGN);
    let got: Vec<&str> = text
        .lines()
        .filter(|l| {
            l.split_once(": ")
                .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
        })
        .collect();
    assert_eq!(
        got,
        [
            "0: 96 32 32 0000000f",
            "1: 161 17 65 00000003",
            "2: x x x 00000000"
        ],
        "{text}"
    );
}

/// §6.16, §20.6.2: `$bits` of an element of an array of strings follows
/// the element, and `$bits` of a character of a string is 8, in an
/// `always_comb` and in a continuous assignment, of the top module and of a
/// sub-instance; `$bits` of the sub-instance's string follows the string.
#[test]
fn bits_of_string_elements_and_characters() {
    let text = run(DESIGN_STRINGS);
    let got: Vec<&str> = text
        .lines()
        .filter(|l| {
            l.split_once(": ")
                .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
        })
        .collect();
    assert_eq!(
        got,
        ["0: 48 8 8 48 | 8 8 40", "1: 16 8 8 16 | 8 8 24"],
        "{text}"
    );
}

const DESIGN_STRINGS: &str = r#"
module sub;
  string s;
  logic [1:0] i;
  int b1, b2, b3;
  always_comb b1 = $bits(s[i]);
  assign b2 = $bits(s[i]);
  always_comb b3 = $bits(s);
  initial begin s = "hello"; i = 2'd1; end
endmodule
module top;
  string sa [4];
  string ts;
  logic [1:0] idx;
  int c1, c2, c3, c4;
  sub u();
  always_comb c1 = $bits(sa[idx]);
  always_comb c2 = $bits(ts[idx]);
  assign c3 = $bits(ts[idx]);
  assign c4 = $bits(sa[idx]);
  initial begin
    sa[0] = "ab"; sa[1] = "abcdef"; ts = "xyz"; idx = 2'd1;
    #1 $display("0: %0d %0d %0d %0d | %0d %0d %0d", c1, c2, c3, c4, u.b1, u.b2, u.b3);
    idx = 2'd0; u.s = "hey"; sa[1] = "a";
    #1 $display("1: %0d %0d %0d %0d | %0d %0d %0d", c1, c2, c3, c4, u.b1, u.b2, u.b3);
  end
endmodule
"#;

const DESIGN: &str = r#"
module top;
  int dyn [];
  int q [$];
  string gs;
  logic [7:0] a;
  logic [31:0] r1, r2, r3, r4;
  always_comb begin
    r1 = $bits(dyn) + a;
    r2 = $bits(gs) + a;
    r3 = $bits(q) + a;
    r4 = {{($bits(gs) / 8){1'b1}}};
  end
  initial begin
    dyn = new[3]; gs = "abcd"; q.push_back(1); a = 0;
    #1 $display("0: %0d %0d %0d %h", r1, r2, r3, r4);
    dyn = new[5]; gs = "ab"; q.push_back(2); a = 1;
    #1 $display("1: %0d %0d %0d %h", r1, r2, r3, r4);
    dyn.delete(); gs = ""; q.delete(); a = 8'hx;
    #1 $display("2: %0d %0d %0d %h", r1, r2, r3, r4);
  end
endmodule
"#;
