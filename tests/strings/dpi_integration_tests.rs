use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn manifest_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn unique_so_path(stem: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("{}_{}_{}.so", stem, std::process::id(), nanos))
}

fn compile_dpi_lib(c_file: &str, stem: &str) -> PathBuf {
    let c_path = manifest_path(c_file);
    let so_path = unique_so_path(stem);
    // Include the xezim/include dir for vpi_user.h, svdpi.h,
    // sv_vpi_user.h, veriuser.h. The headers live in their own
    // subdirectory so users don't accidentally pick up unrelated
    // xezim source files via the include search path.
    let include_dir = manifest_path("include");
    let status = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .arg("-shared")
        .arg("-fPIC")
        .arg("-I")
        .arg(&include_dir)
        .arg(&c_path)
        .arg("-o")
        .arg(&so_path)
        .status()
        .expect("failed to launch cc");
    assert!(status.success(), "cc failed for {}", c_path.display());
    so_path
}

fn run_xezim_with_dpi(so_path: &Path, sv_file: &str) -> String {
    let bin = env!("CARGO_BIN_EXE_xezim");
    let sv_path = manifest_path(sv_file);
    let out = Command::new(bin)
        .arg("--dpi-lib")
        .arg(so_path)
        .arg("--max-time")
        .arg("1000")
        .arg(&sv_path)
        .output()
        .expect("failed to run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success(),
        "xezim failed for {}:\n{}",
        sv_path.display(),
        text
    );
    text
}

/// Like `run_xezim_with_dpi`, but kills the run after `secs` and fails.
///
/// `vpi_handle_by_name` used to spin forever on any dotted name that did
/// not resolve on the first try. A regression of that bug HANGS rather
/// than failing an assertion, which would wedge the test run instead of
/// reporting. Anything exercising VPI name resolution goes through here.
fn run_xezim_with_dpi_timeout(so_path: &Path, sv_file: &str, secs: u64) -> String {
    use std::io::Read;
    let bin = env!("CARGO_BIN_EXE_xezim");
    let sv_path = manifest_path(sv_file);
    let mut child = Command::new(bin)
        .arg("--dpi-lib")
        .arg(so_path)
        .arg("--max-time")
        .arg("1000")
        .arg(&sv_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn xezim");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().expect("try_wait failed") {
            Some(status) => {
                let mut text = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_string(&mut text);
                }
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut text);
                }
                assert!(
                    status.success(),
                    "xezim failed for {}:\n{}",
                    sv_path.display(),
                    text
                );
                return text;
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "xezim did not finish within {}s for {} — a VPI hang regression?",
                    secs,
                    sv_path.display()
                );
            }
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

/// Run a VPI module (`--vpi-lib`) rather than a DPI one, under a timeout.
fn run_xezim_with_vpi_timeout(so_path: &Path, sv_file: &str, secs: u64) -> String {
    use std::io::Read;
    let bin = env!("CARGO_BIN_EXE_xezim");
    let sv_path = manifest_path(sv_file);
    let mut child = Command::new(bin)
        .arg("--vpi-lib")
        .arg(so_path)
        .arg("--max-time")
        .arg("1000")
        .arg(&sv_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn xezim");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().expect("try_wait failed") {
            Some(status) => {
                let mut text = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_string(&mut text);
                }
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut text);
                }
                assert!(
                    status.success(),
                    "xezim failed for {}:\n{}",
                    sv_path.display(),
                    text
                );
                return text;
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "xezim did not finish within {}s for {}",
                    secs,
                    sv_path.display()
                );
            }
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

fn assert_dpi_pass(c_file: &str, stem: &str, sv_file: &str) {
    let so = compile_dpi_lib(c_file, stem);
    let log = run_xezim_with_dpi(&so, sv_file);
    assert!(
        log.contains("TEST_PASS"),
        "missing TEST_PASS for {}:\n{}",
        sv_file,
        log
    );
}

