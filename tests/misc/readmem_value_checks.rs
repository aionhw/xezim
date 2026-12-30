//! IEEE 1800 §21.4 / §21.4.2: `$readmemb`/`$readmemh` into 2-state
//! elements convert X/Z data to 0; an enumerated value out of range
//! for its type is an error and no further reading takes place; the
//! file holds only numbers in the task's radix, so an invalid digit
//! is an error rather than a silent 0; and the filename is a string
//! or integral value, never a real. All four used to load silently
//! (`bit` elements came back `xx`, enum value 2 loaded into a
//! {0, 1, 7} enum, `0A` in a binary file loaded 0, and
//! `$readmemh(3.5, m)` merely warned the file could not open).

use xezim::simulate;

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_rmv_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn t_lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|") || l.contains("[xezim][error]"))
        .collect()
}

#[test]
fn readmem_two_state_enum_and_digit_checks() {
    let d = scratch("checks");
    let f = |n: &str, c: &str| {
        std::fs::write(d.join(n), c).unwrap();
        d.join(n).display().to_string()
    };
    let src = format!(
        r#"
module t;
  typedef enum logic [2:0] {{A = 0, B = 1, C = 7}} e_t;
  bit [7:0] bm [0:1];
  int im [0:1];
  e_t em [0:2];
  logic [7:0] lm [0:1];
  bit [7:0] nd [2][2];
  initial begin
    bm = '{{8'hff, 8'hff}};
    $readmemb("{}", bm);
    $display("T|bit %h %h", bm[0], bm[1]);
    im = '{{-1, -1}};
    $readmemh("{}", im);
    $display("T|int %0d %0d", im[0], im[1]);
    em = '{{A, C, C}};
    $readmemh("{}", em);
    $display("T|enum %0d %0d %0d", em[0], em[1], em[2]);
    lm = '{{8'hff, 8'hff}};
    $readmemb("{}", lm);
    $display("T|bad-digit %h %h", lm[0], lm[1]);
    nd = '{{'{{8'hff, 8'hff}}, '{{8'hff, 8'hff}}}};
    $readmemb("{}", nd);
    $display("T|nd %h %h %h %h", nd[0][0], nd[0][1], nd[1][0], nd[1][1]);
    $readmemh(3.5, lm);
    $display("T|real-name %h", lm[0]);
    $finish;
  end
endmodule
"#,
        f("a.bin", "XX ZZ\n"),
        f("b.hex", "x 1z\n"),
        // 2 is out of range for {0, 1, 7}: error, and the 1 after it
        // is not read.
        f("c.hex", "1\n2\n1\n"),
        // A is not a binary digit: error, and 101 after it is not read.
        // The block comment is legal file content (§21.4).
        f("d.bin", "/* hdr */ 0A\n101\n"),
        f("e.bin", "1x 10 /* mid */ zz 11\n"),
    );
    let got = t_lines(&src);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(got.len(), 9, "{got:?}");
    assert_eq!(got[0], "T|bit 00 00");
    assert_eq!(got[1], "T|int 0 16");
    assert!(got[2].contains("$readmemh") && got[2].contains("out of range"), "{got:?}");
    assert_eq!(got[3], "T|enum 1 7 7");
    assert!(got[4].contains("$readmemb") && got[4].contains("not a binary"), "{got:?}");
    assert_eq!(got[5], "T|bad-digit ff ff");
    assert_eq!(got[6], "T|nd 02 02 00 03");
    assert!(got[7].contains("$readmemh") && got[7].contains("not a real"), "{got:?}");
    assert_eq!(got[8], "T|real-name ff");
}
