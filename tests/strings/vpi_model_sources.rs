//! The VPI object model (`src/compiler/simulator/vpi_model.rs`) is rebuilt
//! from the design's sources on the first query that needs it. These tests
//! check that it describes the same design however the design was loaded,
//! and the generate and instance-array shapes whose lookups the model
//! indexes (#1723).
//!
//! * A design-cache hit skips elaboration, which is what recorded the
//!   `-v`/`-y` library files definitions were adopted from; the model of a
//!   hit lacked them, so a variable declared in a library module read as
//!   `vpiReg` instead of `vpiEnumVar` / `vpiStructVar` (§37.17).
//! * A generate loop that counts down (`g >= 0; g--`) read its genvar as
//!   unsigned and made 10,000 scopes instead of the elaborated ones (§27.4).

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_vms_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `$show(obj, ...)`: one `OM|` line per argument (an object, or a string
/// that names one) with its type, size, file, line, scope and the scope's
/// definition name; `$gen(name, lo, hi)`: the type of a generate scope
/// array and whether each index in `[lo:hi]` names one of its scopes.
const SHOW_C: &str = r###"#include <stdio.h>
#include <string.h>
#include "sv_vpi_user.h"
static const char *S(const char *s) { return s ? s : "-"; }
static const char *base(const char *f) {
    if (!f) return "-";
    const char *b = strrchr(f, '/');
    return b ? b + 1 : f;
}
static PLI_INT32 show(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle it = vpi_iterate(vpiArgument, vpi_handle(vpiSysTfCall, NULL)), h;
    while (it && (h = vpi_scan(it))) {
        if (vpi_get(vpiType, h) == vpiConstant) {
            s_vpi_value v;
            v.format = vpiStringVal;
            vpi_get_value(h, &v);
            char name[256];
            snprintf(name, sizeof name, "%s", v.value.str);
            h = vpi_handle_by_name(name, NULL);
            if (!h) {
                vpi_printf("OM|%s NULL\n", name);
                continue;
            }
        }
        /* vpi_get_str may reuse one buffer: copy each string out. */
        char full[256], file[256], scope[256], def[256];
        snprintf(full, sizeof full, "%s", S(vpi_get_str(vpiFullName, h)));
        if (vpi_get(vpiType, h) == vpiRegArray) {
            vpiHandle word = vpi_handle_by_index(h, 2);
            s_vpi_value value = { .format = vpiIntVal };
            if (word) vpi_get_value(word, &value);
            vpiHandle words = vpi_iterate(vpiMemoryWord, h), el;
            int count = 0, position = -1;
            while (words && (el = vpi_scan(words))) {
                s_vpi_value item = { .format = vpiIntVal };
                vpi_get_value(el, &item);
                if (item.value.integer == value.value.integer) position = count;
                ++count;
            }
            vpi_printf("OM|%s type=%d size=%d count=%d word=%d pos=%d\n", full,
                       vpi_get(vpiType, h), vpi_get(vpiSize, h), count,
                       word ? value.value.integer : -1, position);
            continue;
        }
        snprintf(file, sizeof file, "%s", base(vpi_get_str(vpiFile, h)));
        vpiHandle sc = vpi_handle(vpiScope, h);
        snprintf(scope, sizeof scope, "%s", sc ? S(vpi_get_str(vpiFullName, sc)) : "NULL");
        snprintf(def, sizeof def, "%s", sc ? S(vpi_get_str(vpiDefName, sc)) : "NULL");
        vpi_printf("OM|%s type=%d size=%d file=%s line=%d scope=%s def=%s\n", full,
                   (int)vpi_get(vpiType, h), (int)vpi_get(vpiSize, h), file,
                   (int)vpi_get(vpiLineNo, h), scope, def);
    }
    return 0;
}
static PLI_INT32 gen(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle it = vpi_iterate(vpiArgument, vpi_handle(vpiSysTfCall, NULL));
    vpiHandle a = vpi_scan(it), lo = vpi_scan(it), hi = vpi_scan(it);
    s_vpi_value v;
    v.format = vpiStringVal;
    vpi_get_value(a, &v);
    char name[256];
    snprintf(name, sizeof name, "%s", v.value.str);
    v.format = vpiIntVal;
    vpi_get_value(lo, &v);
    int l = v.value.integer;
    vpi_get_value(hi, &v);
    int r = v.value.integer;
    vpi_free_object(it);
    vpiHandle arr = vpi_handle_by_name(name, NULL);
    vpi_printf("OM|%s type=%d\n", name, arr ? (int)vpi_get(vpiType, arr) : 0);
    for (int i = l; i <= r; i++) {
        char el[300];
        snprintf(el, sizeof el, "%s[%d]", name, i);
        vpiHandle e = vpi_handle_by_name(el, NULL);
        vpi_printf("OM|%s %s\n", el, e ? S(vpi_get_str(vpiFullName, e)) : "NULL");
    }
    return 0;
}
static void reg_task(const char *name, PLI_INT32 (*fn)(PLI_BYTE8 *)) {
    s_vpi_systf_data d;
    memset(&d, 0, sizeof d);
    d.type = vpiSysTask;
    d.tfname = (PLI_BYTE8 *)name;
    d.calltf = fn;
    vpi_register_systf(&d);
}
static void boot(void) {
    reg_task("$show", show);
    reg_task("$gen", gen);
}
void (*vlog_startup_routines[])(void) = {boot, 0};
"###;

fn build_lib(d: &Path) -> PathBuf {
    std::fs::write(d.join("show.c"), SHOW_C).unwrap();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let so = d.join("show.so");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-I"])
        .arg(&include)
        .arg(d.join("show.c"))
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed");
    so
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// Run xezim in `d` with `args`; return (`OM|` lines, whole transcript).
fn run(d: &Path, args: &[&str]) -> (Vec<String>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(args)
        .current_dir(d)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    let om = text
        .lines()
        .filter(|l| l.starts_with("OM|"))
        .map(str::to_string)
        .collect();
    (om, text)
}

const LIB_TOP: &str = "\
module top;
  typedef enum logic [1:0] {A, B, C} e_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } s_t;
  e_t te;
  s_t ts;
  libcell u ();
  initial begin
    $show(te, ts, u.le, u.ls);
    $finish;
  end
endmodule
";

const LIB_CELL: &str = "\
// Only the library defines this module.
module libcell;
  typedef enum logic [1:0] {A, B, C} e_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } s_t;
  e_t le;
  s_t ls;