#[test]
fn dpi_scalar_types_test() {
    // §35.5.6.1: svBit / svLogic canonical scalar types from svdpi.h.
    assert_dpi_pass(
        "tests/dpi/scalar_types.c",
        "scalar_types",
        "tests/dpi/scalar_types_test.sv",
    );
}

#[test]
fn dpi_scalar_logic_enum_test() {
    // §35.5.5/§35.5.6/H.7: 1-bit 4-state ports carry the svLogic cell
    // (2=z, 3=x) on every direction — output writeback, return, inout
    // entry; enum-typed prototypes map to their base C type (incl. the
    // byte-based return truncation); open arrays of scalar logic use
    // 1-byte svLogic cells.
    assert_dpi_pass(
        "tests/dpi/scalar_logic_enum.c",
        "scalar_logic_enum",
        "tests/dpi/scalar_logic_enum_test.sv",
    );
}

#[test]
fn dpi_output_array_zero_init_test() {
    // §35.5.6.1: an output array formal (fixed, open, 2-D, dynamic; function
    // or task) starts as a zeroed buffer and is copied back whole, so
    // elements C leaves unwritten read 0; an inout array keeps the actual.
    assert_dpi_pass(
        "tests/dpi/output_array_zero_init.c",
        "output_array_zero_init",
        "tests/dpi/output_array_zero_init_test.sv",
    );
}

#[test]
fn dpi_type_mappings_test() {
    // Import type-mapping coverage: atoms, real, out/inout, packed 2-state
    // (svBitVecVal*) and 4-state (svLogicVecVal*, incl. x/z), string.
    assert_dpi_pass(
        "tests/dpi/type_mappings.c",
        "type_mappings",
        "tests/dpi/type_mappings_test.sv",
    );
}

#[test]
fn dpi_export_roundtrip_test() {
    // §35.5.4: an imported context C function calls back into exported SV
    // functions + a task. Verifies the exported-symbol trampoline + dispatch.
    assert_dpi_pass(
        "tests/dpi/export_roundtrip.c",
        "export_roundtrip",
        "tests/dpi/export_roundtrip_test.sv",
    );
}

#[test]
fn dpi_export_alias_and_package_test() {
    // §35.5.4: C calls exported SV subroutines through their C LINKAGE
    // names — an alias, an export in a package no module imports, and a
    // compilation-unit alias. The alias was dropped and package exports
    // were never registered: `undefined symbol` on the first C call.
    assert_dpi_pass(
        "tests/dpi/export_alias_pkg.c",
        "export_alias_pkg",
        "tests/dpi/export_alias_pkg_test.sv",
    );
}

#[test]
fn dpi_export_in_wildcard_imported_package_test() {
    assert_dpi_pass(
        "tests/dpi/export_pkg_import.c",
        "export_pkg_import_wild",
        "tests/dpi/export_pkg_wildcard_test.sv",
    );
}

#[test]
fn dpi_export_in_explicitly_imported_package_test() {
    assert_dpi_pass(
        "tests/dpi/export_pkg_import.c",
        "export_pkg_import_expl",
        "tests/dpi/export_pkg_explicit_test.sv",
    );
}

#[test]
fn dpi_simple_test() {
    assert_dpi_pass(
        "tests/dpi/simple_dpi.c",
        "simple_dpi",
        "tests/dpi/simple_dpi_test.sv",
    );
}

#[test]
fn dpi_extended_test() {
    assert_dpi_pass(
        "tests/dpi/extended_dpi.c",
        "extended_dpi",
        "tests/dpi/extended_dpi_test.sv",
    );
}

#[test]
fn dpi_logic_vec_test() {
    assert_dpi_pass(
        "tests/dpi/logic_vec_dpi.c",
        "logic_vec_dpi",
        "tests/dpi/logic_vec_dpi_test.sv",
    );
}

#[test]
fn dpi_shortreal_string_test() {
    assert_dpi_pass(
        "tests/dpi/shortreal_string_dpi.c",
        "shortreal_string_dpi",
        "tests/dpi/shortreal_string_dpi_test.sv",
    );
}

