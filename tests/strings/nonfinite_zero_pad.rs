//! IEEE 1800-2023 §21.2.1.1: "The format specifications in Table 21-2 are
//! used with real numbers (i.e., real and shortreal types) and have the full
//! formatting capabilities available in the C language." C (ISO C
//! §7.21.6.1, the `0` flag) pads with leading zeros only for the numeric
//! conversions of finite values; an infinity or a NaN is padded with spaces,
//! so `%08f` of +inf is `     inf`, never `00000inf`.
//!
//! NaN keeps its sign bit as in C (`format_sibling_fixes` checks the
//! unpadded specifiers). The sign of the NaN that `0.0 / 0.0` makes is the
//! host CPU's, so the expected text is derived from the host below.

use xezim::simulate;

/// `-` when the host's `0.0 / 0.0` has its sign bit set (x86), else empty
/// (Arm); the sign of `-(0.0 / 0.0)` is the opposite.
fn nan_sign() -> (&'static str, &'static str) {
    if (0.0f64 / std::hint::black_box(0.0f64)).is_sign_negative() {
        ("-", "")
    } else {
        ("", "-")
    }
}

/// `nan` (or `NAN`) right-aligned in eight columns, with `sign`.
fn pad8(sign: &str, body: &str) -> String {
    format!("{:>8}", format!("{sign}{body}"))
}

fn line(sim: &xezim::compiler::Simulator, tag: &str) -> String {
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .find(|m| m.starts_with(tag))
        .unwrap_or_else(|| panic!("no output line starting with {}", tag))
}

/// `%08f`/`%08F`/`%08e`/`%08E`/`%08g`/`%08G` of +inf, -inf and NaN, for
/// `real` and `shortreal` operands (§21.2.1.1 Table 21-2, §6.12).
#[test]
fn zero_flag_space_pads_nonfinite_reals() {
    let sim = simulate(
        r#"
module tb;
  real pinf, ninf, nanv, nnan;
  shortreal spinf, sninf, snan;
  initial begin
    pinf = 1.0 / 0.0;
    ninf = -1.0 / 0.0;
    nanv = 0.0 / 0.0;
    nnan = -(0.0 / 0.0);
    spinf = pinf;
    sninf = ninf;
    snan = nanv;
    $display("f=[%08f][%08f][%08f][%08f]", pinf, ninf, nanv, nnan);
    $display("F=[%08F][%08F][%08F][%08F]", pinf, ninf, nanv, nnan);
    $display("e=[%08e][%08e][%08e][%08e]", pinf, ninf, nanv, nnan);
    $display("E=[%08E][%08E][%08E][%08E]", pinf, ninf, nanv, nnan);
    $display("g=[%08g][%08g][%08g][%08g]", pinf, ninf, nanv, nnan);
    $display("G=[%08G][%08G][%08G][%08G]", pinf, ninf, nanv, nnan);
    $display("sf=[%08f][%08F][%08e][%08E][%08g][%08G]", spinf, spinf, spinf, spinf, spinf, spinf);
    $display("sn=[%08f][%08F][%08e][%08E][%08g][%08G]", sninf, sninf, sninf, sninf, sninf, sninf);
    $display("sq=[%08f][%08F][%08e][%08E][%08g][%08G]", snan, snan, snan, snan, snan, snan);
  end
endmodule
"#,
        100,
    )
    .expect("simulate failed");

    for (tag, inf, nan) in [
        ("f=", "inf", "nan"),
        ("F=", "INF", "NAN"),
        ("e=", "inf", "nan"),
        ("E=", "INF", "NAN"),
        ("g=", "inf", "nan"),
        ("G=", "INF", "NAN"),
    ] {
        let (n, nn) = nan_sign();
        assert_eq!(
            line(&sim, tag),
            format!(
                "{tag}[     {inf}][    -{inf}][{}][{}]",
                pad8(n, nan),
                pad8(nn, nan)
            )
        );
    }
    assert_eq!(
        line(&sim, "sf="),
        "sf=[     inf][     INF][     inf][     INF][     inf][     INF]"
    );
    assert_eq!(
        line(&sim, "sn="),
        "sn=[    -inf][    -INF][    -inf][    -INF][    -inf][    -INF]"
    );
    let (n, _) = nan_sign();
    let (l, u) = (pad8(n, "nan"), pad8(n, "NAN"));
    assert_eq!(line(&sim, "sq="), format!("sq=[{l}][{u}][{l}][{u}][{l}][{u}]"));
}

