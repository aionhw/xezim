//! Batch 22 DPI-C regression tests:
//! - #1858: `$unit` unpacked-array typedef shadowed by module typedef (no SIGSEGV),
//!   plus generate-local array typedef on DPI import, shadowed `$unit` DPI export
//!   returning by function-name assignment, and shadowed `$unit` DPI export self-recursion.
//! - #1862: DPI-C open-array actuals that are unpacked array slices (`a[1:3]`,
//!   `a[i+:3]`, `desc[3:1]`) and sub-array rows (`m[1]`) with single evaluation of
//!   index side effects and `output` zero-init.

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn shared_lib(dir: &Path, stem: &str, src: &str, extra_args: &[&str]) -> PathBuf {
    let c = dir.join(format!("{stem}.c"));
    let so = dir.join(format!("{stem}.so"));
    std::fs::write(&c, src).unwrap();
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC"])
        .args(extra_args)
        .arg(&c)
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for {}", c.display());
    so
}

#[test]
fn batch22_1858_unit_dpi_shadowed_typedef_and_export_corner_cases() {
    let dir = scratch("batch22_1858");
    let lib = shared_lib(
        &dir,
        "dpi1858",
        r#"
extern int exp_retname(void);
extern int exp_fact(int n);
int sum4(const int v[4]) { return v[0] + 10*v[1] + 100*v[2] + 1000*v[3]; }
int call_exp_retname(void) { return exp_retname(); }
int call_exp_fact(int n) { return exp_fact(n); }
"#,
        &[],
    );
    let sv = dir.join("repro1858.sv");
    std::fs::write(
        &sv,
        r#"
typedef int row_t[4];
import "DPI-C" function int sum4(input row_t v);
import "DPI-C" context function int call_exp_retname();
import "DPI-C" context function int call_exp_fact(input int n);
export "DPI-C" function exp_retname;
export "DPI-C" function exp_fact;

function int exp_retname();
  exp_retname = 123;
endfunction

function automatic int exp_fact(input int n);
  if (n <= 1) return 1;
  return n * exp_fact(n - 1);
endfunction

module top;
  typedef int row_t;
  int a[4] = '{1, 2, 3, 4};

  function int exp_retname();
    return 999;
  endfunction
  function automatic int exp_fact(input int n);
    return 777;
  endfunction

  if (1) begin : gen
    typedef int local_t[4];
    import "DPI-C" function int sum4(input local_t v);
    int g[4] = '{2, 3, 4, 5};
    initial begin
      #1;
      $display("GEN=%0d", sum4(g));
    end
  end

  initial begin
    $display("RES=%0d", sum4(a));
    $display("RETNAME=%0d MOD=%0d", call_exp_retname(), exp_retname());
    $display("FACT=%0d MOD=%0d", call_exp_fact(5), exp_fact(5));
    #5;
    $finish;
  end
endmodule
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--dpi-lib"])
        .arg(&lib)
        .arg(&sv)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}\nstdout={stdout}");
    assert!(stdout.contains("RES=4321"), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("GEN=5432"), "stdout={stdout}\nstderr={stderr}");
    assert!(
        stdout.contains("RETNAME=123 MOD=999"),
        "stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.contains("FACT=120 MOD=777"),
        "stdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn batch22_1862_dpi_open_array_slices_and_rows() {
    let dir = scratch("batch22_1862");
    let inc = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("include");
    let inc_flag = format!("-I{}", inc.display());
    let lib = shared_lib(
        &dir,
        "dpi1862",
        r#"
#include "svdpi.h"
double sum_oa(const svOpenArrayHandle h) {
  double s = 0.0;
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++)
    s += *(const double*)svGetArrElemPtr1(h, i);
  return s + 1000.0 * svSize(h, 1);
}
void add_oa(const svOpenArrayHandle h, double d) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++)
    *(double*)svGetArrElemPtr1(h, i) += d;
}
int desc_info(const svOpenArrayHandle h) {
  int l = svLeft(h, 1), r = svRight(h, 1);
  int v_left  = *(const int*)svGetArrElemPtr1(h, l);
  int v_right = *(const int*)svGetArrElemPtr1(h, r);
  return l * 10000 + r * 1000 + v_left * 10 + v_right;
}
"#,
        &[inc_flag.as_str()],
    );
    let sv = dir.join("repro1862.sv");
    std::fs::write(
        &sv,
        r#"
module top;
  import "DPI-C" function real sum_oa(input real a[]);
  import "DPI-C" function void add_oa(inout real a[], input real d);
  import "DPI-C" function int  desc_info(input int a[]);
  real a[0:4] = '{1.0, 2.5, 3.5, 4.5, 5.0};
  real m[0:1][0:2] = '{'{1.0, 2.0, 3.0}, '{4.0, 5.0, 6.0}};
  int desc[4:0] = '{9, 8, 7, 6, 5};
  int idx = 1;
  real r_whole, r_slice, r_row;
  int di;
  initial begin
    r_whole = sum_oa(a);
    r_slice = sum_oa(a[1:3]);
    r_row   = sum_oa(m[1]);
    di      = desc_info(desc[3:1]);
    $display("%s whole: got=%g", (r_whole == 5016.5) ? "PASS" : "FAIL", r_whole);
    $display("%s slice: got=%g", (r_slice == 3010.5) ? "PASS" : "FAIL", r_slice);
    $display("%s row:   got=%g", (r_row   == 3015.0) ? "PASS" : "FAIL", r_row);
    $display("%s desc:  got=%0d", (di == 31086) ? "PASS" : "FAIL", di);
    add_oa(a[idx++ +: 3], 10.0);
    $display("%s inout: idx=%0d a=%g,%g,%g,%g,%g",
      (idx == 2 && a[0] == 1.0 && a[1] == 12.5 && a[2] == 13.5 && a[3] == 14.5 && a[4] == 5.0)
        ? "PASS" : "FAIL",
      idx, a[0], a[1], a[2], a[3], a[4]);
    $finish;
  end
endmodule
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--dpi-lib"])
        .arg(&lib)
        .arg(&sv)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}\nstdout={stdout}");
    assert!(
        !stderr.contains("DPI open-array actual"),
        "unexpected fallback warning in stderr:\n{stderr}"
    );
    for tag in ["whole:", "slice:", "row:", "desc:", "inout:"] {
        assert!(
            stdout.contains(&format!("PASS {tag}")),
            "missing PASS {tag} in stdout:\n{stdout}\nstderr:\n{stderr}"
        );
    }
}