#[test]
fn dpi_open_array_test() {
    assert_dpi_pass(
        "tests/dpi/open_array_dpi.c",
        "open_array_dpi",
        "tests/dpi/open_array_dpi_test.sv",
    );
}

#[test]
fn dpi_vpi_backdoor_compliance_test() {
    let so = compile_dpi_lib(
        "tests/dpi/vpi_backdoor_compliance.c",
        "vpi_backdoor_compliance",
    );
    let log = run_xezim_with_dpi(&so, "tests/dpi/vpi_backdoor_compliance.sv");
    // The vpi_backdoor_compliance test outputs "RESULT: PASSED" not "TEST_PASS"
    assert!(
        log.contains("RESULT: PASSED"),
        "missing RESULT: PASSED for vpi_backdoor_compliance:\n{}",
        log
    );
}

#[test]
fn dpi_uvm_test() {
    let so = compile_dpi_lib("tests/dpi/uvm_dpi_test.c", "uvm_dpi_test");
    let log = run_xezim_with_dpi(&so, "tests/dpi/uvm_dpi_test.sv");
    assert!(
        log.contains("RESULT: PASSED"),
        "uvm_dpi_test missing RESULT: PASSED:\n{}",
        log
    );
}

/// IEEE 1800-2017 clause 38 (VPI) conformance. Guards the audit's findings:
/// the `vpi_handle_by_name` infinite loop, `vpi_get_value` silently ignoring
/// every format but two (including the `vpiVectorVal` UVM's HDL backdoor
/// reads with) and never reporting failure, `vpi_put_value` dropping the
/// upper word and the X/Z bits of a vector deposit, and `vpi_get(vpiType)`
/// answering from the current value rather than the declared type.
#[test]
fn vpi_conformance_test() {
    let so = compile_dpi_lib("tests/dpi/vpi_conformance.c", "vpi_conformance");
    // Timeout-guarded: a regression of the name-resolution hang would
    // otherwise wedge the run instead of failing it.
    let log = run_xezim_with_dpi_timeout(&so, "tests/dpi/vpi_conformance.sv", 60);
    assert!(
        log.contains("RESULT: PASSED"),
        "vpi_conformance missing RESULT: PASSED:\n{}",
        log
    );
    // vpi_get_vlog_info used to hand back a hardcoded "0.9.0-uvm".
    let want = format!("VLOG_VERSION: {}", env!("CARGO_PKG_VERSION"));
    assert!(
        log.contains(&want),
        "vpi_get_vlog_info must report the crate version ({}):\n{}",
        env!("CARGO_PKG_VERSION"),
        log
    );
}

/// The classic VPI surface (IEEE 1800-2017 clause 38): a module loaded with
/// `--vpi-lib`, registering a $systf via `vlog_startup_routines`, then
/// walking the flattened design with `vpi_iterate`/`vpi_scan`/`vpi_get_str`.
///
/// Also pins three things the object model got wrong on first contact: an
/// instance name must be a `vpiModule` rather than the 1-bit placeholder
/// signal elaboration invents for it, a parameter must report
/// `vpiParameter` rather than `vpiReg`, and two live `vpi_get_str` results
/// must not alias the same buffer (the idiomatic
/// `vpi_printf("%s %s", get_str(vpiName), get_str(vpiDefName))` needs both).
/// `vpiPort` objects with `vpiDirection`, iterated from the top module and
/// from a sub-instance; the connected signals keep their `vpiNet`/`vpiReg`
/// types (IEEE 1800-2017 §37.16). See tests/dpi/vpi_ports.c.
#[test]
fn vpi_ports_test() {
    let so = compile_dpi_lib("tests/dpi/vpi_ports.c", "vpi_ports");
    let log = run_xezim_with_vpi_timeout(&so, "tests/dpi/vpi_ports.sv", 60);
    assert!(
        log.contains("VPI_PORTS: all checks passed"),
        "vpi_ports reported failures:\n{}",
        log
    );
}

