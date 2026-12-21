//! A leading zero in a decimal field width (`%02d`): by default the
//! IEEE 1800-2023 §21.2.1.2/.3 behavior — the width is a plain decimal
//! number (`02` is 2, no zero-fill flag) and decimals space-pad, so
//! `%02d` of 0 is ` 0`. The C-style zero-fill that UVM env naming in
//! reference logs relies on (`master_agent[00]`) is an opt-in divergence:
//! `--relax-format-zero-pad` (or `XEZIM_RELAX_FORMAT_ZERO_PAD=1`).
//!
//! Either way `%2d` space-pads, `%0d` is the minimum-width form, `%-02d`
//! left-justifies with spaces, an unknown value space-pads, and text
//! conversions zero-fill in front of the whole field (`%04c` of 'c' is
//! `000c`), so a leading '-' in text is never corrupted (`"-a"` becomes
//! `00-a`, never `-00a`). Both the AST formatter (`$display`) and the
//! compiled `$sformatf` template filler must agree in each mode.

use std::path::PathBuf;
use std::process::Command;

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

const AST_SRC: &str = r#"
module tb;
  string s;
  initial begin
    s = $sformatf("master_agent[%02d]", 0);
    $display("A=[%s]", s);
    $display("B=[%02d][%03d][%2d][%0d][%-02d|][%04d][%+05d]",
             0, 5, 5, 5, 5, -5, 5);
    $display("C=[%02x][%04s][%04s][%04c][%04c]", 10, "ab", "-a", 8'h2d, 8'h61);
    $display("D=[%04d][%04d][%04d]", 4'bx, 4'bz, 4'b1x0);
    $display("F=[%+05d]", 5);
    $finish;
  end
endmodule
"#;

const COMPILED_SRC: &str = r#"
class C;
  function string tag(int i, string s, logic [3:0] v);
    return $sformatf("agent[%03d|%3d|%-03d|%04d|%02d|%0d|%04s|%04c|%04d]",
                     i, i, i, -i, 0, i, s, 8'h2d, v);
  endfunction
endclass
module tb2;
  initial begin
    C c = new();
    string s;
    for (int i = 0; i < 200; i++) s = c.tag(i, "-a", 4'bx);
    $display("S=[%s]", s);
    $display("T=[%s]", c.tag(7, "-a", 4'bz));
    $display("U=[%s]", c.tag(0, "ab", 4'd5));
    $finish;
  end
endmodule
"#;

#[test]
fn decimal_leading_zero_width_space_pads_by_default() {
    // §21.2.1.3 default, AST formatter.
    assert_eq!(
        lines(AST_SRC),
        [
            "A=[master_agent[ 0]]",
            "B=[ 0][  5][ 5][5][5 |][  -5][   +5]",
            "C=[0a][00ab][00-a][000-][000a]",
            "D=[   x][   z][   X]",
            "F=[   +5]",
        ]
    );
}

#[test]
fn decimal_space_pad_in_compiled_method_by_default() {
    // Prove the compiled template path ran (and that the AST path agrees)
    // by running under both method policies in isolated subprocesses.
    if !super::compiled_method_test_env::policies(&[("1", "0"), ("0", "0")]) {
        return;
    }
    assert_eq!(
        lines(&COMPILED_SRC.replace("module tb2;", "module tb;")),
        [
            "S=[agent[199|199|199|-199| 0|199|00-a|000-|   x]]",
            "T=[agent[  7|  7|7  |  -7| 0|7|00-a|000-|   z]]",
            "U=[agent[  0|  0|0  |   0| 0|0|00ab|000-|   5]]",
        ]
    );
}

#[test]
fn plus_flag_in_compiled_method_uses_ast_formatter() {
    // The compiled-template parser declines `%+d` (no plus in FmtSeg), so
    // the method stays on the AST formatter and both paths agree by
    // construction; pin the default-mode result under both policies.
    if !super::compiled_method_test_env::policies(&[("1", "0"), ("0", "0")]) {
        return;
    }
    let out = lines(
        r#"
class C;
  function string tag(int i);
    return $sformatf("[%+05d]", i);
  endfunction
endclass
module tb;
  initial begin
    C c = new();
    string s;
    for (int i = 0; i < 200; i++) s = c.tag(i);
    $display("P=%s", c.tag(5));
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["P=[   +5]"]);
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_zero_pad_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The CLI design: AST shapes and the compiled-method shape in one top,
/// so a single `$finish` ends the run after both have printed.
const CLI_SRC: &str = r#"
class C;
  function string tag(int i, string s, logic [3:0] v);
    return $sformatf("agent[%03d|%3d|%-03d|%04d|%02d|%0d|%04s|%04c|%04d]",
                     i, i, i, -i, 0, i, s, 8'h2d, v);
  endfunction
endclass
module tb;
  string s;
  initial begin
    s = $sformatf("master_agent[%02d]", 0);
    $display("A=[%s]", s);
    $display("B=[%02d][%03d][%2d][%0d][%-02d|][%04d][%+05d]",
             0, 5, 5, 5, 5, -5, 5);
    $display("C=[%02x][%04s][%04s][%04c][%04c]", 10, "ab", "-a", 8'h2d, 8'h61);
    $display("D=[%04d][%04d][%04d]", 4'bx, 4'bz, 4'b1x0);
    $display("E=[%4s][%04s]", "é", "é");
    $display("F=[%+05d]", 5);
    begin
      C c = new();
      string t;
      for (int i = 0; i < 200; i++) t = c.tag(i, "-a", 4'bx);
      $display("S=[%s]", t);
      $display("T=[%s]", c.tag(7, "-a", 4'bz));
      $display("U=[%s]", c.tag(0, "ab", 4'd5));
    end
    $finish;
  end
endmodule
"#;

/// Run the CLI on `CLI_SRC`; returns stdout lines.
/// `args`/`env`/`extra` select the mode.
fn run_cli(
    tag: &str,
    args: &[&str],
    env: &[(&str, &str)],
    extra: &[(&str, &str)],
) -> Vec<String> {
    let dir = scratch(tag);
    std::fs::write(dir.join("tb.sv"), CLI_SRC).unwrap();
    for (name, body) in extra {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .env_remove("XEZIM_RELAX_FORMAT_ZERO_PAD")
        .envs(env.iter().copied())
        .arg("--no-cache")
        .args(args)
        .arg("tb.sv")
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "xezim failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn relax_format_zero_pad_flag_zero_pads_decimal() {
    // Opt-in divergence, AST and compiled paths alike: zeros after any
    // sign (`%04d` of -5 is `-005`, `%+05d` of 5 is `+0005`), unknown
    // values and left-justify still space-pad, text conversions unchanged.
    let out = run_cli("flag", &["--relax-format-zero-pad"], &[], &[]);
    for expect in [
        "A=[master_agent[00]]",
        "B=[00][005][ 5][5][5 |][-005][+0005]",
        "C=[0a][00ab][00-a][000-][000a]",
        "D=[   x][   z][   X]",
        // SV strings are byte sequences: the two UTF-8 bytes of é count
        // as two characters of field width, in both modes.
        "E=[  é][00é]",
        "F=[+0005]",
        "S=[agent[199|199|199|-199|00|199|00-a|000-|   x]]",
        "T=[agent[007|  7|7  |-007|00|7|00-a|000-|   z]]",
        "U=[agent[000|  0|0  |0000|00|0|00ab|000-|0005]]",
    ] {
        assert!(out.iter().any(|l| l == expect), "missing {expect} in {out:?}");
    }
}

#[test]
fn relax_format_zero_pad_env_and_args_file() {
    // The env switch is the same opt-in as the flag.
    let out = run_cli("env", &[], &[("XEZIM_RELAX_FORMAT_ZERO_PAD", "1")], &[]);
    assert!(out.iter().any(|l| l == "A=[master_agent[00]]"), "{out:?}");
    assert!(
        out.iter()
            .any(|l| l == "U=[agent[000|  0|0  |0000|00|0|00ab|000-|0005]]"),
        "{out:?}"
    );
    // And the flag is accepted from an args file, like
    // --relax-driver-conflicts.
    let out = run_cli(
        "argsfile",
        &["-f", "args.f"],
        &[],
        &[("args.f", "--relax-format-zero-pad\n")],
    );
    assert!(out.iter().any(|l| l == "A=[master_agent[00]]"), "{out:?}");
}

#[test]
fn cli_default_space_pads_decimal() {
    // No flag, no env: the CLI default is the §21.2.1.3 space-pad.
    let out = run_cli("default", &[], &[], &[]);
    assert!(out.iter().any(|l| l == "A=[master_agent[ 0]]"), "{out:?}");
    assert!(
        out.iter()
            .any(|l| l == "U=[agent[  0|  0|0  |   0| 0|0|00ab|000-|   5]]"),
        "{out:?}"
    );
}