endmodule
";

const LIB_WANT: [&str; 4] = [
    "OM|top.te type=617 size=2 file=top.sv line=4 scope=top def=top",
    "OM|top.ts type=618 size=8 file=top.sv line=5 scope=top def=top",
    "OM|top.u.le type=617 size=2 file=libcell.v line=5 scope=top.u def=libcell",
    "OM|top.u.ls type=618 size=8 file=libcell.v line=6 scope=top.u def=libcell",
];

/// §37.17: a library module's enum and struct variables keep their types,
/// files and lines on a design-cache hit, as on a miss and without a cache.
fn library_definitions_on_cache_hit(tag: &str, lib_args: &[&str]) {
    let d = scratch(tag);
    let so = build_lib(&d);
    let so = so.to_str().unwrap();
    std::fs::write(d.join("top.sv"), LIB_TOP).unwrap();
    std::fs::create_dir_all(d.join("lib")).unwrap();
    std::fs::write(d.join("lib/libcell.v"), LIB_CELL).unwrap();
    let mut base: Vec<&str> = vec!["-sv", "--vpi-lib", so, "-s", "top"];
    base.extend_from_slice(lib_args);
    base.push("top.sv");
    let with = |extra: &[&str]| -> Vec<String> {
        let mut a: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
        a.extend(base.iter().map(|s| s.to_string()));
        a
    };
    let fresh = run(&d, &refs(&with(&["--no-cache"]))).0;
    assert_eq!(fresh, LIB_WANT, "no cache");
    let (miss, text) = run(&d, &refs(&with(&["--verbose", "--cache-dir", "cache"])));
    assert!(text.contains("[CACHE] miss"), "{text}");
    assert_eq!(miss, LIB_WANT, "cache miss");
    let (hit, text) = run(&d, &refs(&with(&["--verbose", "--cache-dir", "cache"])));
    assert!(text.contains("[CACHE] hit"), "{text}");
    assert_eq!(hit, LIB_WANT, "cache hit");

    // Stripping source locations must preserve elaborated type and shape.
    let mut compile = vec![
        "-sv",
        "--no-cache",
        "--compile",
        "-o",
        "design.xezbc",
        "-s",
        "top",
    ];
    compile.extend_from_slice(lib_args);
    compile.push("top.sv");
    run(&d, &compile);
    let stripped = run(&d, &["--no-cache", "--vpi-lib", so, "design.xezbc"]).0;
    assert_eq!(stripped.len(), LIB_WANT.len());
    for (got, want) in stripped.iter().zip(LIB_WANT) {
        assert_eq!(
            got.split(" file=").next(),
            want.split(" file=").next(),
            "{got}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn vpi_model_memory_arguments_match_named_handles() {
    let d = scratch("memory_args");
    let so = build_lib(&d);
    std::fs::write(
        d.join("top.sv"),
        r#"module child;
  reg [7:0] mem[3:0];
endmodule
module top;
  child u();
  reg [7:0] mem[0:3];
  initial begin
    mem[2] = 42;
    u.mem[2] = 17;
    $show(mem, "top.mem", u.mem, "top.u.mem");
  end
endmodule"#,
    )
    .unwrap();
    let (lines, log) = run(
        &d,
        &["--no-cache", "--vpi-lib", so.to_str().unwrap(), "top.sv"],
    );
    assert_eq!(lines.len(), 4, "{log}");
    for (pair, (path, value, pos)) in lines
        .chunks_exact(2)
        .zip([("top.mem", 42, 2), ("top.u.mem", 17, 1)])
    {
        assert_eq!(pair[0], pair[1]);
        assert_eq!(
            pair[0],
            format!("OM|{path} type=116 size=4 count=4 word={value} pos={pos}")
        );
    }
    run(
        &d,
        &["--no-cache", "--compile", "-o", "mem.xezbc", "top.sv"],
    );
    let stripped = run(
        &d,
        &["--no-cache", "--vpi-lib", so.to_str().unwrap(), "mem.xezbc"],
    )
    .0;
    assert_eq!(stripped, lines);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn vpi_model_has_v_library_definitions_on_cache_hit() {
    library_definitions_on_cache_hit("v", &["-v", "lib/libcell.v"]);
}

#[test]
fn vpi_model_has_y_library_definitions_on_cache_hit() {
    library_definitions_on_cache_hit("y", &["-y", "lib", "+libext+.v"]);
}

/// `--dump-merged-sv` appends the library files elaboration adopted
/// definitions from; a design-cache hit appends the same ones.
#[test]
fn dump_merged_sv_appends_library_files_on_cache_hit() {
    let d = scratch("merged");
    std::fs::write(
        d.join("top.sv"),
        "module top;\n  libcell u ();\n  initial $finish;\nendmodule\n",
    )
    .unwrap();
    std::fs::create_dir_all(d.join("lib")).unwrap();
    std::fs::write(d.join("lib/libcell.v"), LIB_CELL).unwrap();
    for (run_no, want) in [(1, "[CACHE] miss"), (2, "[CACHE] hit")] {
        let merged = format!("merged{run_no}.sv");
        let (_, text) = run(
            &d,
            &[
                "-sv",
                "--verbose",
                "--cache-dir",
                "cache",
                "--dump-merged-sv",
                &merged,
                "-v",
                "lib/libcell.v",
                "-s",
                "top",
                "top.sv",
            ],
        );
        assert!(text.contains(want), "run {run_no}: {text}");
        let dumped = std::fs::read_to_string(d.join(&merged)).unwrap();
        assert!(
            dumped.contains("module libcell"),
            "run {run_no} ({want}) left the library module out:\n{dumped}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// §27.4: a genvar is a signed integer. A loop counting down to 0 ends at
/// -1, so the model has the scopes elaboration made, not 10,000.
#[test]
fn vpi_model_generate_loop_counting_down_ends_at_minus_one() {
    let d = scratch("down");
    let so = build_lib(&d);
    std::fs::write(
        d.join("top.sv"),
        "\
module top;
  genvar g;
  generate
    for (g = 1; g >= 0; g = g - 1) begin : down
      logic [g:0] w;
    end
    for (g = 2; g > -2; g--) begin : neg
      logic [g + 2:0] w;
    end
  endgenerate
  initial begin
    $gen(\"top.down\", -1, 2);
    $gen(\"top.neg\", -3, 3);
    $show(\"top.down[0].w\", \"top.down[1].w\", \"top.neg[-1].w\");
    $finish;
  end
endmodule
",
    )
    .unwrap();
    let (got, _) = run(
        &d,
        &["--no-cache", "--vpi-lib", so.to_str().unwrap(), "top.sv"],
    );
    assert_eq!(
        got,
        [
            "OM|top.down type=133",
            "OM|top.down[-1] NULL",
            "OM|top.down[0] top.down[0]",
            "OM|top.down[1] top.down[1]",
            "OM|top.down[2] NULL",
            "OM|top.neg type=133",
            "OM|top.neg[-3] NULL",
            "OM|top.neg[-2] NULL",
            "OM|top.neg[-1] top.neg[-1]",
            "OM|top.neg[0] top.neg[0]",
            "OM|top.neg[1] top.neg[1]",
            "OM|top.neg[2] top.neg[2]",
            "OM|top.neg[3] NULL",
            "OM|top.down[0].w type=48 size=1 file=top.sv line=5 scope=top.down[0] def=-",
            "OM|top.down[1].w type=48 size=2 file=top.sv line=5 scope=top.down[1] def=-",
            "OM|top.neg[-1].w type=48 size=2 file=top.sv line=8 scope=top.neg[-1] def=-",
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Instance arrays, found by the array's path: one- and two-dimensional,
/// inside an element of another array and of a generate loop, next to
/// arrays whose names extend theirs (`u`, `u2`, `u_x`); and generate loops
/// and conditions the model cannot evaluate (`$size` of a variable), whose
/// scopes it recovers from the names elaboration left.
#[test]
fn vpi_model_instance_arrays_and_recovered_generate_scopes() {
    let d = scratch("arrays");
    let so = build_lib(&d);
    std::fs::write(
        d.join("top.sv"),
        "\
module leafm (input wire i);
  reg r;
endmodule
module mid #(parameter int W = 2) ();
  wire z;
  leafm la [W-1:0] (.i(z));
  leafm lb [0:1][1:0] (.i(z));
endmodule
module user ();
  reg [4:0] arr [0:2];
  for (genvar g = 0; g < $size(arr); g++) begin : li
    leafm ul [1:0] (.i(1'b0));
  end
  for (genvar g = 0; g <= $high(arr); g++) begin : lr
    reg [g:0] q;
  end
  if ($size(arr) == 3) begin : bi
    leafm ub (.i(1'b0));
  end else begin : bn
    leafm un (.i(1'b0));
  end
  if ($size(arr) != 3) begin : ci
    reg cr;
  end else begin : cn
    reg cnr;
  end
endmodule
module top;
  wire a;
  mid #(.W(3)) m2 [1:0] ();
  leafm u [3:0] (.i(a));
  leafm u2 [-1:1] (.i(a));
  leafm u_x [0:0] (.i(a));
  user us ();
  for (genvar g = 0; g < 2; g++) begin : gg
    leafm ga [1:0] (.i(a));
  end
  initial begin
    $show(\"top.u[0].r\", \"top.u[3].r\", \"top.u2[-1].r\", \"top.u2[1].r\", \"top.u_x[0].r\");
    $show(\"top.m2[1].la[2].r\", \"top.m2[0].lb[1][0].r\", \"top.gg[1].ga[0].r\");
    $show(\"top.us.li[2].ul[1].r\", \"top.us.lr[2].q\", \"top.us.bi.ub.r\", \"top.us.cn.cnr\");
    $gen(\"top.us.li\", -1, 3);
    $gen(\"top.us.lr\", 0, 3);
    $show(\"top.us.bn\", \"top.us.ci\");
    $finish;
  end
endmodule
",
    )
    .unwrap();
    let (got, _) = run(
        &d,
        &[
            "--no-cache",
            "--vpi-lib",
            so.to_str().unwrap(),
            "-s",
            "top",
            "top.sv",
        ],
    );
    assert_eq!(
        got,
        [
            "OM|top.u[0].r type=48 size=1 file=top.sv line=2 scope=top.u[0] def=leafm",
            "OM|top.u[3].r type=48 size=1 file=top.sv line=2 scope=top.u[3] def=leafm",
            "OM|top.u2[-1].r type=48 size=1 file=top.sv line=2 scope=top.u2[-1] def=leafm",
            "OM|top.u2[1].r type=48 size=1 file=top.sv line=2 scope=top.u2[1] def=leafm",
            "OM|top.u_x[0].r type=48 size=1 file=top.sv line=2 scope=top.u_x[0] def=leafm",
            "OM|top.m2[1].la[2].r type=48 size=1 file=top.sv line=2 scope=top.m2[1].la[2] def=leafm",
            "OM|top.m2[0].lb[1][0].r type=48 size=1 file=top.sv line=2 scope=top.m2[0].lb[1][0] def=leafm",
            "OM|top.gg[1].ga[0].r type=48 size=1 file=top.sv line=2 scope=top.gg[1].ga[0] def=leafm",
            "OM|top.us.li[2].ul[1].r type=48 size=1 file=top.sv line=2 scope=top.us.li[2].ul[1] def=leafm",
            "OM|top.us.lr[2].q type=48 size=3 file=top.sv line=15 scope=top.us.lr[2] def=-",
            "OM|top.us.bi.ub.r type=48 size=1 file=top.sv line=2 scope=top.us.bi.ub def=leafm",
            "OM|top.us.cn.cnr type=48 size=1 file=top.sv line=25 scope=top.us.cn def=-",
            "OM|top.us.li type=133",
            "OM|top.us.li[-1] NULL",
            "OM|top.us.li[0] top.us.li[0]",
            "OM|top.us.li[1] top.us.li[1]",
            "OM|top.us.li[2] top.us.li[2]",
            "OM|top.us.li[3] NULL",
            "OM|top.us.lr type=133",
            "OM|top.us.lr[0] top.us.lr[0]",
            "OM|top.us.lr[1] top.us.lr[1]",
            "OM|top.us.lr[2] top.us.lr[2]",
            "OM|top.us.lr[3] NULL",
            "OM|top.us.bn NULL",
            "OM|top.us.ci NULL",
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}