#[test]
fn vpi_object_model_test() {
    let so = compile_dpi_lib("tests/dpi/vpi_object_model.c", "vpi_object_model");
    let log = run_xezim_with_vpi_timeout(&so, "tests/dpi/vpi_object_model.sv", 60);
    assert!(
        log.contains("OM_ERRORS: 0"),
        "vpi_object_model reported failures:\n{}",
        log
    );
    assert!(
        log.contains("RESULT: PASSED"),
        "vpi_object_model missing RESULT: PASSED:\n{}",
        log
    );
}

/// IEEE 1800-2023 Clause 39 / Clause 40: `vpi_iterate(vpiAssertion, ...)`
/// (a scope, and §39.3.1 a NULL reference for all assertions in the design),
/// `vpi_register_assertion_cb`, `vpi_remove_cb` on assertion callback handles,
/// `vpi_control` assertion operations (`vpiAssertionDisable`,
/// `vpiAssertionEnable`, `vpiAssertionKill`), and assertion coverage queries.
/// See `tests/dpi/vpi_assertion.c`.
#[test]
fn vpi_assertion_test() {
    let so = compile_dpi_lib("tests/dpi/vpi_assertion.c", "vpi_assertion");
    let log = run_xezim_with_vpi_timeout(&so, "tests/dpi/vpi_assertion.sv", 60);
    assert!(
        log.contains("VA_ERRORS: 0"),
        "vpi_assertion reported C-side failures:\n{}",
        log
    );
    assert!(
        log.contains("RESULT: DONE"),
        "vpi_assertion missing RESULT: DONE:\n{}",
        log
    );
    for expected in [
        "OBJ vpiPropertyDecl top.p_a",
        "OBJ vpiAssert top.A1",
        "OBJ vpiPropertyInst top.p_a",
        "OBJ vpiAssert top.A2",
        "OBJ vpiCover top.C1",
        // §39.3.1: a NULL reference iterates all assertions in the design.
        "NULLASSERT vpiAssertion 5",
        "NULLASSERT vpiConcurrentAssertion 3",
        "NULLASSERT vpiAssert 2",
        "NULLASSERT vpiCover 1",
        "NULLASSERT vpiPropertyDecl 1",
        "NULLASSERT vpiPropertyInst 1",
        "COVER C1 success=10 failure=0",
    ] {
        assert_eq!(
            log.matches(expected).count(),
            1,
            "vpi_assertion expected single {:?}:\n{}",
            expected,
            log
        );
    }
    assert_eq!(
        log.lines().filter(|l| l.starts_with("OBJ ")).count(),
        5,
        "unexpected OBJ count:\n{}",
        log
    );
    let cbs: Vec<&str> = log.lines().filter(|l| l.starts_with("CB ")).collect();
    assert_eq!(
        cbs,
        [
            "CB A1 START t=5 start=5",
            // `vpi_remove_cb` on `extra` ensures A1 reports SUCCESS once, not twice.
            "CB A1 SUCCESS t=5 start=5",
            "CB A1 START t=15 start=15",
            "CB A1 SUCCESS t=15 start=15",
            "CB A1 START t=25 start=25",
            "CB A1 FAILURE t=25 start=25",
            "CB A1 DISABLE t=28 start=28",
            "CB A1 ENABLE t=48 start=48",
            "CB A1 START t=55 start=55",
            "CB A1 SUCCESS t=55 start=55",
            "CB A1 START t=65 start=65",
            "CB A1 SUCCESS t=65 start=65",
            "CB A2 KILL t=70 start=65",
            "CB A1 START t=75 start=75",
            "CB A1 SUCCESS t=75 start=75",
            "CB A1 START t=85 start=85",
            "CB A1 SUCCESS t=85 start=85",
            "CB A1 START t=95 start=95",
            "CB A1 SUCCESS t=95 start=95",
            "CB A1 START t=105 start=105",
            "CB A1 SUCCESS t=105 start=105",
            "CB A2 SUCCESS t=105 start=85",
        ],
        "unexpected CB transcript:\n{}",
        log
    );
}

