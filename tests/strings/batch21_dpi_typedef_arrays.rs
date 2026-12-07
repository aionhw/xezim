//! #1852: DPI-C unpacked-array typedef formals, struct-member unpacked-array
//! typedefs, declaring-scope typedef isolation, and shadowed `$unit` DPI
//! exports (IEEE 1800-2023 §6.18, §7.4.2, §35.5.5–§35.5.6, Annex H.7.6/H.7.8).

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn shared_lib(dir: &Path, stem: &str, src: &str) -> PathBuf {
    let c = dir.join(format!("{stem}.c"));
    let so = dir.join(format!("{stem}.so"));
    std::fs::write(&c, src).unwrap();
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC"])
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
fn batch21_1852_dpi_unpacked_array_typedefs_and_scope() {
    let dir = scratch("batch21_1852_dpi_typedef_arrays");
    let lib = shared_lib(
        &dir,
        "dpi1852",
        r#"
typedef struct { double v; int k; } s_t;
typedef struct { double x[3]; int tag; } s_arr_mem_t;
double sum_v3(const double v[3]) { return v[0] + v[1] + v[2]; }
void   fill_v3(double v[3]) { v[0] = 10.0; v[1] = 11.5; v[2] = 13.0; }
double sum_sa(const s_t a[2]) { return a[0].v + a[1].v + a[0].k + a[1].k; }
double sum_s_mem(const s_arr_mem_t *s) { return s->x[0] + s->x[1] + s->x[2] + s->tag; }
extern double sv_exp_v3(const double v[3]);
extern int sv_unit_shadow(void);
double call_exports(const double v[3]) { return sv_exp_v3(v) + sv_unit_shadow(); }
"#,
    );
    std::fs::write(
        dir.join("top.sv"),
        r#"
package pk;
  typedef real vec3_t[3];
  typedef struct { real v; int k; } s_t;
  typedef s_t s_arr_t[2];
  typedef struct { vec3_t x; int tag; } s_arr_mem_t;
endpackage

function int sv_unit_shadow();
  return 100;
endfunction
export "DPI-C" function sv_unit_shadow;

module other;
  // Homonymous typedef in another scope must not hijack pk::vec3_t.
  typedef int vec3_t;
  vec3_t dummy = 7;
endmodule

module top;
  import pk::*;
  other u_other();
  import "DPI-C" function real sum_v3(input vec3_t v);
  import "DPI-C" function void fill_v3(output vec3_t v);
  import "DPI-C" function real sum_sa(input s_arr_t a);
  import "DPI-C" function real sum_s_mem(input s_arr_mem_t s);
  import "DPI-C" context function real call_exports(input vec3_t v);
  export "DPI-C" function sv_exp_v3;
  function real sv_exp_v3(input vec3_t v);
    return v[0] + v[1] + v[2];
  endfunction
  // Module-local subroutine sharing SV name with the $unit DPI export.
  function int sv_unit_shadow();
    return 200;
  endfunction

  vec3_t a = '{1.5, 2.5, 3.5}, b;
  s_arr_t sa = '{'{1.5, 10}, '{2.5, 20}};
  s_arr_mem_t sm = '{'{1.0, 2.0, 3.0}, 4};
  initial begin
    fill_v3(b);
    $display("T|v3|sum=%g out=%g,%g,%g sa=%g sm=%g exp=%g loc=%0d",
      sum_v3(a), b[0], b[1], b[2], sum_sa(sa), sum_s_mem(sm), call_exports(a), sv_unit_shadow());
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--dpi-lib")
        .arg(&lib)
        .args(["--no-cache", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(
        got,
        ["T|v3|sum=7.5 out=10,11.5,13 sa=34 sm=10 exp=107.5 loc=200"],
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
