//! IEEE 1800-2017 §37.10, §25.3: an array of interface instances is a
//! `vpiInterfaceArray` object. `vpi_handle_by_name("top.a")` gives it, its
//! `vpiSize` is the element count, `vpi_iterate(vpiInterface, ...)` gives the
//! `vpiInterface` elements, and `vpi_handle_by_index` selects one by its
//! declared index. xezim found each element (`top.a[0]`) but returned NULL for
//! the array itself, so a walk by name (cocotb's `dut.a`) stopped there.
//!
//! tests/dpi/vpi_interface_array.c walks an ascending array, a descending
//! array with a nonzero base, and checks that a plain interface instance
//! is still a `vpiInterface`.

use std::path::Path;
use std::process::Command;

#[test]
fn interface_instance_array_has_a_vpi_object() {
    let dir = std::env::temp_dir().join(format!("xezim_vpi_iface_array_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let so = dir.join("vpi_interface_array.so");
    let ok = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
        .args(["-shared", "-fPIC", "-Wall", "-Werror", "-I"])
        .arg(root.join("include"))
        .arg(root.join("tests/dpi/vpi_interface_array.c"))
        .arg("-o")
        .arg(&so)
        .status()
        .expect("failed to launch cc")
        .success();
    assert!(ok, "cc failed for vpi_interface_array.c");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--vpi-lib")
        .arg(&so)
        .args(["--no-cache", "-s", "top"])
        .arg(root.join("tests/dpi/vpi_interface_array.sv"))
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "xezim failed:\n{text}");
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    let expected = [
        "T|top.a|type 603 size 2 name a full top.a",
        "T|top.a|elem top.a[0] type 601",
        "T|top.a|elem top.a[1] type 601",
        "T|top.a|[1] top.a[1].d = 22",
        "T|top.r|type 603 size 3 name r full top.r",
        "T|top.r|elem top.r[1] type 601",
        "T|top.r|elem top.r[2] type 601",
        "T|top.r|elem top.r[3] type 601",
        "T|top.r|[3] top.r[3].d = 43",
        "T|top.s|type 601",
    ];
    assert_eq!(got, expected, "full output:\n{text}");
}