/// The rest of IEEE 1800-2017 clause 38: a registered `$systf` reading its own
/// arguments (`vpiSysTfCall` / `vpiArgument`), writing an output argument,
/// system FUNCTIONS returning a value (including `vpiSizedFunc` sizing itself
/// through `sizetf`), `vpi_chk_error`, and `vpi_control`.
///
/// Also pins that a system function inside an expression is invoked exactly
/// once: `infer_width` learned a width by EVALUATING, so every `$systf` in a
/// binary operator ran its calltf twice.
#[test]
fn vpi_systf_test() {
    let so = compile_dpi_lib("tests/dpi/vpi_systf.c", "vpi_systf");
    let log = run_xezim_with_vpi_timeout(&so, "tests/dpi/vpi_systf.sv", 60);
    assert!(
        log.contains("SYSTF_ERRORS: 0"),
        "vpi_systf reported C-side failures:\n{}",
        log
    );
    assert!(
        log.contains("RESULT: PASSED"),
        "vpi_systf missing RESULT: PASSED:\n{}",
        log
    );
    // vpi_control(vpiFinish) must actually end the run.
    assert!(
        log.contains("BEFORE_FINISH"),
        "$st_finish never ran:\n{}",
        log
    );
    assert!(
        !log.contains("vpi_control(vpiFinish) did not end the run"),
        "vpi_control(vpiFinish) did not end the run:\n{}",
        log
    );
}

// Regression: a DPI-C import using a typedef name for a packed logic
// vector (the UVM `uvm_hdl_data_t` pattern) must resolve to a
// svLogicVecVal* argument. Before the fix this emitted
// `[DPI] unsupported prototype for '...'` because dpi_atom_kind()
// did not resolve DataType::TypeReference to the underlying
// IntegerVector, so the import was never bound.
#[test]
fn dpi_typedef_vec_test() {
    assert_dpi_pass(
        "tests/dpi/typedef_dpi.c",
        "typedef_dpi",
        "tests/dpi/typedef_dpi_test.sv",
    );
}

/// IEEE 1800-2017 §38.36 timed and synchronization callbacks, plus the string
/// value formats a 4-state VPI client deposits with.
///
/// This is the surface a cocotb testbench runs on. Every piece of it was
/// missing or inert: `cbAfterDelay`/`cbReadWriteSynch`/`cbReadOnlySynch` were
/// rejected by `vpi_register_cb`; a pending timer was not future work, so a
/// VPI-only testbench ended at time 0; `vpi_put_value` dropped `vpiBinStrVal`
/// silently; a deposit never marked the signal dirty; and writes applied from
/// `cbReadWriteSynch` landed after edge detection, so a VPI-driven clock never
/// triggered `always @(posedge clk)`.
///
/// The DUT counts rising edges of a clock the C module drives entirely over
/// VPI, so any of those regressing shows up as a wrong count rather than as a
/// vague hang.
#[test]
fn vpi_timed_and_synch_callbacks() {
    let so = compile_dpi_lib("tests/dpi/vpi_timed_cbs.c", "vpi_timed_cbs");
    let log = run_xezim_with_vpi_timeout(&so, "tests/dpi/vpi_timed_cbs.sv", 60);
    assert!(
        log.contains("RESULT: PASSED"),
        "vpi_timed_cbs missing RESULT: PASSED:\n{}",
        log
    );
    // Pin the count explicitly: "PASSED" alone would still hold if the C side
    // never reached its checks.
    assert!(
        log.contains("COUNT: 4"),
        "a VPI-driven clock must produce 4 counted posedges:\n{}",
        log
    );
}

#[test]
fn dpi_issue_306_logic_x_z_and_enum_prototype_test() {
    // §35.5.6.1 and §35.5.5 (issue #306, reported by rharikrishna25): C
    // writing or returning sv_x / sv_z reached SV as 1 / 0, and an import
    // whose prototype uses an enum type was left unbound.
    assert_dpi_pass(
        "tests/dpi/issue_306_logic_enum.c",
        "issue_306_logic_enum",
        "tests/dpi/issue_306_logic_enum_test.sv",
    );
}