/// Precision, `-`, `+`, a zero or too-small width, and a plain width with a
/// non-finite operand (§21.2.1.1, §21.2.1.2). The `+` forms take a run-time
/// format string because slang rejects `%+f` in a format literal.
#[test]
fn nonfinite_padding_honours_flags_width_and_precision() {
    let sim = simulate(
        r#"
module tb;
  real pinf, ninf, nanv;
  string fmt;
  initial begin
    pinf = 1.0 / 0.0;
    ninf = -1.0 / 0.0;
    nanv = 0.0 / 0.0;
    $display("P=[%08.2f][%08.2e][%08.2g][%08.2f]", ninf, ninf, ninf, nanv);
    $display("L=[%-08f][%-08f][%-08f]", pinf, ninf, nanv);
    $display("Z=[%0f][%0e][%0g][%03f][%03f]", pinf, ninf, nanv, ninf, nanv);
    $display("W=[%8f][%8e][%8g]", pinf, ninf, nanv);
    fmt = "[%+08f][%+08f][%+08f]";
    $display("Pf=%s", $sformatf(fmt, pinf, ninf, nanv));
    fmt = "[%+08e][%+08e][%+08e]";
    $display("Pe=%s", $sformatf(fmt, pinf, ninf, nanv));
    fmt = "[%+08g][%+08g][%+08g]";
    $display("Pg=%s", $sformatf(fmt, pinf, ninf, nanv));
    fmt = "[%+-08f][%+-08f][%+-08f]";
    $display("PL=%s", $sformatf(fmt, pinf, ninf, nanv));
  end
endmodule
"#,
        100,
    )
    .expect("simulate failed");

    let (n, _) = nan_sign();
    // `+` adds a sign only to a NaN that has none, as it does in C.
    let plus = if n.is_empty() { "+" } else { n };
    let nan = format!("{n}nan");
    assert_eq!(
        line(&sim, "P="),
        format!("P=[    -inf][    -inf][    -inf][{}]", pad8(n, "nan"))
    );
    // Left justification pads on the right.
    assert_eq!(
        line(&sim, "L="),
        format!("L=[inf     ][-inf    ][{nan:<8}]")
    );
    // No padding when the width does not exceed the text.
    assert_eq!(
        line(&sim, "Z="),
        format!("Z=[inf][-inf][{nan}][-inf][{nan:>3}]")
    );
    // A width without `0` pads with spaces.
    assert_eq!(
        line(&sim, "W="),
        format!("W=[     inf][    -inf][{}]", pad8(n, "nan"))
    );
    for tag in ["Pf=", "Pe=", "Pg="] {
        assert_eq!(
            line(&sim, tag),
            format!("{tag}[    +inf][    -inf][{}]", pad8(plus, "nan"))
        );
    }
    assert_eq!(
        line(&sim, "PL="),
        format!("PL=[+inf    ][-inf    ][{:<8}]", format!("{plus}nan"))
    );
}

/// Every formatting task shares the rule: `$sformatf`, `$sformat`, `$swrite`
/// (§21.3.3), `$display`, `$strobe` (§21.2.1, §21.2.2) and `$fdisplay`
/// (§21.3.2).
#[test]
fn nonfinite_zero_flag_in_each_formatting_task() {
    let dir = std::env::temp_dir().join(format!("xezim_nonfinite_zero_pad_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.txt");
    let src = format!(
        r#"
module tb;
  real pinf, ninf, nanv;
  string s;
  integer fd;
  initial begin
    pinf = 1.0 / 0.0;
    ninf = -1.0 / 0.0;
    nanv = 0.0 / 0.0;
    s = $sformatf("[%08f][%08e][%08g]", pinf, ninf, nanv);
    $display("sformatf=%s", s);
    $sformat(s, "[%08F][%08E][%08G]", pinf, ninf, nanv);
    $display("sformat=%s", s);
    $swrite(s, "[%08f][%08e][%08g]", ninf, nanv, pinf);
    $display("swrite=%s", s);
    $display("display=[%08f][%08e][%08g]", nanv, pinf, ninf);
    $strobe("strobe=[%08f][%08e][%08g]", pinf, ninf, nanv);
    fd = $fopen("{out}", "w");
    $fdisplay(fd, "fdisplay=[%08f][%08E][%08g]", pinf, ninf, nanv);
    $fclose(fd);
  end
endmodule
"#,
        out = out.display()
    );
    let sim = simulate(&src, 100);
    let text = std::fs::read_to_string(&out);
    let _ = std::fs::remove_dir_all(&dir);
    let sim = sim.expect("simulate failed");
    let text = text.expect("fdisplay output file missing");

    let (n, _) = nan_sign();
    let (nan, nan_u) = (pad8(n, "nan"), pad8(n, "NAN"));
    assert_eq!(
        line(&sim, "sformatf="),
        format!("sformatf=[     inf][    -inf][{nan}]")
    );
    assert_eq!(
        line(&sim, "sformat="),
        format!("sformat=[     INF][    -INF][{nan_u}]")
    );
    assert_eq!(
        line(&sim, "swrite="),
        format!("swrite=[    -inf][{nan}][     inf]")
    );
    assert_eq!(
        line(&sim, "display="),
        format!("display=[{nan}][     inf][    -inf]")
    );
    assert_eq!(
        line(&sim, "strobe="),
        format!("strobe=[     inf][    -inf][{nan}]")
    );
    assert_eq!(text, format!("fdisplay=[     inf][    -INF][{nan}]\n"));
}

/// Finite values keep the `0` flag's zero padding after the sign, as in C
/// (§21.2.1.1): these pass on main as well and guard the finite path.
#[test]
fn finite_reals_keep_zero_padding() {
    let sim = simulate(
        r#"
module tb;
  real v[4];
  initial begin
    v[0] = -1.5;
    v[1] = $bitstoreal(64'h8000_0000_0000_0000);
    v[2] = 0.0;
    v[3] = 1.5;
    $display("f=[%08.2f][%08.2f][%08.2f][%08.2f]", v[0], v[1], v[2], v[3]);
    $display("g=[%08g][%08g][%08g][%08g]", v[0], v[1], v[2], v[3]);
    $display("e=[%010.2e][%010.2e][%010.2e][%010.2e]", v[0], v[1], v[2], v[3]);
    $display("l=[%-08.2f][%-08.2f][%-08.2f][%-08.2f]", v[0], v[1], v[2], v[3]);
  end
endmodule
"#,
        100,
    )
    .expect("simulate failed");

    assert_eq!(
        line(&sim, "f="),
        "f=[-0001.50][-0000.00][00000.00][00001.50]"
    );
    assert_eq!(
        line(&sim, "g="),
        "g=[-00001.5][-0000000][00000000][000001.5]"
    );
    assert_eq!(
        line(&sim, "e="),
        "e=[-01.50e+00][-00.00e+00][000.00e+00][001.50e+00]"
    );
    assert_eq!(
        line(&sim, "l="),
        "l=[-1.50   ][-0.00   ][0.00    ][1.50    ]"
    );
}