#[test]
fn dpi_issue_306_svlogic_shapes_test() {
    // §35.5.6.1 / Annex H (issue #306 neighbours): x and z through scalar
    // logic outputs, results, inouts, implicit formals and task outputs, and
    // through svLogicVecVal outputs, inouts and inputs.
    assert_dpi_pass(
        "tests/dpi/issue_306_svlogic_shapes.c",
        "issue_306_svlogic_shapes",
        "tests/dpi/issue_306_svlogic_shapes_test.sv",
    );
}

#[test]
fn dpi_issue_306_enum_shapes_test() {
    // §35.5.6 (issue #306 neighbours): enums with int, byte, logic,
    // bit [7:0] and logic [3:0] base types and a package enum, as arguments,
    // outputs, inouts and results.
    assert_dpi_pass(
        "tests/dpi/issue_306_enum_shapes.c",
        "issue_306_enum_shapes",
        "tests/dpi/issue_306_enum_shapes_test.sv",
    );
}

#[test]
fn dpi_bitvec_xz_actual_test() {
    // IEEE 1800-2017 §35.6.1 / §6.11.2: x and z bits of a logic actual bound
    // to a `bit [N]` formal reach C as 0 in the svBitVecVal words.
    assert_dpi_pass(
        "tests/dpi/bitvec_xz_actual.c",
        "bitvec_xz_actual",
        "tests/dpi/bitvec_xz_actual_test.sv",
    );
}

#[test]
fn dpi_audit_scalar_arrays_test() {
    // §35.5.6.1 / H.7.4 (DPI audit, family A): unpacked arrays of scalar
    // bit / logic hold one svBit / svLogic byte per element.
    assert_dpi_pass(
        "tests/dpi/dpi_audit_scalar_arrays.c",
        "dpi_audit_scalar_arrays",
        "tests/dpi/dpi_audit_scalar_arrays_test.sv",
    );
}

#[test]
fn dpi_audit_array_elems_test() {
    // §35.5.6.1 / H.7 / §10.9.1 (DPI audit, family C): canonical elements of
    // enum, packed-struct, integer, time and implicit-vector array formals,
    // and assignment-pattern actuals.
    assert_dpi_pass(
        "tests/dpi/dpi_audit_array_elems.c",
        "dpi_audit_array_elems",
        "tests/dpi/dpi_audit_array_elems_test.sv",
    );
}

#[test]
fn dpi_audit_binding_test() {
    // §13.5.4 / §35.5.3 (DPI audit, family E): named and default actuals of
    // import calls, and the scope a context import runs in.
    assert_dpi_pass(
        "tests/dpi/dpi_audit_binding.c",
        "dpi_audit_binding",
        "tests/dpi/dpi_audit_binding_test.sv",
    );
}

#[test]
fn dpi_string_return_display_test() {
    // IEEE 1800-2017 §21.2.1 / §35.5.5: `$display(f())` with `f` an import
    // declared `string` printed a decimal integer instead of the returned
    // text.
    let so = compile_dpi_lib(
        "tests/dpi/string_return_display.c",
        "string_return_display",
    );
    let log = run_xezim_with_dpi(&so, "tests/dpi/string_return_display_test.sv");
    assert!(log.contains("TEST_PASS"), "missing TEST_PASS:\n{log}");
    assert!(
        log.lines().any(|l| l == "hello from C"),
        "bare $display of the import did not print its text:\n{log}"
    );
}

#[test]
fn dpi_audit_types_test() {
    // §35.5.6 / H.7 (DPI audit, family B): integer / time formals are
    // svLogicVecVal*, unpacked structs pass as C structs.
    assert_dpi_pass(
        "tests/dpi/dpi_audit_types.c",
        "dpi_audit_types",
        "tests/dpi/dpi_audit_types_test.sv",
    );
}

#[test]
fn dpi_struct_actuals_test() {
    // IEEE 1800-2023 §35.5.6, §35.6.1, §35.6.2, H.7.8 (#1688): an
    // unpacked-struct formal takes an array element, a pattern, a call, a
    // conditional or a class property, and an output / inout formal copies
    // back to the selected element.
    assert_dpi_pass(
        "tests/dpi/dpi_struct_actuals.c",
        "dpi_struct_actuals",
        "tests/dpi/dpi_struct_actuals_test.sv",
    );
}

#[test]
fn dpi_string_return_respects_local_declaration_shadowing() {
    let so = compile_dpi_lib("tests/dpi/string_return_display.c", "string_return_shadow");
    let text = run_xezim_with_dpi(&so, "tests/dpi/string_return_shadow_test.sv");
    let _ = std::fs::remove_file(so);
    assert!(text.contains("TEST_PASS"), "{text}");
}

#[test]
fn dpi_open_array_class_member_test() {
    // IEEE 1800-2023 §35.5.6.1, Annex H.12.1-H.12.2: open-array DPI actuals
    // resolve class-member fixed/dynamic/queue/2-D/descending arrays in both
    // bare-in-method and object-qualified forms without cross-talk.
    assert_dpi_pass(
        "tests/dpi/open_array_class_member_dpi.c",
        "open_array_class_member_dpi",
        "tests/dpi/open_array_class_member_dpi.sv",
    );
}

#[test]
fn dpi_open_array_struct_member_test() {
    // IEEE 1800-2023 §35.5.6.1, §7.2: an array member of a struct that a class
    // property, an array element or a queue holds.
    assert_dpi_pass(
        "tests/dpi/open_array_struct_member_dpi.c",
        "open_array_struct_member_dpi",
        "tests/dpi/open_array_struct_member_dpi.sv",
    );
}

#[test]
fn dpi_open_array_unresolved_nonscalar_warns_once() {
    // Verify the 1-element fallback warns once per call site when a non-scalar
    // actual cannot be resolved, and does not warn for resolved arrays.
    let so = compile_dpi_lib(
        "tests/dpi/open_array_class_member_dpi.c",
        "open_array_warn_once",
    );
    let dir = std::env::temp_dir().join(format!("xezim_dpi_warn_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("warn.sv");
    std::fs::write(
        &sv,
        r#"module t;
  import "DPI-C" function int oa_check_in(
    input string tag,
    input int arr[],
    input int exp_bytes,
    input int exp_left,
    input int exp_right,
    input int exp_first,
    input int exp_last
  );
  int mm[4];
  int ok = 1;
  initial begin
    mm = '{10, 20, 30, 40};
    ok &= oa_check_in("resolved", mm, 16, 0, 3, 10, 40);
    // Unpacked array slices resolve cleanly without warning (§35.5.6.1, #1862).
    ok &= oa_check_in("slice", mm[0:1], 8, 0, 1, 10, 20);
    for (int i = 0; i < 3; i++) begin
      // Keyed pattern actual falls through to the 1-element fallback and warns once.
      void'(oa_check_in("unresolved_pat", '{default: 7}, 4, 0, 0, 0, 0));
    end
    // Scalar literal falls back without warning.
    ok &= oa_check_in("scalar", 42, 4, 0, 0, 42, 42);
    if (ok) $display("TEST_PASS");
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--dpi-lib")
        .arg(&so)
        .arg("--max-time")
        .arg("1000")
        .arg(&sv)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_file(&so);
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}\nstdout={stdout}");
    assert!(stdout.contains("TEST_PASS"), "stdout={stdout}\nstderr={stderr}");
    let warns: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("DPI open-array actual"))
        .collect();
    assert_eq!(
        warns.len(),
        1,
        "expected exactly 1 fallback warning across loop iterations, got {warns:?}\nstderr={stderr}"
    );
}

#[test]
// §35.5.6.1 (#2816) checks bounds and writeback through a structure member.
fn dpi_open_array_struct_member_writeback_test() {
    assert_dpi_pass(
        "tests/dpi/open_array_class_member_dpi.c",
        "open_array_struct_member",
        "tests/dpi/open_array_struct_member.sv",
    );
}
